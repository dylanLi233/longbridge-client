//! UI 自测：不靠屏幕、不靠 System Events，用 gpui 的 VisualTestContext 离屏渲染真窗口，
//! 模拟点击 / 键盘，用 debug_bounds 定位元素，断言状态。
//!
//! 沙箱没有屏幕访问权（screencapture 报 "could not create image from display"）
//! 和自动化权限（System Events 报 -10004），这是 agent 自己操作 UI 的唯一通道。
//!
//! 所有会碰用户目录的状态（prefs.json / LaunchAgent）都通过 `HOME` 隔离到 tempdir。

use std::sync::{Mutex, MutexGuard, OnceLock};

use gpui::{px, TestAppContext};

use crate::{pages::settings::SettingsView, prefs::AppPrefs};

/// HOME 是进程级状态，测试并行会互相覆盖 —— 全局锁强制串行
static HOME_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// 隔离 HOME，防止测试污染真实的 `~/Library/Application Support/lb-ui/prefs.json`。
/// 返回的 guard 活到测试结束，锁才释放。
pub(crate) fn sandbox_home() -> (tempfile::TempDir, MutexGuard<'static, ()>) {
    let lock = HOME_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
    let dir = tempfile::tempdir().expect("创建临时 HOME");
    // SAFETY: 持有 HOME_LOCK 保证同一时刻只有一个测试改 HOME
    unsafe { std::env::set_var("HOME", dir.path()) };
    (dir, lock)
}

fn init_app(cx: &mut gpui::App) {
    gpui_kit::init(cx);
    crate::theme::init(cx);
    AppPrefs::init(cx);
}

/// 点击 debug_selector 对应元素的中心偏左（复选框热区）
fn click_checkbox(cx: &mut gpui::VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("找不到元素 `{selector}`"));
    let point = gpui::point(
        px(bounds.origin.x.as_f32() + 8.0),
        px(bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0),
    );
    cx.simulate_click(point, Default::default());
    cx.run_until_parked();
}

#[gpui::test]
fn tray_close_toggle_flips_pref_and_persists(cx: &mut TestAppContext) {
    let (home, _guard) = sandbox_home();
    cx.update(init_app);

    let (_, cx) = cx.add_window_view(|_, _| SettingsView);
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let initial = cx.update(|_, cx| AppPrefs::global(cx).close_to_tray());
    assert!(initial, "默认 close_to_tray 应为 true");

    click_checkbox(cx, "set-tray-close");

    let after = cx.update(|_, cx| AppPrefs::global(cx).close_to_tray());
    assert!(!after, "点一次后应翻转为 false");

    // 持久化：prefs.json 落盘
    let prefs_file = home.path().join("Library/Application Support/lb-ui/prefs.json");
    let raw = std::fs::read_to_string(&prefs_file)
        .unwrap_or_else(|e| panic!("读 {} 失败 {e}", prefs_file.display()));
    assert!(raw.contains("\"close_to_tray\": false"), "落盘内容：{raw}");

    // 再点一次翻回 true
    click_checkbox(cx, "set-tray-close");
    assert!(cx.update(|_, cx| AppPrefs::global(cx).close_to_tray()));
}

#[gpui::test]
fn prefs_reload_after_restart(cx: &mut TestAppContext) {
    let (home, _guard) = sandbox_home();
    cx.update(init_app);

    // 先把 prefs 写成 false（模拟用户上次的设置）
    let prefs_file = home.path().join("Library/Application Support/lb-ui/prefs.json");
    std::fs::create_dir_all(prefs_file.parent().unwrap()).unwrap();
    std::fs::write(&prefs_file, r#"{"close_to_tray": false, "tray_mode": "hidden"}"#).unwrap();

    // 模拟重启：重新 init 应读到落盘值
    cx.update(AppPrefs::init);
    assert!(!cx.update(|cx| AppPrefs::global(cx).close_to_tray()));
    assert_eq!(
        cx.update(|cx| AppPrefs::global(cx).tray_mode()),
        crate::prefs::TrayMode::Hidden
    );
}

#[gpui::test]
fn corrupt_prefs_file_falls_back_to_default(cx: &mut TestAppContext) {
    let (home, _guard) = sandbox_home();
    let prefs_file = home.path().join("Library/Application Support/lb-ui/prefs.json");
    std::fs::create_dir_all(prefs_file.parent().unwrap()).unwrap();
    std::fs::write(&prefs_file, "{not json").unwrap();

    cx.update(init_app);
    // 损坏文件不应 panic，应回退默认
    assert!(cx.update(|cx| AppPrefs::global(cx).close_to_tray()));
}

/// 反向验证：点空白处不应翻转 —— 证明上一个测试是真的命中了复选框
#[gpui::test]
fn clicking_elsewhere_does_not_flip(cx: &mut TestAppContext) {
    let (_home, _guard) = sandbox_home();
    cx.update(init_app);

    let (_, cx) = cx.add_window_view(|_, _| SettingsView);
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let bounds = cx.debug_bounds("set-tray-close").expect("找不到托盘开关");
    // Checkbox 整行可点（label 也是热区，与官方一致）—— 点到 bounds 外面才算空白
    let far = gpui::point(
        px(bounds.origin.x.as_f32() + bounds.size.width.as_f32() + 40.0),
        px(bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0),
    );
    cx.simulate_click(far, Default::default());
    cx.run_until_parked();

    assert!(
        cx.update(|_, cx| AppPrefs::global(cx).close_to_tray()),
        "点空白处不应改变 prefs"
    );
}



#[gpui::test]
fn screener_opens_preset_and_returns_to_landing(cx: &mut TestAppContext) {
    use gpui::AppContext as _;
    use crate::{pages::ScreenerView, store::QuoteStoreEntity};

    let (_home, _guard) = sandbox_home();
    cx.update(init_app);
    let store = cx.update(|cx| {
        cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
    });
    let (_, cx) = cx.add_window_view(move |window, cx| ScreenerView::new(store, window, cx));
    for (button, next) in [("scr-preset-gainers", "scr-back"), ("scr-back", "scr-preset-gainers")] {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let target = cx.debug_bounds(button).expect("screener button").center();
        cx.simulate_click(target, Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds(next).is_some(), "expected {next}");
    }
}

#[gpui::test]
fn hong_kong_screener_shows_two_columns_with_quotes_and_opens_shortcut(cx: &mut TestAppContext) {
    use gpui::AppContext as _;
    use gpui_kit::test::TestWindowExt as _;

    use crate::{pages::ScreenerView, prefs::MarketFilter, store::QuoteStoreEntity};

    let (_home, _guard) = sandbox_home();
    cx.update(init_app);
    let store = cx.update(|cx| {
        cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
    });
    let mut screener = None;
    let (_, view) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| ScreenerView::new(store, window, cx));
        screener = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    let screener = screener.unwrap();
    view.simulate_resize(gpui::size(px(1565.), px(1001.)));
    view.update(|window, cx| {
        screener.update(cx, |view, cx| view.show_snapshot_market(MarketFilter::Hk, window, cx));
        window.render_frame(cx);
    });
    let cards = ["scr-preset-gainers", "scr-preset-ytd", "scr-preset-deepseek"]
        .map(|id| view.debug_bounds(id).unwrap());
    assert_eq!(cards[0].top(), cards[1].top());
    assert!(cards[0].right() <= cards[1].left());
    assert!(cards[2].top() >= cards[0].bottom());
    for distance in [-90., 130.] {
        let bounds = view.debug_bounds("scr-side-pane").unwrap();
        let start = gpui::point(bounds.left() - px(2.), bounds.center().y);
        let end = gpui::point(bounds.left() + px(distance), start.y);
        view.simulate_mouse_down(start, gpui::MouseButton::Left, Default::default());
        view.simulate_mouse_move(end, Some(gpui::MouseButton::Left), Default::default());
        view.simulate_mouse_move(end, Some(gpui::MouseButton::Left), Default::default());
        view.simulate_mouse_up(end, gpui::MouseButton::Left, Default::default());
        view.update(|window, cx| window.render_frame(cx));
        let moved = view.debug_bounds("scr-side-pane").unwrap().left() - bounds.left();
        assert!((moved - px(distance)).abs() < px(5.), "drag {distance}, moved {moved:?}");
    }

    view.update(|window, cx| {
        screener.update(cx, |view, cx| {
            let mut layout = view.layout_state(window, cx);
            let panel = &mut layout.center.children[0].children[0];
            panel.info = gpui_kit::component::dock::PanelInfo::panel(
                serde_json::json!({"landing_quote_override": false}),
            );
            view.restore_layout(layout);
            cx.notify();
        });
        window.render_frame(cx);
    });
    view.run_until_parked();
    view.update(|window, cx| {
        window.click("scr-shortcut", cx);
        window.input("港股低估值", cx);
        window.press("enter", cx);
    });
    view.run_until_parked();
    view.update(|window, cx| window.render_frame(cx));
    assert!(view.debug_bounds("scr-back").is_some());
}

#[gpui::test]
fn screener_market_menu_and_fixed_header(cx: &mut TestAppContext) {
    use gpui::AppContext as _;
    use gpui_kit::test::TestWindowExt as _;

    use crate::{pages::ScreenerView, store::QuoteStoreEntity};

    let (_home, _guard) = sandbox_home();
    cx.update(init_app);
    let store = cx.update(|cx| {
        cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
    });
    let (_, view) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| ScreenerView::new(store, window, cx));
        gpui_kit::component::Root::new(view, window, cx)
    });
    view.simulate_resize(gpui::size(px(900.), px(600.)));
    view.update(|window, cx| {
        window.render_frame(cx);
        let market = window.find("scr-landing-market");
        assert_eq!(market.value(), Some("美国"));
        let initial_bounds = market.bounds();
        let first_card = window.find("scr-preset-gainers").bounds();
        window.scroll(
            "scr-preset-gainers",
            gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-170.))),
            cx,
        );
        assert_eq!(window.find("scr-landing-market").bounds(), initial_bounds);
        assert!(window.find("scr-preset-gainers").bounds().top() < first_card.top());
        window.within("scr-landing-market").click("input", cx);
    });
    for key in ["down", "down", "enter"] {
        view.run_until_parked();
        view.update(|window, cx| window.press(key, cx));
    }
    view.run_until_parked();
    view.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("scr-landing-market").value(), Some("新加坡"));
        window.click("scr-create-strategy", cx);
        assert_eq!(window.find("scr-filter-market").value(), Some("新加坡"));
    });
}

#[gpui::test]
fn workspace_navigation_and_quote_docks(cx: &mut TestAppContext) {
    use gpui::AppContext as _;
    use gpui_kit::test::TestWindowExt as _;
    use crate::{store::QuoteStoreEntity, workspace::LbWorkspace};

    let (_home, _guard) = sandbox_home();
    cx.update(|cx| {
        init_app(cx);
        LbWorkspace::bind_keys(cx);
    });
    let store = cx.update(|cx| {
        cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
    });
    let mut workspace = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| LbWorkspace::new(store, window, cx));
        workspace = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    let workspace = workspace.unwrap();
    let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let point = cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("找不到 {selector}"))
            .center();
        cx.simulate_click(point, Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    };
    for (selector, label) in [
        ("sidebar-nav-Stock", "个股"),
        ("sidebar-nav-Watchlist", "自选"),
        ("sidebar-nav-Assets", "资产"),
        ("sidebar-nav-Tiles", "自定义"),
        ("sidebar-nav-Screener", "选股器"),
        ("sidebar-nav-Quant", "量化"),
        ("sidebar-nav-Settings", "设置"),
        ("sidebar-nav-Market", "市场"),
    ] {
        click(cx, selector);
        assert_eq!(cx.update(|_, cx| workspace.read(cx).active_nav_name()), label);
        if label == "选股器" {
            click(cx, "scr-preset-gainers");
            assert!(cx.debug_bounds("scr-back").is_some());
            click(cx, "sidebar-nav-Screener");
            assert!(cx.debug_bounds("scr-back").is_none());
            assert!(cx.debug_bounds("scr-preset-gainers").is_some());
        }
        if label == "量化" {
            click(cx, "quant-start-template-BBI");
            assert!(cx.debug_bounds("quant-start-template-BBI").is_none());
            click(cx, "quant-tab-close");
            assert!(cx.debug_bounds("quant-start-template-BBI").is_some());
        }
        if matches!(label, "个股" | "自选") {
            let panel = cx.debug_bounds("quote-detail-panel").expect("报价栏默认展开");
            assert!(panel.size.width > px(0.) && panel.size.height > px(0.));
            click(cx, "sb-toggle-right-dock");
            assert!(cx.debug_bounds("quote-detail-panel").is_none());
            click(cx, "sb-toggle-right-dock");
            assert!(cx.debug_bounds("quote-detail-panel").is_some());
        }
    }
    for (selector, label) in [
        ("mkt-subtab-Sectors", "板块"),
        ("mkt-subtab-Heatmap", "热力图"),
        ("mkt-subtab-Earnings", "财报日历"),
        ("mkt-subtab-Overview", "市场"),
        ("mkt-alerts-more", "异动"),
        ("mkt-alerts-back", "市场"),
    ] {
        click(cx, selector);
        assert!(cx.debug_bounds("mkt-subtab-Alerts").is_none());
        assert_eq!(cx.update(|_, cx| {
            workspace.read(cx).market_view().read(cx).active_tab_name()
        }), label);
    }

    cx.simulate_resize(gpui::size(px(900.), px(600.)));
    click(cx, "mkt-subtab-Heatmap");
    let expanded_width = cx.debug_bounds("workspace-sidebar").unwrap().size.width;
    click(cx, "tb-toggle-sidebar");
    let rail = cx.debug_bounds("workspace-sidebar").expect("折叠后保留导航栏");
    assert!(rail.size.width > px(0.) && rail.size.width < expanded_width);
    let market = cx.debug_bounds("sidebar-nav-Market").unwrap();
    assert!(market.left() > rail.left() && market.right() < rail.right());
    assert!(cx.debug_bounds("mkt-subtab-Heatmap").unwrap().left() >= rail.right());
    cx.update(|window, _| assert_eq!(window.find("sidebar-nav-Market").checked(), Some(true)));

    click(cx, "sidebar-nav-Settings");
    assert_eq!(cx.update(|_, cx| workspace.read(cx).active_nav_name()), "设置");
    cx.update(|window, _| {
        assert_eq!(window.find("sidebar-nav-Market").checked(), Some(false));
        assert_eq!(window.find("sidebar-nav-Settings").checked(), Some(true));
    });
    click(cx, "sidebar-nav-Market");
    assert_eq!(cx.update(|_, cx| workspace.read(cx).market_view().read(cx).active_tab_name()), "热力图");
    assert_eq!(cx.debug_bounds("workspace-sidebar").unwrap().size.width, rail.size.width);

    cx.update(|window, cx| {
        window.focus_next(cx);
        window.render_frame(cx);
        window.press("cmd-b", cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(cx.debug_bounds("workspace-sidebar").unwrap().size.width, expanded_width);
}

#[gpui::test]
fn workspace_layout_survives_reopening(cx: &mut TestAppContext) {
    use gpui::{AppContext as _, Modifiers, MouseButton, point};
    use gpui_kit::component::Root;
    use rusqlite::Connection;

    use crate::{store::QuoteStoreEntity, workspace::LbWorkspace};

    let (home, _guard) = sandbox_home();
    cx.update(init_app);
    let store = cx.update(|cx| {
        cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
    });
    let open = |window: &mut gpui::Window, cx: &mut gpui::Context<Root>| {
        let workspace = cx.new(|cx| LbWorkspace::new(store.clone(), window, cx));
        Root::new(workspace, window, cx)
    };
    let draw = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    };
    let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
        draw(cx);
        let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("找不到 {selector}"));
        cx.simulate_click(bounds.center(), Modifiers::none());
        draw(cx);
    };
    let read_layout = |db: &Connection, id: &str| -> serde_json::Value {
        let raw: String = db.query_row(
            "SELECT value FROM mainspace_tabs WHERE mainspace_id = 'main' AND mainspace_version = 2 AND id = ?1",
            [id], |row| row.get(0),
        ).unwrap();
        serde_json::from_str(&raw).unwrap()
    };
    let path = home.path().join("Library/Application Support/lb-ui/layouts.sqlite3");
    let (saved_stock_width, stock_preview_width) = {
        let (_, view) = cx.add_window_view(&open);
        let db = Connection::open(&path).unwrap();
        click(view, "sidebar-nav-Stock");
        assert_eq!(db.query_row("SELECT count(*) FROM mainspace_tabs", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
        let panel = view.debug_bounds("quote-detail-panel").unwrap();
        let edge = panel.origin.x;
        let y = panel.center().y;
        let start = point(edge + px(0.5), y);
        let end = point(edge - px(65.), y);
        view.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
        view.simulate_mouse_move(point(edge - px(7.), y), MouseButton::Left, Modifiers::none());
        view.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
        view.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
        draw(view);
        let new_width = view.debug_bounds("quote-detail-panel").unwrap().size.width;
        assert!(new_width > panel.size.width + px(30.), "右栏应在拖动后变宽");
        let resized = read_layout(&db, "stocks");
        let saved_width = resized["dock_area"]["right_dock"]["size"].as_f64().unwrap();
        click(view, "dock-tab-2");
        click(view, "sb-toggle-right-dock");
        let stock = read_layout(&db, "stocks");
        assert_eq!(stock["dock_area"]["right_dock"]["open"], false);
        assert_eq!(stock["dock_area"]["right_dock"]["panel"]["children"][1]["info"]["tabs"]["active_index"], 2);
        assert_eq!(stock["dock_area"]["right_dock"]["size"], saved_width);
        assert_eq!(stock["dock_area"]["center"]["children"][0]["children"][0]["panel_name"], "chart-hub");

        click(view, "sidebar-nav-Watchlist");
        assert!(view.debug_bounds("quote-detail-panel").is_some());
        click(view, "dock-tab-2");
        let watchlist = read_layout(&db, "watchlist/groups");
        assert_eq!(watchlist["dock_area"]["right_dock"]["open"], true);
        assert_eq!(watchlist["dock_area"]["right_dock"]["panel"]["children"][1]["info"]["tabs"]["active_index"], 2);
        let mut old_watchlist = watchlist;
        let tabs = old_watchlist["dock_area"]["right_dock"]["panel"]["children"][1]["children"]
            .as_array_mut().unwrap();
        for name in ["watchlist-financials", "watchlist-profile"] {
            assert!(tabs.iter().any(|tab| tab["panel_name"] == name));
        }
        assert!(!tabs.iter().any(|tab| tab["panel_name"] == "discussion"));
        tabs.retain(|tab| tab["panel_name"] != "watchlist-profile");
        let finance = tabs.remove(tabs.iter().position(|tab| tab["panel_name"] == "watchlist-financials").unwrap());
        let news = tabs.iter().position(|tab| tab["panel_name"] == "news").unwrap();
        tabs.insert(news, finance);
        tabs.insert(0, serde_json::json!({"panel_name":"discussion","children":[],"info":{"panel":null}}));
        let news = tabs.iter().position(|tab| tab["panel_name"] == "news").unwrap();
        old_watchlist["dock_area"]["right_dock"]["panel"]["children"][1]["info"]["tabs"]["active_index"] = serde_json::json!(news);
        db.execute(
            "UPDATE mainspace_tabs SET value = ?1 WHERE id = 'watchlist/groups'",
            [old_watchlist.to_string()],
        ).unwrap();

        click(view, "sidebar-nav-Screener");
        click(view, "scr-landing-ctl-toggle");
        assert_eq!(read_layout(&db, "screener")["dock_area"]["right_dock"]["open"], false);
        click(view, "sidebar-nav-Tiles");
        click(view, "workbench-template-quotes");
        click(view, "tiles-columns-2");
        let tiles = read_layout(&db, "custom");
        assert_eq!(tiles["dock_area"]["center"]["children"][0]["children"][0]["info"]["panel"]["columns"], 2);
        let ids: i64 = db.query_row(
            "SELECT count(*) FROM mainspace_tabs WHERE json_extract(info, '$.main.id') = id AND json_valid(icon)",
            [], |row| row.get(0),
        ).unwrap();
        assert_eq!(ids, 4);
        view.update(|window, _| window.remove_window());
        // The removed tabs may be in a saved tab group before the selected panel.
        let mut legacy = read_layout(&db, "stocks");
        let group = &mut legacy["dock_area"]["right_dock"]["panel"]["children"][1];
        for name in ["financial-hub", "wiki"] {
            group["children"].as_array_mut().unwrap().insert(
                0,
                serde_json::json!({"panel_name": name, "children": [], "info": {"panel": null}}),
            );
        }
        group["info"]["tabs"]["active_index"] = serde_json::json!(4);
        fn use_legacy_bottom_tabs(panel: &mut serde_json::Value) {
            if panel["panel_name"] == "TabPanel" {
                let children = panel["children"].as_array_mut().unwrap();
                children.retain(|p| matches!(p["panel_name"].as_str(),
                    Some("stock-orders-today" | "stock-orders-history")
                ));
                for name in ["AlertsPanel", "FlowPanel"] {
                    children.insert(0, serde_json::json!({"panel_name": name, "children": [], "info": {"panel": null}}));
                }
                panel["info"]["tabs"]["active_index"] = serde_json::json!(1);
                return;
            }
            if let Some(children) = panel["children"].as_array_mut() {
                for child in children {
                    use_legacy_bottom_tabs(child);
                }
            }
        }
        assert!(legacy.to_string().contains("stock-orders-today"));
        use_legacy_bottom_tabs(&mut legacy["dock_area"]["bottom_dock"]["panel"]);
        db.execute(
            "UPDATE mainspace_tabs SET value = ?1 WHERE id = 'stocks'",
            [legacy.to_string()],
        ).unwrap();
        (saved_width, new_width)
    };

    {
        let (_, view) = cx.add_window_view(&open);
        let db = Connection::open(&path).unwrap();
        click(view, "sidebar-nav-Stock");
        assert!(view.debug_bounds("quote-detail-panel").is_none());
        click(view, "sb-toggle-right-dock");
        let width = view.debug_bounds("quote-detail-panel").unwrap().size.width;
        assert!((width.as_f32() - stock_preview_width.as_f32()).abs() <= 1.);
        let stock = read_layout(&db, "stocks");
        assert_eq!(stock["dock_area"]["right_dock"]["size"], saved_stock_width);
        assert_eq!(stock["dock_area"]["right_dock"]["panel"]["children"][1]["info"]["tabs"]["active_index"], 2);
        assert!(!stock.to_string().contains("financial-hub"));
        assert!(!stock.to_string().contains("\"wiki\""));
        let bottom = stock["dock_area"]["bottom_dock"]["panel"].to_string();
        assert!(!bottom.contains("FlowPanel") && !bottom.contains("AlertsPanel"));
        let names = ["stock-trade", "stock-orders-today", "stock-orders-history", "stock-orders-grid", "stock-positions"];
        let offsets = names.map(|name| bottom.find(name).unwrap());
        assert!(offsets.windows(2).all(|pair| pair[0] < pair[1]));
        click(view, "sidebar-nav-Watchlist");
        assert!(view.debug_bounds("quote-detail-panel").is_some());
        click(view, "sb-toggle-right-dock");
        let saved = read_layout(&db, "watchlist/groups");
        let group = &saved["dock_area"]["right_dock"]["panel"]["children"][1];
        assert_eq!(group["info"]["tabs"]["active_index"], 2);
        let tabs = group["children"].as_array().unwrap();
        assert!(!tabs.iter().any(|tab| tab["panel_name"] == "discussion"));
        let primary = ["quotes", "news", "watchlist-financials", "watchlist-profile"];
        assert_eq!(tabs.iter().filter_map(|tab| {
            tab["panel_name"].as_str().filter(|name| primary.contains(name))
        }).collect::<Vec<_>>(), primary);
        for name in ["watchlist-financials", "watchlist-profile"] {
            assert_eq!(tabs.iter().filter(|tab| tab["panel_name"] == name).count(), 1);
        }
        click(view, "tb-reset-layout");
        let watchlist = read_layout(&db, "watchlist/groups");
        assert_eq!(watchlist["dock_area"]["right_dock"]["open"], true);
        assert_eq!(watchlist["dock_area"]["right_dock"]["panel"]["children"][1]["info"]["tabs"]["active_index"], 0);
        click(view, "sidebar-nav-Screener");
        click(view, "scr-landing-ctl-toggle");
        assert_eq!(read_layout(&db, "screener")["dock_area"]["right_dock"]["open"], true);
        click(view, "sidebar-nav-Tiles");
        assert!(view.debug_bounds("tiles-columns-selected-2").is_some());
        click(view, "tiles-columns-3");
        assert!(view.debug_bounds("tiles-columns-selected-3").is_some());
        click(view, "tiles-choose-layout");
        click(view, "workbench-template-canvas");
        click(view, "tiles-add-card");
        assert_eq!(read_layout(&db, "custom")["dock_area"]["center"]["children"][0]["children"][0]["info"]["panel"]["canvas"], serde_json::json!([]));
        view.update(|window, cx| {
            use gpui_kit::test::TestWindowExt as _;
            window.render_frame(cx);
            window.click("tiles-symbol", cx);
            window.input("aapl.us", cx);
        });
        click(view, "tiles-add-card");
        assert!(view.debug_bounds("tiles-remove-AAPL.US").is_some());
        let area = |db| read_layout(db, "custom")["dock_area"]["center"]["children"][0]["children"][0]["info"]["panel"]["canvas"][0].clone();
        assert_eq!(area(&db)["id"], "AAPL.US");
        let title_bounds = view.debug_bounds("tiles-card-AAPL.US").unwrap();
        let title = title_bounds.center();
        let target = title + point(title_bounds.size.width / 3., px(0.));
        view.simulate_mouse_down(title, MouseButton::Left, Modifiers::none());
        view.simulate_mouse_move(title + point(px(10.), px(0.)), MouseButton::Left, Modifiers::none());
        draw(view);
        view.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
        draw(view);
        view.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
        draw(view);
        assert!(area(&db)["col"].as_u64().unwrap() > 0);
        click(view, "tiles-card-AAPL.US");
        view.simulate_keystrokes("shift-down");
        draw(view);
        assert_eq!(area(&db)["row_span"], 4);
        view.update(|window, _| window.remove_window());
        db.execute("UPDATE mainspace_tabs SET value = 'invalid JSON' WHERE id = 'stocks'", []).unwrap();
    }

    let (_, view) = cx.add_window_view(&open);
    click(view, "sidebar-nav-Stock");
    assert!(view.debug_bounds("quote-detail-panel").is_some(), "损坏记录应回退到默认布局");
    click(view, "sidebar-nav-Tiles");
    assert!(view.debug_bounds("tiles-remove-AAPL.US").is_some());
    click(view, "tiles-remove-AAPL.US");
    assert!(view.debug_bounds("tiles-remove-AAPL.US").is_none());
}

#[gpui::test]
fn earnings_calendar_switches_between_month_and_week(cx: &mut TestAppContext) {
    use gpui::AppContext as _;

    use crate::{
        pages::MarketView,
        store::{CalendarView, QuoteStoreEntity},
    };

    let (_home, _guard) = sandbox_home();
    cx.update(init_app);
    let store = cx.update(|cx| {
        cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
    });

    let view_store = store.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let mut view = MarketView::new(view_store, window, cx);
        view.debug_show_earnings(cx);
        view
    });

    for (selector, expected) in [
        ("fc-view-month", CalendarView::Month),
        ("fc-view-week", CalendarView::Week),
    ] {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let point = cx.debug_bounds(selector).expect("找不到日历视图按钮").center();
        cx.simulate_click(point, Default::default());
        cx.run_until_parked();
        assert_eq!(
            cx.update(|_, cx| store.read(cx).finance_calendar_view()),
            expected,
        );
    }
}
