//! 个股与自选共用的股票资讯面板。

use gpui_kit::component::{
    ActiveTheme as _, IconName,
    button::Button,
    dock::{Panel, PanelControl},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::pages::{data_empty, data_login};
use crate::store::{QuoteStoreEntity, QuoteStoreUiEvent, RemoteData, STOCK_NEWS_REFRESH, StockNewsArticle};

pub struct NewsPanel {
    store: Entity<QuoteStoreEntity>,
    focus_handle: FocusHandle,
    refresh_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for NewsPanel {}

impl Focusable for NewsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for NewsPanel {
    fn panel_name(&self) -> &'static str {
        "news"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        if !active {
            self.stop_refresh(cx);
        }
    }

    fn on_removed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.stop_refresh(cx);
    }
}

impl Panel for NewsPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("资讯".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "资讯"
    }

    fn toolbar_buttons(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<Vec<Button>> {
        Some(vec![
            Button::new("stock-news-refresh")
                .icon(IconName::RefreshCw)
                .accessibility_label("刷新资讯")
                .tooltip("刷新资讯")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.store
                        .update(cx, |store, cx| store.load_stock_news(true, cx));
                })),
        ])
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Menu)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl NewsPanel {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.subscribe_in(
            &store,
            window,
            |this, _, ev: &QuoteStoreUiEvent, _, cx| match ev {
                QuoteStoreUiEvent::SessionChanged => {
                    this.stop_refresh(cx);
                    cx.notify();
                }
                QuoteStoreUiEvent::SidePanelsChanged | QuoteStoreUiEvent::SelectionChanged => {
                    cx.notify();
                }
                _ => {}
            },
        );
        Self {
            store,
            focus_handle: cx.focus_handle(),
            refresh_task: None,
            _subscriptions: vec![sub],
        }
    }

    pub(crate) fn stop_refresh(&mut self, cx: &mut Context<Self>) {
        if self.refresh_task.take().is_some() {
            cx.notify();
        }
    }

    fn refresh_visible_news(&mut self, cx: &mut Context<Self>) {
        self.store
            .update(cx, |store, cx| store.load_stock_news(false, cx));
        if self.refresh_task.is_some() {
            return;
        }
        let timer = cx.background_executor().clone();
        self.refresh_task = Some(cx.spawn(async move |panel, cx| {
            loop {
                timer.timer(STOCK_NEWS_REFRESH).await;
                if panel
                    .update(cx, |this, cx| {
                        this.store
                            .update(cx, |store, cx| store.load_stock_news(false, cx));
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
}

impl Render for NewsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        if !store.logged_in() {
            return data_login(cx).into_any_element();
        }
        if store.selected_symbol().is_empty() {
            return data_empty("请选择标的", cx).into_any_element();
        }

        if self.refresh_task.is_none() || store.stock_news_due(cx) {
            let panel = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = panel.update(cx, |this, cx| this.refresh_visible_news(cx));
            });
        }
        let store = self.store.read(cx);
        let body = match store.stock_news() {
            RemoteData::Ready(Ok(news)) if news.articles().is_empty() => {
                data_empty("暂无相关资讯", cx).into_any_element()
            }
            RemoteData::Ready(Ok(news)) => v_flex()
                .id("stock-news-articles")
                .size_full()
                .min_h_0()
                .overflow_y_scrollbar()
                .children(news.articles().iter().enumerate().map(|(index, article)| {
                    render_news_article(article, index, false, cx)
                }))
                .into_any_element(),
            RemoteData::Ready(Err(error)) => data_empty("资讯加载失败", cx)
                .child(
                    div()
                        .max_w_full()
                        .px_3()
                        .text_xs()
                        .whitespace_normal()
                        .child(error.to_owned()),
                )
                .into_any_element(),
            RemoteData::Failed => data_empty("资讯加载失败", cx).into_any_element(),
            _ => data_empty("正在加载资讯…", cx).into_any_element(),
        };
        v_flex()
            .size_full()
            .min_h_0()
            .when_some(store.stock_news_refresh_error(), |panel, error| {
                panel.child(
                    div()
                        .px_3()
                        .py_1()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("资讯刷新失败 · {error}")),
                )
            })
            .child(div().flex_1().min_h_0().w_full().child(body))
            .into_any_element()
    }
}

pub(crate) fn render_news_article(
    article: &StockNewsArticle,
    index: usize,
    compact: bool,
    cx: &App,
) -> impl IntoElement {
    let url = article.url().map(str::to_owned);
    v_flex()
        .id(("stock-news-item", index))
        .test_support()
        .role(if url.is_some() {
            Role::Link
        } else {
            Role::ListItem
        })
        .aria_label(article.title.clone())
        .debug_selector(|| "stock-news-item".into())
        .w_full()
        .flex_shrink_0()
        .px_3()
        .py_2()
        .gap_1()
        .border_b_1()
        .border_color(cx.theme().border.opacity(0.5))
        .when_some(url, |row, url| {
            row.cursor_pointer()
                .hover(|style| style.bg(cx.theme().list_hover))
                .on_click(move |_, _, cx| cx.open_url(&url))
        })
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .when(compact, |title| title.truncate())
                .when(!compact, |title| title.whitespace_normal())
                .child(article.title.clone()),
        )
        .child(
            h_flex()
                .gap_3()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(article.source().unwrap_or("").to_owned()),
                )
                .child(
                    div().flex_shrink_0().child(news_time(article.published_at)),
                ),
        )
}

fn news_time(timestamp: Option<i64>) -> String {
    let Some(time) = timestamp.and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
    else {
        return String::new();
    };
    let age = chrono::Utc::now().timestamp() - time.timestamp();
    match age {
        0..=59 => "刚刚".to_owned(),
        60..=3_599 => format!("{} 分钟前", age / 60),
        3_600..=86_399 => format!("{} 小时前", age / 3_600),
        _ => time
            .with_timezone(&chrono::Local)
            .format("%m-%d %H:%M")
            .to_string(),
    }
}
