use gpui_kit::component::{ActiveTheme as _, Sizable as _, button::Button, dock::Panel};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::chart::research::profile_content;

mod finance;
use crate::{
    pages::{data_empty, data_login},
    store::{
        FinancialPeriod, QuoteStoreEntity, QuoteStoreUiEvent, RemoteData,
        watchlist_finance::FinanceTab,
    },
};

#[derive(Clone, Copy)]
pub(crate) enum ResearchKind {
    Financials,
    Profile,
}

impl ResearchKind {
    fn title(self) -> &'static str {
        match self {
            Self::Financials => "财务",
            Self::Profile => "简况",
        }
    }
}

pub(crate) const FINANCIAL_PANEL: &str = "watchlist-financials";
pub(crate) const PROFILE_PANEL: &str = "watchlist-profile";

pub(crate) struct WatchlistResearchPanel {
    store: Entity<QuoteStoreEntity>,
    kind: ResearchKind,
    focus: FocusHandle,
    period: FinancialPeriod,
    finance_tab: FinanceTab,
    record: Option<usize>,
    expanded: bool,
    _subscription: Subscription,
}

impl WatchlistResearchPanel {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        kind: ResearchKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.subscribe_in(
            &store,
            window,
            |this, _, event: &QuoteStoreUiEvent, _, cx| match event {
                QuoteStoreUiEvent::SelectionChanged => {
                    this.expanded = false;
                    this.record = None;
                    cx.notify();
                }
                QuoteStoreUiEvent::StockDetailsChanged | QuoteStoreUiEvent::SessionChanged => {
                    cx.notify()
                }
                _ => {}
            },
        );
        Self {
            store,
            kind,
            focus: cx.focus_handle(),
            period: FinancialPeriod::default(),
            finance_tab: FinanceTab::default(),
            record: None,
            expanded: false,
            _subscription: subscription,
        }
    }

    fn load(&self, retry: bool, cx: &mut Context<Self>) {
        self.store.update(cx, |store, _| {
            if store.logged_in() && supports_research(store.selected_symbol()) {
                match self.kind {
                    ResearchKind::Financials => {
                        store.load_watchlist_finance(self.finance_tab, self.period, retry)
                    }
                    ResearchKind::Profile => store.load_company_profile(retry),
                }
            }
        });
        cx.notify();
    }

    fn retry(&self, message: &'static str, error: Option<&str>, cx: &Context<Self>) -> AnyElement {
        data_empty(message, cx)
            .when_some(error, |view, error| {
                view.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(error.to_owned()),
                )
            })
            .child(
                Button::new("watchlist-research-retry")
                    .xsmall()
                    .outline()
                    .label("重试")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.load(true, cx);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

fn supports_research(symbol: &str) -> bool {
    !symbol.is_empty() && !symbol.starts_with("IX/") && !symbol.starts_with("BK/")
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for WatchlistResearchPanel {}

impl Focusable for WatchlistResearchPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl gpui_kit::base::dock::Panel for WatchlistResearchPanel {
    fn panel_name(&self) -> &'static str {
        match self.kind {
            ResearchKind::Financials => FINANCIAL_PANEL,
            ResearchKind::Profile => PROFILE_PANEL,
        }
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for WatchlistResearchPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.kind.title().into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.kind.title()
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Render for WatchlistResearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        if !store.logged_in() {
            return data_login(cx).into_any_element();
        }
        if !supports_research(store.selected_symbol()) {
            return data_empty("当前标的暂无公司研究数据", cx).into_any_element();
        }
        let period = self.period;
        let kind = self.kind;
        let waiting = match kind {
            ResearchKind::Financials => matches!(
                store.watchlist_finance(self.finance_tab, period),
                RemoteData::Idle | RemoteData::LoginRequired
            ),
            ResearchKind::Profile => matches!(
                store.company_profile(),
                RemoteData::Idle | RemoteData::LoginRequired
            ),
        };
        if waiting {
            let panel = cx.entity();
            cx.defer(move |cx| panel.update(cx, |panel, cx| panel.load(false, cx)));
        }
        let store = self.store.read(cx);
        match kind {
            ResearchKind::Financials => self.render_finance(cx),
            ResearchKind::Profile => match store.company_profile() {
                RemoteData::Ready(Ok(profile)) => profile_content(
                    profile,
                    self.expanded,
                    true,
                    cx.listener(|this, _, _, cx| {
                        this.expanded = !this.expanded;
                        cx.notify();
                    }),
                    |message, error| self.retry(message, Some(error), cx),
                    cx,
                ),
                RemoteData::Ready(Err(error)) => self.retry("公司简况加载失败", Some(error), cx),
                RemoteData::Failed => self.retry("公司简况加载失败", None, cx),
                _ => data_empty("正在加载公司简况…", cx).into_any_element(),
            },
        }
    }
}
