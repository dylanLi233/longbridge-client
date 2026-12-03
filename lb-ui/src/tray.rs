//! 系统托盘（macOS 菜单栏），对齐官方 `tray::macos::MacOSTray` + `LBNativeTrayMenuDelegate`。
//!
//! 官方实现（从二进制符号还原）：`NSStatusBar::systemStatusBar` →
//! `statusItemWithLength(NSVariableStatusItemLength)` → `setMenu:` → `setTemplate:`；
//! 菜单代理 `LBNativeTrayMenuDelegate` 处理 `menuWillOpen:` / `menuDidClose:` /
//! `tray:selected:` / `tray:current:`；设置 `status_bar_mode` 三态 full / icon_only / hidden。
//!
//! 这里用 `objc2-app-kit`（gpui 自己的依赖，零新增编译）直调同款 API。
//! 托盘存在的意义：长桥是单会话，lb-ui 关窗后必须驻后台继续保活，
//! 托盘是用户唤回窗口 / 退出的唯一入口。

#![allow(unsafe_code)]

use std::sync::mpsc::Sender;

use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};


/// 托盘菜单动作
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// 官方 `Open Longbridge`：显示并激活主窗口
    OpenApp,
    /// 打开设置页
    Settings,
    /// 真正退出进程
    Quit,
}

/// 菜单项 tag（官方用 tag 关联动作）
const TAG_OPEN: isize = 1;
const TAG_SETTINGS: isize = 2;
const TAG_QUIT: isize = 3;

// ─── 菜单代理（官方 LBNativeTrayMenuDelegate）──────────────────────────────

struct TrayDelegateIvars {
    actions: Option<Sender<TrayAction>>,
}

define_class!(
    // SAFETY: NSObject 无子类化要求；TrayMenuDelegate 不实现 Drop。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TrayDelegateIvars]
    struct TrayMenuDelegate;

    unsafe impl NSObjectProtocol for TrayMenuDelegate {}

    impl TrayMenuDelegate {
        /// 官方 `tray:selected:`：参数即被点击的 NSMenuItem。
        /// objc2 0.6 要求方法签名显式包含 `_cmd`（selector），参数编码才对得上。
        #[unsafe(method(tray:selected:))]
        unsafe fn tray_selected(&self, _cmd: objc2::runtime::Sel, sender: &NSMenuItem) {
            let action = match sender.tag() {
                TAG_OPEN => TrayAction::OpenApp,
                TAG_SETTINGS => TrayAction::Settings,
                TAG_QUIT => TrayAction::Quit,
                _ => return,
            };
            if let Some(tx) = &self.ivars().actions {
                let _ = tx.send(action);
            }
        }
    }
);

impl TrayMenuDelegate {
    fn new(actions: Sender<TrayAction>, mtm: MainThreadMarker) -> objc2::rc::Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TrayDelegateIvars {
            actions: Some(actions),
        });
        // 调 NSObject 的 init
        unsafe { msg_send![super(this), init] }
    }
}

// ─── 托盘本体（官方 tray::macos::MacOSTray）─────────────────────────────────

pub struct MacTray {
    status_item: objc2::rc::Retained<NSStatusItem>,
    /// 持有 delegate 防止释放（菜单项 target 弱引用它）
    _delegate: objc2::rc::Retained<TrayMenuDelegate>,
    _menu: objc2::rc::Retained<NSMenu>,
    bar: objc2::rc::Retained<NSStatusBar>,
}

impl MacTray {
    /// 创建托盘图标并挂菜单。图标用 SF Symbol（系统模板图，深浅色自动适配）。
    pub fn new(mtm: MainThreadMarker, actions: Sender<TrayAction>) -> Self {
        let delegate = TrayMenuDelegate::new(actions, mtm);

        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Longbridge"));
        {
            menu.setAutoenablesItems(false);
            let open = menu_item(mtm, &delegate, TAG_OPEN, "打开 Longbridge");
            menu.addItem(&open);
            let separator = NSMenuItem::separatorItem(mtm);
            menu.addItem(&separator);
            let settings = menu_item(mtm, &delegate, TAG_SETTINGS, "设置…");
            menu.addItem(&settings);
            let quit = menu_item(mtm, &delegate, TAG_QUIT, "退出 Longbridge");
            menu.addItem(&quit);
        }

        let bar = NSStatusBar::systemStatusBar();
        let status_item = bar.statusItemWithLength(NSVariableStatusItemLength);
        unsafe {
            status_item.setMenu(Some(&menu));
            let button = status_item.button(mtm);
            let Some(button) = button else {
                // 极老系统才有；退化为 setTitle
                let _: () = msg_send![&*status_item, setTitle: &*NSString::from_str("LB")];
                return Self {
                    status_item,
                    _delegate: delegate,
                    _menu: menu,
                    bar,
                };
            };
            match load_tray_symbol() {
                Some(image) => button.setImage(Some(&image)),
                None => button.setTitle(&NSString::from_str("LB")),
            }
            let _: () = msg_send![&*button, setToolTip: &*NSString::from_str("Longbridge")];
        }

        Self {
            status_item,
            _delegate: delegate,
            _menu: menu,
            bar,
        }
    }

}

impl Drop for MacTray {
    fn drop(&mut self) {
        self.bar.removeStatusItem(&self.status_item)
    }
}

/// 构造菜单项：target 指向 delegate，action 为 `tray:selected:`（官方同款选择器）
fn menu_item(
    mtm: MainThreadMarker,
    delegate: &TrayMenuDelegate,
    tag: isize,
    title: &str,
) -> objc2::rc::Retained<NSMenuItem> {
    unsafe {
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(sel!(tray:selected:)),
            &NSString::from_str(""),
        );
        item.setTag(tag);
        let target: &AnyObject = &*(delegate as *const TrayMenuDelegate).cast::<AnyObject>();
        item.setTarget(Some(target));
        item
    }
}

/// 托盘图标：SF Symbol `chart.line.uptrend.xyaxis`（行情语义，系统模板图）。
/// 符号在当前系统不存在时返回 None，调用方退化为文字。
fn load_tray_symbol() -> Option<objc2::rc::Retained<objc2_app_kit::NSImage>> {
    objc2_app_kit::NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str("chart.line.uptrend.xyaxis"),
        Some(&NSString::from_str("Longbridge")),
    )
}
