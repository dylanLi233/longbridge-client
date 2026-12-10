//! 视觉快照工具：真 Metal 离屏渲染 → PNG，agent 用 ViewImage 看。
//!
//! 必须是 `harness = false` 的独立可执行文件：MacPlatform 只能在主线程创建，
//! `#[test]` 跑在线程池里会 panic "Mac platform not created on main thread"。
//!
//! `VisualTestAppContext::capture_screenshot` 直接读 Metal 纹理
//! （"does not require the window to be visible on screen"）—— 不走 ScreenCaptureKit，
//! **不需要 macOS 屏幕录制 / 辅助功能权限**。沙箱里 Electron 子进程拿不到 TCC 授权，
//! 这是 agent 唯一能「看到」UI 的通道。
//!
//! 用法：
//!   cargo test -p lb-ui --test snapshots                           # 全部页面
//!   cargo test -p lb-ui --test snapshots -- settings               # 只跑名字含 settings 的
//! 默认离线渲染。显式指定 LB_CREDENTIALS_FILE 才启用真实数据。
//! PNG 落在 LB_SNAPSHOT_DIR（默认 /tmp/lb-ui-snapshots）。
//! LB_SNAPSHOT_THEME=light 使用浅色主题，LB_SNAPSHOT_SIZE=1565x1001 设置工作区窗口尺寸。
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{AppContext as _, px, size, VisualTestAppContext};
use lb_ui::pages::settings::SettingsView;
use lb_ui::prefs::{AppPrefs, MarketFilter};
use lb_ui::store::{CalendarView, QuoteStoreEntity, SectorDataset, SectorMarket};
use lb_ui::workspace::{LbWorkspace, NavSection};

/// HOME 是进程级状态，这里虽然是单线程串行跑，仍加锁防止以后改并行
static HOME_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn snapshot_dir() -> PathBuf {
    let dir = std::env::var("LB_SNAPSHOT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp/lb-ui-snapshots"));
    std::fs::create_dir_all(&dir).expect("创建快照目录");
    dir
}

/// 隔离 HOME 到临时目录，防止快照污染真实的 prefs.json
fn sandbox_home() -> (tempfile::TempDir, std::sync::MutexGuard<'static, ()>) {
    let lock = HOME_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
    let dir = tempfile::tempdir().expect("创建临时 HOME");
    // SAFETY: 持有 HOME_LOCK，且本 harness 单线程
    unsafe { std::env::set_var("HOME", dir.path()) };
    (dir, lock)
}

/// 一个页面的快照定义。`render` 自己开离屏窗口并返回句柄。
struct Page {
    name: &'static str,
    render: fn(&mut VisualTestAppContext) -> anyhow::Result<gpui::AnyWindowHandle>,
    /// 返回 true 表示数据已就位。live 任务跑在独立线程做真网络 IO，
    /// `run_until_parked` 不等它 —— 快照必须用真时间轮询到就位再截。
    settled: fn(&mut VisualTestAppContext) -> bool,
}

fn pages() -> Vec<Page> {
    vec![
        Page {
            name: "settings",
            render: |cx| {
                let view = cx.update(|cx| cx.new(|_| SettingsView));
                let window = cx.open_offscreen_window(size(px(1100.0), px(820.0)), move |_, _| view)?;
                Ok(window.into())
            },
            settled: |_| true,
        },
        // 整个工作区（带 Store，需要真实凭证）：默认落在市场页
        Page {
            name: "workspace-market",
            render: |cx| open_workspace(cx, None),
            // 市场页首屏是串行三跳：REST 指数列表 → WSS 订阅推送首帧 → REST 分时线。
            // timeline 是最后一跳，它就位（Ready 或 Failed）整页才算稳了。
            settled: |cx| store_settled(cx, |store| {
                let timeline_done = matches!(
                    store.index_timeline().0,
                    lb_ui::store::RemoteData::Ready(_) | lb_ui::store::RemoteData::Failed
                );
                let sectors_done = matches!(
                    store.market_sectors(lb_ui::store::SectorDataset::Overview(lb_ui::store::SectorMarket::Us)),
                    lb_ui::store::RemoteData::Ready(_) | lb_ui::store::RemoteData::Failed
                );
                timeline_done && sectors_done
            }) && visible_market_margin_rates(cx),
        },
        Page {
            name: "market-overview-sh",
            render: |cx| {
                let window = open_workspace(cx, Some(NavSection::Market))?;
                MARKET_VIEW.with(|slot| {
                    if let Some(view) = slot.borrow().as_ref() {
                        cx.update(|cx| view.update(cx, |view, cx| {
                            view.debug_show_overview(MarketFilter::Sh, cx);
                        }));
                    }
                });
                Ok(window)
            },
            settled: |cx| store_settled(cx, |store| {
                store.market_overview().value().is_some()
                    && store.heatmap("CN").value().is_some()
                    && store.market_sectors(lb_ui::store::SectorDataset::Overview(lb_ui::store::SectorMarket::Cn)).value().is_some()
            }) && visible_market_margin_rates(cx),
        },
        Page {
            name: "workspace-watchlist",
            render: |cx| open_workspace(cx, Some(NavSection::Watchlist)),
            settled: |cx| store_settled(cx, |store| !store.market_indexes().is_loading()),
        },
        // 其余导航区：等 indexes 就位（它们大多依赖 WSS 报价）
        Page {
            name: "market-earnings",
            render: |cx| {
                let window = open_workspace(cx, Some(NavSection::Market))?;
                MARKET_VIEW.with(|slot| {
                    if let Some(view) = slot.borrow().as_ref() {
                        cx.update(|cx| view.update(cx, |v, cx| v.debug_show_earnings(cx)));
                    }
                });
                if std::env::var("LB_SNAPSHOT_EARNINGS_MARKET").as_deref() == Ok("SH") {
                    use gpui_kit::test::TestWindowExt as _;
                    cx.update_window(window, |_, window, cx| {
                        window.render_frame(cx);
                        window.click("mkt-top-Cn", cx);
                    })?;
                }
                Ok(window)
            },
            // 等周 count + 周摘要就位
            settled: |cx| store_settled(cx, |store| {
                let Some(week) = store.finance_calendar_week().value() else { return false; };
                let Some(preview) = store.finance_calendar_preview().value() else { return false; };
                println!("[snapshot] 财报日历 {} 个有财报的日期，{} 条预览",
                    week.days.iter().filter(|day| day.count > 0).count(),
                    preview.days.iter().map(|day| day.infos.len()).sum::<usize>());
                true
            }),
        },
        Page {
            name: "market-earnings-month",
            render: |cx| {
                let window = open_workspace(cx, Some(NavSection::Market))?;
                LAST_STORE.with(|slot| {
                    if let Some(store) = slot.borrow().as_ref() {
                        cx.update(|cx| store.update(cx, |store, cx| {
                            store.set_finance_calendar_view(CalendarView::Month, cx);
                        }));
                    }
                });
                MARKET_VIEW.with(|slot| {
                    if let Some(view) = slot.borrow().as_ref() {
                        cx.update(|cx| view.update(cx, |view, cx| view.debug_show_earnings(cx)));
                    }
                });
                Ok(window)
            },
            settled: |cx| store_settled(cx, |store| {
                store.finance_calendar_week().value().is_some()
                    && store.finance_calendar_preview().value().is_some()
            }),
        },
        Page {
            name: "market-sectors",
            render: |cx| open_sector_workspace(cx, MarketFilter::Sh, false),
            settled: |cx| sector_directory_settled(cx, SectorDataset::Directory(SectorMarket::Cn)),
        },
        Page {
            name: "market-sectors-us-industry",
            render: |cx| open_sector_workspace(cx, MarketFilter::Us, false),
            settled: |cx| sector_directory_settled(cx, SectorDataset::Directory(SectorMarket::Us)),
        },
        Page {
            name: "market-sectors-us-concept",
            render: |cx| open_sector_workspace(cx, MarketFilter::Us, true),
            settled: |cx| sector_directory_settled(cx, SectorDataset::Concepts(SectorMarket::Us)),
        },
        Page {
            name: "market-heatmap",
            render: |cx| {
                let window = open_workspace(cx, Some(NavSection::Market))?;
                #[cfg(debug_assertions)]
                if std::env::var_os("LB_CREDENTIALS_FILE").is_none() {
                    LAST_STORE.with(|slot| {
                        let store = slot.borrow();
                        let store = store.as_ref().expect("截图工作区没有行情状态");
                        cx.update(|cx| store.update(cx, |store, cx| {
                            store.debug_seed_heatmap(lb_ui::store::HEATMAP_CN_CONNECT, heatmap_fixture(), cx);
                        }));
                    });
                }
                MARKET_VIEW.with(|slot| {
                    if let Some(view) = slot.borrow().as_ref() {
                        cx.update(|cx| view.update(cx, |v, cx| v
                            .debug_show_heatmap(lb_ui::prefs::MarketFilter::Sh, cx)));
                    }
                });
                if std::env::var_os("LB_SNAPSHOT_COLLAPSED_SIDEBAR").is_some() {
                    use gpui_kit::test::TestWindowExt as _;
                    cx.update_window(window, |_, window, cx| {
                        window.render_frame(cx);
                        window.click("tb-toggle-sidebar", cx);
                    })?;
                }
                Ok(window)
            },
            settled: |cx| store_settled(cx, |store| {
                let Some(data) = store.heatmap(lb_ui::store::HEATMAP_CN_CONNECT).value() else {
                    return false;
                };
                let stocks: usize = data.industries.iter().map(|industry| industry.stocks.len()).sum();
                if stocks == 0 {
                    return false;
                }
                println!("[snapshot] A 股通 {} 行业，{stocks} 只股票", data.industries.len());
                true
            }),
        },
        Page {
            name: "workspace-stock",
            render: |cx| {
                let window = open_workspace(cx, Some(NavSection::Stock))?;
                let symbol = std::env::var("LB_SNAPSHOT_STOCK").unwrap_or_else(|_| "US/AAPL".into());
                LAST_STORE.with(|slot| {
                    if let Some(store) = slot.borrow().as_ref() {
                        cx.update(|cx| store.update(cx, |store, cx| store.select_symbol(symbol, cx)));
                    }
                });
                Ok(window)
            },
            settled: |cx| {
                let workspace = WORKSPACE.with(|slot| slot.borrow().clone()).expect("workspace 未记录");
                let Some((levels, trades)) = cx.update(|cx| workspace.read(cx).stock_snapshot_data(cx)) else {
                    return false;
                };
                println!("[snapshot] stock timeline ready, depth levels={levels}, recent trades={trades}");
                true
            },
        },
        Page {
            name: "workspace-assets",
            render: |cx| open_workspace(cx, Some(NavSection::Assets)),
            // 资产页等 portfolio（持仓）就位 —— 这个账户没开通交易，应该是 Failed 或空
            settled: |cx| store_settled(cx, |store| {
                matches!(
                    store.portfolio(),
                    lb_ui::store::RemoteData::Ready(_) | lb_ui::store::RemoteData::Failed
                )
            }),
        },
        Page {
            name: "workspace-screener",
            render: |cx| open_workspace(cx, Some(NavSection::Screener)),
            settled: |cx| {
                let workspace = WORKSPACE.with(|slot| slot.borrow().clone()).expect("workspace 未记录");
                store_settled(cx, |store| store.screener_strategies().value().is_some())
                    && cx.update(|cx| workspace.read(cx).screener_preview_loaded(cx))
            },
        },
        Page {
            name: "workspace-screener-hk",
            render: |cx| {
                let window = open_workspace(cx, Some(NavSection::Screener))?;
                let workspace = WORKSPACE.with(|slot| slot.borrow().clone()).expect("workspace 未记录");
                cx.update_window(window, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| {
                        workspace.show_screener_snapshot_market(MarketFilter::Hk, window, cx);
                    });
                })?;
                Ok(window)
            },
            settled: |cx| store_settled(cx, |store| !store.screener_strategies().is_loading()),
        },
        Page {
            name: "workspace-screener-cn",
            render: |cx| {
                let window = open_workspace(cx, Some(NavSection::Screener))?;
                let workspace = WORKSPACE.with(|slot| slot.borrow().clone()).expect("workspace 未记录");
                cx.update_window(window, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| {
                        workspace.show_screener_snapshot_market(MarketFilter::Cn, window, cx);
                    });
                })?;
                Ok(window)
            },
            settled: |cx| store_settled(cx, |store| !store.screener_strategies().is_loading()),
        },
        Page {
            name: "workspace-tiles",
            render: |cx| open_workspace(cx, Some(NavSection::Tiles)),
            settled: |cx| store_settled(cx, |store| !store.market_indexes().is_loading()),
        },
        Page {
            name: "workspace-tiles-canvas",
            render: |cx| {
                use gpui_kit::test::TestWindowExt as _;
                let window = open_workspace(cx, Some(NavSection::Tiles))?;
                cx.update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window.click("workbench-template-canvas", cx);
                    window.click("tiles-symbol", cx);
                    window.input("AAPL.US", cx);
                    window.click("tiles-add-card", cx);
                })?;
                cx.run_until_parked();
                Ok(window)
            },
            settled: |cx| store_settled(cx, |store| !store.market_indexes().is_loading()),
        },
        Page {
            name: "workspace-quant",
            render: |cx| open_workspace(cx, Some(NavSection::Quant)),
            settled: |cx| store_settled(cx, |store| !store.market_indexes().is_loading()),
        },
    ]
}

// 最近一次 open_workspace 建的 store / 市场页 / 工作区，供 settled 与切页查询（单线程 harness）
thread_local! {
    static LAST_STORE: std::cell::RefCell<Option<gpui::Entity<QuoteStoreEntity>>> =
        const { std::cell::RefCell::new(None) };
    static MARKET_VIEW: std::cell::RefCell<Option<gpui::Entity<lb_ui::pages::market::MarketView>>> =
        const { std::cell::RefCell::new(None) };
    static WORKSPACE: std::cell::RefCell<Option<gpui::Entity<LbWorkspace>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(debug_assertions)]
fn heatmap_fixture() -> serde_json::Value {
    use serde_json::json;
    let names = ["多元化银行", "电子元件", "综合油气", "电信服务", "工业化学品", "半导体", "制药", "包装食品", "工程设备", "家用电器"];
    let items: Vec<_> = names.into_iter().enumerate().map(|(group, industry)| {
        let market_cap = 72. / (1. + group as f64 * 0.33);
        let stocks: Vec<_> = (0..48).map(|stock| {
            let weight = market_cap / (1. + stock as f64).powf(1.4);
            json!({"name":format!("样本股份 {:02}", stock + 1), "counter_id":format!("ST/SH/{:06}", 600000 + group * 100 + stock),
                "market_cap":weight, "chg":((group + stock * 3) as f64 % 15. - 7.) / 170.})
        }).collect();
        json!({"name":industry, "market_cap":market_cap, "chg":(group as f64 - 4.) / 180., "stocks":stocks})
    }).collect();
    json!({"items":items})
}

fn open_sector_workspace(
    cx: &mut VisualTestAppContext,
    market: MarketFilter,
    concepts: bool,
) -> anyhow::Result<gpui::AnyWindowHandle> {
    let window = open_workspace(cx, Some(NavSection::Market))?;
    if let Some(view) = MARKET_VIEW.with(|slot| slot.borrow().clone()) {
        cx.update(|cx| view.update(cx, |view, cx| view.debug_show_sectors(market, concepts, cx)));
    }
    Ok(window)
}

fn sector_directory_settled(cx: &mut VisualTestAppContext, dataset: SectorDataset) -> bool {
    store_settled(cx, |store| {
        let Some(rows) = store.market_sectors(dataset).value().filter(|rows| !rows.is_empty()) else {
            return false;
        };
        println!("[snapshot] {dataset:?} {} boards, first={}", rows.len(), rows[0].code);
        true
    })
}

fn visible_market_margin_rates(cx: &mut VisualTestAppContext) -> bool {
    let Some(view) = MARKET_VIEW.with(|slot| slot.borrow().clone()) else {
        return false;
    };
    let [financing, short, lending] = cx.update(|cx| view.read(cx).visible_quote_rate_counts(cx));
    if financing == 0 || short == 0 {
        return false;
    }
    println!("[snapshot] visible quote rates: financing={financing}, short={short}, lending={lending}");
    true
}

fn store_settled(
    cx: &mut VisualTestAppContext,
    check: impl Fn(&QuoteStoreEntity) -> bool,
) -> bool {
    LAST_STORE.with(|slot| {
        slot.borrow().as_ref().is_some_and(|store| {
            cx.update(|cx| check(store.read(cx)))
        })
    })
}

/// 打开完整工作区。`navigate` 为 Some 时切到指定导航区。
/// 在隔离的用户目录运行。显式传入凭证文件时可等待真实数据。
fn open_workspace(
    cx: &mut VisualTestAppContext,
    navigate: Option<NavSection>,
) -> anyhow::Result<gpui::AnyWindowHandle> {
    let store = cx.update(|cx| {
        cx.new(|cx| QuoteStoreEntity::new(cx).expect("初始化长桥客户端失败"))
    });
    LAST_STORE.with(|slot| *slot.borrow_mut() = Some(store.clone()));
    // DockArea 等 gpui-component 窗口级组件要求根视图是 `Root`
    // （与 `gpui_kit::open_window` 一致，只是窗口位置改到屏幕外）
    let (width, height) = std::env::var("LB_SNAPSHOT_SIZE")
        .ok()
        .and_then(|value| {
            let (width, height) = value.split_once('x')?;
            Some((width.parse::<u32>().ok()?, height.parse::<u32>().ok()?))
        })
        .filter(|&(width, height)| width > 0 && height > 0)
        .unwrap_or((1440, 900));
    let window = cx.open_offscreen_window(size(px(width as f32), px(height as f32)), move |window, cx| {
        window.set_window_title("Longbridge — 市场行情");
        let view = cx.new(|cx| LbWorkspace::new(store, window, cx));
        MARKET_VIEW.with(|slot| *slot.borrow_mut() = Some(view.read(cx).market_view().clone()));
        WORKSPACE.with(|slot| *slot.borrow_mut() = Some(view.clone()));
        cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))
    })?;
    if let Some(section) = navigate {
        // action 派发需要焦点在可处理元素上，离屏窗口拿不到 —— 直接调 workspace 的方法
        let workspace = WORKSPACE.with(|slot| slot.borrow().clone()).expect("workspace 未记录");
        let before = cx.update(|cx| workspace.read(cx).active_nav_name());
        cx.update(|cx| workspace.update(cx, |ws, cx| ws.navigate_to(section, cx)));
        let after = cx.update(|cx| workspace.read(cx).active_nav_name());
        eprintln!("[snapshot] navigate {before:?} → {after:?}");
    }
    Ok(window.into())
}

fn init_app(cx: &mut gpui::App) {
    gpui_kit::init(cx);
    lb_ui::theme::init(cx);
    AppPrefs::init(cx);
    if std::env::var("LB_SNAPSHOT_THEME").as_deref() == Ok("light") {
        lb_ui::theme::adopt_mode(cx, gpui_kit::component::ThemeMode::Light);
    }
}

/// 数据就位最长等待（真网络 IO）
const SETTLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

fn render_page(cx: &mut VisualTestAppContext, page: &Page) -> anyhow::Result<PathBuf> {
    cx.update(|cx| cx.set_reduce_motion(page.name == "workspace-stock"));
    let window = (page.render)(cx)?;
    // 画几帧让布局稳定
    for _ in 0..3 {
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))?;
    }
    cx.run_until_parked();

    // 用真时间轮询：每 100ms 画一帧并检查 settled，最多等 SETTLE_TIMEOUT
    let started = std::time::Instant::now();
    let mut settled = false;
    while std::env::var_os("LB_CREDENTIALS_FILE").is_some() && started.elapsed() < SETTLE_TIMEOUT {
        // TestDispatcher 下时间是冻住的：store 的 poll_task 靠 50ms timer 消费
        // live_events 通道，必须手动推进时钟它才会 tick
        cx.advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        cx.advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        // 真网络 IO 在独立线程，给它一点真时间
        std::thread::sleep(std::time::Duration::from_millis(100));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))?;
        cx.run_until_parked();
        if (page.settled)(cx) {
            settled = true;
            break;
        }
    }
    if !settled && std::env::var_os("LB_CREDENTIALS_FILE").is_some() {
        LAST_STORE.with(|slot| {
            if let Some(store) = slot.borrow().as_ref() {
                let pf = cx.update(|cx| match store.read(cx).portfolio() {
                    lb_ui::store::RemoteData::Ready(_) => "Ready".to_owned(),
                    lb_ui::store::RemoteData::Loading => "Loading".to_owned(),
                    lb_ui::store::RemoteData::Idle => "Idle".to_owned(),
                    lb_ui::store::RemoteData::Failed => "Failed".to_owned(),
                    lb_ui::store::RemoteData::LoginRequired => "LoginRequired".to_owned(),
                });
                eprintln!("[snapshot] portfolio={pf}");
                let (idx, ov, tl, sec, login) = cx.update(|cx| {
                    let s = store.read(cx);
                    let idx = match s.market_indexes() {
        lb_ui::store::RemoteData::Ready(_) => "Ready",
        lb_ui::store::RemoteData::Loading => "Loading",
        lb_ui::store::RemoteData::Idle => "Idle",
        lb_ui::store::RemoteData::Failed => "Failed",
        lb_ui::store::RemoteData::LoginRequired => "LoginRequired",
                    };
                    let ov = match s.market_overview() {
        lb_ui::store::RemoteData::Ready(_) => "Ready",
        lb_ui::store::RemoteData::Loading => "Loading",
        lb_ui::store::RemoteData::Idle => "Idle",
        lb_ui::store::RemoteData::Failed => "Failed",
        lb_ui::store::RemoteData::LoginRequired => "LoginRequired",
                    };
                    let tl = match s.index_timeline().0 {
        lb_ui::store::RemoteData::Ready(_) => "Ready",
        lb_ui::store::RemoteData::Loading => "Loading",
        lb_ui::store::RemoteData::Idle => "Idle",
        lb_ui::store::RemoteData::Failed => "Failed",
        lb_ui::store::RemoteData::LoginRequired => "LoginRequired",
                    };
                    let sec = match s.market_sectors(lb_ui::store::SectorDataset::Overview(lb_ui::store::SectorMarket::Us)) {
        lb_ui::store::RemoteData::Ready(_) => "Ready",
        lb_ui::store::RemoteData::Loading => "Loading",
        lb_ui::store::RemoteData::Idle => "Idle",
        lb_ui::store::RemoteData::Failed => "Failed",
        lb_ui::store::RemoteData::LoginRequired => "LoginRequired",
                    };
                    (idx, ov, tl, sec, s.logged_in())
                });
                eprintln!("[snapshot] {} 未就位：indexes={idx} timeline={tl} overview={ov} sectors={sec} logged_in={login}", page.name);
            }
        });
    }
    // 离屏测试钟需要手动推进，让捕获时的数据入场动画完整结束。
    cx.advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))?;
    cx.run_until_parked();

    let image = cx.capture_screenshot(window)?;
    let path = snapshot_dir().join(format!("{}.png", page.name));
    image.save(&path)?;
    println!(
        "[snapshot] {} ({}x{})",
        path.display(),
        image.width(),
        image.height()
    );
    if page.name == "workspace-stock" && settled {
        if std::env::var_os("LB_SNAPSHOT_QUOTE_ACTIVITY").is_some() {
            capture_quote_activity(cx, window)?;
        }
        use gpui::{InputEvent as _, MouseButton, MouseDownEvent, MouseUpEvent};
        use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
        let selected = cx.update_window(window, |_, window, cx| {
            let Some(tab) = window.try_find_by_label("资讯") else { return false; };
            let position = tab.bounds().center();
            let button = MouseButton::Left;
            window.dispatch_event(MouseDownEvent { button, position, modifiers: Default::default(), click_count: 1, first_mouse: false }.to_platform_input(), cx);
            window.render_frame(cx);
            window.dispatch_event(MouseUpEvent { button, position, modifiers: Default::default(), click_count: 1 }.to_platform_input(), cx);
            window.render_frame(cx);
            window.find_by_label("资讯").selected() == Some(true)
        })?;
        anyhow::ensure!(selected, "未能切换到个股资讯");
        let deadline = Instant::now() + SETTLE_TIMEOUT;
        loop {
            cx.advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
            if store_settled(cx, |store| match store.stock_news() {
                lb_ui::store::RemoteData::Ready(Ok(news)) => {
                    println!("[snapshot] 个股资讯 {} 条", news.articles().len());
                    true
                }
                lb_ui::store::RemoteData::Ready(Err(error)) => {
                    eprintln!("[snapshot] 个股资讯：{error}");
                    true
                }
                lb_ui::store::RemoteData::Failed => true,
                _ => false,
            }) {
                break;
            }
            anyhow::ensure!(Instant::now() < deadline, "个股资讯未加载完成");
            std::thread::sleep(Duration::from_millis(100));
        }
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))?;
        let news_path = snapshot_dir().join("workspace-stock-news.png");
        cx.capture_screenshot(window)?.save(&news_path)?;
        println!("[snapshot] {}", news_path.display());
    }
    Ok(path)
}

fn capture_quote_activity(
    cx: &mut VisualTestAppContext,
    window: gpui::AnyWindowHandle,
) -> anyhow::Result<()> {
    use gpui::{InputEvent as _, MouseMoveEvent, ScrollDelta, ScrollEvent, point};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};

    let deadline = Instant::now() + SETTLE_TIMEOUT;
    let (funds_top, history_top) = loop {
        if let Some(tops) = cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let funds = window.try_find_by_label("资金分布")?;
            let history = window.try_find_by_label("历史资金流向")?;
            Some((funds.bounds().top(), history.bounds().top()))
        })? {
            break tops;
        }
        anyhow::ensure!(Instant::now() < deadline, "资金分布或历史资金流未加载");
        std::thread::sleep(Duration::from_millis(100));
        cx.advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    };
    let (position, first_delta) = cx.update_window(window, |_, window, _| {
        let tab = window.find_by_label("行情").bounds();
        (point(tab.center().x + px(36.), tab.bottom() + px(45.)),
         (tab.bottom() + px(16.) - funds_top).min(px(0.)))
    })?;
    for (delta, filename) in [
        (first_delta, "workspace-stock-capital-flow.png"),
        (px(-605.), "workspace-stock-quote-activity.png"),
    ] {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), delta)),
                ..Default::default()
            }.to_platform_input(), cx);
            window.dispatch_event(MouseMoveEvent {
                position: point(px(20.), px(40.)),
                ..Default::default()
            }.to_platform_input(), cx);
            window.render_frame(cx);
        })?;
        cx.advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        let path = snapshot_dir().join(filename);
        cx.capture_screenshot(window)?.save(&path)?;
        println!("[snapshot] 滚动行情后捕获 {}", path.display());
    }
    let symbol = std::env::var("LB_SNAPSHOT_STOCK").unwrap_or_else(|_| "US/AAPL".into());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let history = window.find_by_label("历史资金流向").bounds();
        let viewport_height = window.viewport_size().height;
        anyhow::ensure!(history.top() < history_top, "滚轮没有移动行情内容");
        anyhow::ensure!(history.top() < viewport_height, "滚轮未到达历史资金流");
        if lb_client::desktop_counter_id(&symbol).starts_with("ST/US/") {
            let short = window.find_by_label("做空成交比例").bounds();
            anyhow::ensure!(short.bottom() <= viewport_height, "滚轮未到达做空成交比例");
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

fn main() {
    // 子集过滤：argv[1] 是名字子串
    let filter = std::env::args().nth(1);

    let (_home, _guard) = sandbox_home();

    // MacPlatform 必须在主线程创建 —— 这里就是主线程
    let platform = gpui_kit::platform::current_platform(false);
    let mut cx = VisualTestAppContext::with_asset_source(
        platform,
        std::sync::Arc::new(gpui_kit::assets::Assets),
    );
    cx.update(init_app);

    let mut failed = Vec::new();
    for page in pages() {
        if filter.as_deref().is_some_and(|f| !page.name.contains(f)) {
            continue;
        }
        if let Err(error) = render_page(&mut cx, &page) {
            eprintln!("[snapshot] {} 失败：{error:?}", page.name);
            failed.push(page.name);
        }
    }
    if !failed.is_empty() {
        eprintln!("失败页面：{failed:?}");
        std::process::exit(1);
    }
}
