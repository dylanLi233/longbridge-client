//! lb-ui 可执行文件入口。模块声明在 `lib.rs`，这里只做进程级的事情：
//! 单实例锁、托盘、关窗拦截、开机自启。

use gpui_kit::assets::Assets;
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use objc2::MainThreadMarker;

use lb_ui::prefs::AppPrefs;



/// 单实例互斥锁：长桥是单会话，两个实例并发用同一把 refresh_token 续期会把
/// 轮换链搞断（先续成功的实例拿走新链头，后一个必然 403201）。
/// 用 flock 独占 `~/.lb-ui.lock`，拿不到锁直接退出并提示。
fn acquire_single_instance_lock() -> Option<std::fs::File> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    let path = std::path::Path::new(&std::env::var("HOME").unwrap_or_default()).join(".lb-ui.lock");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .ok()?;
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result != 0 {
        let holder = std::fs::read_to_string(&path).unwrap_or_default();
        eprintln!("lb-ui 已在运行（{}），本次不启动：多实例并发续期会断开会话链。",
            if holder.trim().is_empty() { "锁被占用".to_owned() } else { format!("PID {}", holder.trim()) });
        return None;
    }
    use std::io::Write;
    let _ = writeln!(file, "{}", std::process::id());
    Some(file)
}

fn main() {
    // 单实例锁必须存活到进程结束，否则 flock 释放
    let _instance_lock = acquire_single_instance_lock()
        .unwrap_or_else(|| std::process::exit(0));

    let app = gpui_kit::application().with_assets(Assets);

    app.run(move |cx| {
        gpui_kit::init(cx);
        lb_ui::theme::init(cx);
        lb_ui::prefs::AppPrefs::init(cx);
        lb_ui::workspace::LbWorkspace::bind_keys(cx);
        cx.activate(true);

        // 防 App Nap：驻后台时保活定时器不能被系统节流，否则会错过 10 分钟续期窗口
        let _app_nap_guard = cx.background_executor().prevent_app_nap("lb-ui session keepalive");

        let store_entity = cx.new(|cx| lb_ui::store::QuoteStoreEntity::new(cx).expect("初始化长桥客户端失败"));

        // 系统托盘（官方 tray::macos::MacOSTray）：hidden 模式不创建
        let (tray_tx, tray_rx) = std::sync::mpsc::channel::<lb_ui::tray::TrayAction>();
        let _tray = MainThreadMarker::new().and_then(|mtm| {
            (AppPrefs::global(cx).tray_mode() != lb_ui::prefs::TrayMode::Hidden)
                .then(|| lb_ui::tray::MacTray::new(mtm, tray_tx))
        });

        // 托盘动作 → 主线程处理（托盘回调本身在主线程，channel 只做解耦）
        cx.spawn(async move |cx| {
            loop {
                match tray_rx.recv() {
                    Ok(lb_ui::tray::TrayAction::OpenApp) => {
                        cx.update(|cx| {
                            cx.activate(true);
                            for window in cx.windows() {
                                let _ = window.update(cx, |_, window, _| window.activate_window());
                            }
                        });
                    }
                    Ok(lb_ui::tray::TrayAction::Settings) => {
                        cx.update(|cx| {
                            cx.activate(true);
                            for window in cx.windows() {
                                let _ = window.update(cx, |_, window, cx| {
                                    window.activate_window();
                                    window.dispatch_action(
                                        Box::new(lb_ui::workspace::NavigateHistory(
                                            lb_ui::workspace::NavSection::Settings,
                                        )),
                                        cx,
                                    );
                                });
                            }
                        });
                    }
                    Ok(lb_ui::tray::TrayAction::Quit) => {
                        cx.update(|cx| cx.quit());
                        break;
                    }
                    // 发送端 drop = 托盘销毁，退出轮询
                    Err(_) => break,
                }
            }
        })
        .detach();

        open_main_window(cx, &store_entity);

        cx.on_window_closed(|cx, _| {
            // 只有托盘 hidden 且关窗不驻留时，关掉最后一个窗口才真正退出
            if cx.windows().is_empty()
                && AppPrefs::global(cx).tray_mode() == lb_ui::prefs::TrayMode::Hidden
                && !AppPrefs::global(cx).close_to_tray()
            {
                cx.quit();
            }
        })
        .detach();
    });
}

/// 打开主窗口并挂关窗拦截（官方 close_to_tray）
fn open_main_window(cx: &mut App, store_entity: &Entity<lb_ui::store::QuoteStoreEntity>) -> AnyWindowHandle {
    let mut window_size = size(px(1440.0), px(900.0));
    if let Some(display) = cx.primary_display() {
        let display_size = display.bounds().size;
        window_size.width = window_size.width.min(display_size.width * 0.88);
        window_size.height = window_size.height.min(display_size.height * 0.88);
    }
    let window_bounds = Bounds::centered(None, window_size, cx);

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(window_bounds)),
        window_min_size: Some(Size {
            width: px(900.),
            height: px(600.),
        }),
        kind: WindowKind::Normal,
        ..TitleBar::window_options()
    };

    let store = store_entity.clone();
    let (window, _) = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title("Longbridge — 市场行情");
        cx.new(|cx| lb_ui::workspace::LbWorkspace::new(store, window, cx))
    })
    .expect("failed to open Longbridge window");

    let _ = window.update(cx, |_, window, _| {
        window.activate_window();
    });
    // 官方 close_to_tray：拦截关闭改为隐藏，进程不死、保活不断
    let _ = window.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, |_, cx| {
            if AppPrefs::global(cx).close_to_tray() {
                cx.hide();
                return false; // false = 不关闭
            }
            true
        });
    });
    window
}
