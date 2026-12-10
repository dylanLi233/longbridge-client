use lb_contract::Quote;

use crate::prefs::{MarketFilter, format_change_percent, format_compact_cn};
pub(crate) use crate::store::ScreenerFundamentals;

pub(super) struct ResultRow<'a> {
    pub(super) quote: &'a Quote,
    pub(super) fundamentals: Option<&'a ScreenerFundamentals>,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Metric {
    Price,
    Change,
    Turnover,
    Volume,
    MonthChange,
    YearChange,
    MarketCap,
    FloatMarketCap,
    Debt,
    DebtRatio,
    Pe,
    Pb,
    ReturnOnEquity,
    NetMargin,
    ProfitGrowth,
    RevenueGrowth,
    EarningsPerShareGrowth,
    Dividend,
    DividendGrowth,
    Assets,
    Leverage,
    BookValuePerShare,
    BookValueGrowth,
    Revenue,
    NetIncome,
    EarningsPerShare,
    ReturnOnAssets,
    AssetTurnover,
    AssetGrowth,
    DividendPayout,
    FiveYearAverageDividend,
    DividendPerShare,
}

impl Metric {
    /// 对应官方选股器 `/v1/calc/filter/ai/search` 的指标 key。
    pub(super) fn official_key(self) -> &'static str {
        match self {
            Self::Price => "filter_prevclose",
            Self::Change => "filter_prevchg",
            Self::Turnover => "filter_balance",
            Self::Volume => "filter_total_amount",
            Self::MonthChange => "filter_prevonemonthchg",
            Self::YearChange => "filter_prevyearchg",
            Self::MarketCap => "filter_marketcap",
            Self::FloatMarketCap => "filter_circulating_marketcap",
            Self::Debt => "filter_liabilities",
            Self::DebtRatio => "filter_la",
            Self::Pe => "filter_pettm",
            Self::Pb => "filter_pbmrq",
            Self::ReturnOnEquity => "filter_roe",
            Self::NetMargin => "filter_netmargin",
            Self::ProfitGrowth => "filter_netincomegrowthyoy",
            Self::RevenueGrowth => "filter_salesgrowthyoy",
            Self::EarningsPerShareGrowth => "filter_epsgrowthyoy",
            Self::Dividend => "filter_divyld",
            Self::DividendGrowth => "filter_dpsyoy",
            Self::Assets => "filter_assets",
            Self::Leverage => "filter_leverage",
            Self::BookValuePerShare => "filter_bpsmrq",
            Self::BookValueGrowth => "filter_bpsgrowthyoy",
            Self::Revenue => "filter_sales",
            Self::NetIncome => "filter_netincome",
            Self::EarningsPerShare => "filter_epsttm",
            Self::ReturnOnAssets => "filter_roa",
            Self::AssetTurnover => "filter_asset_turnover",
            Self::AssetGrowth => "filter_assetgrowthyoy",
            Self::DividendPayout => "filter_dpseps",
            Self::FiveYearAverageDividend => "filter_fiveyearavgdps",
            Self::DividendPerShare => "filter_dividend",
        }
    }

    /// 本地单位 → 官方单位。本地「亿」→ 官方「元」；其它同单位。
    pub(super) fn to_official_unit(self, value: f64) -> f64 {
        match self {
            // Captured search requests express filter_marketcap in hundreds of millions.
            Self::Turnover => value * 1e8,
            _ => value,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Price => "最新价",
            Self::Change => "涨跌幅",
            Self::Turnover => "成交额",
            Self::Volume => "成交量",
            Self::MonthChange => "近 1 月涨跌幅",
            Self::YearChange => "年初至今涨跌幅",
            Self::MarketCap => "总市值",
            Self::FloatMarketCap => "流通市值",
            Self::Debt => "总负债",
            Self::DebtRatio => "资产负债率",
            Self::Pe => "市盈率 (TTM)",
            Self::Pb => "市净率",
            Self::ReturnOnEquity => "净资产收益率",
            Self::NetMargin => "营业净利率",
            Self::ProfitGrowth => "净利润增幅",
            Self::RevenueGrowth => "营收增幅",
            Self::EarningsPerShareGrowth => "每股收益增幅",
            Self::Dividend => "股息率",
            Self::DividendGrowth => "股息增长率",
            Self::Assets => "总资产 (MRQ)",
            Self::Leverage => "权益乘数",
            Self::BookValuePerShare => "每股净资产 (MRQ)",
            Self::BookValueGrowth => "每股净资产增幅 (MRQ)",
            Self::Revenue => "营业收入 (TTM)",
            Self::NetIncome => "净利润 (TTM)",
            Self::EarningsPerShare => "每股收益 (TTM)",
            Self::ReturnOnAssets => "资产回报率 (TTM)",
            Self::AssetTurnover => "资产周转率",
            Self::AssetGrowth => "总资产增幅 (MRQ)",
            Self::DividendPayout => "股息发放率",
            Self::FiveYearAverageDividend => "五年平均每股股息",
            Self::DividendPerShare => "每股股息 (TTM)",
        }
    }

    pub(super) fn column_label(self) -> &'static str {
        match self {
            Self::Pe => "市盈率",
            Self::MonthChange => "月涨跌幅",
            Self::YearChange => "年内涨跌幅",
            Self::ReturnOnEquity => "ROE",
            Self::ReturnOnAssets => "ROA",
            Self::AssetGrowth => "总资产增幅",
            Self::FiveYearAverageDividend => "五年平均股息",
            Self::DividendPerShare => "每股股息",
            Self::EarningsPerShareGrowth => "EPS 增幅",
            _ => self.label(),
        }
    }

    pub(super) fn filter_label(self) -> String {
        format!("{} {}", self.label(), self.unit()).trim_end().to_owned()
    }

    fn unit(self) -> &'static str {
        match self {
            Self::Price | Self::Volume | Self::BookValuePerShare | Self::EarningsPerShare
            | Self::FiveYearAverageDividend | Self::DividendPerShare => "",
            Self::Turnover | Self::MarketCap | Self::FloatMarketCap | Self::Debt | Self::Assets
            | Self::Revenue | Self::NetIncome => "亿",
            Self::Pe | Self::Pb | Self::Leverage | Self::AssetTurnover => "倍",
            _ => "%",
        }
    }

    fn allows_negative(self) -> bool {
        !matches!(
            self,
            Self::Price
                | Self::Volume
                | Self::Turnover
                | Self::MarketCap
                | Self::FloatMarketCap
                | Self::Debt
                | Self::DebtRatio
                | Self::Assets
                | Self::Dividend
                | Self::FiveYearAverageDividend
                | Self::DividendPerShare
        )
    }

    fn supports_zero_range(self) -> bool {
        matches!(self, Self::Dividend | Self::FiveYearAverageDividend | Self::DividendPerShare)
    }

    pub(super) fn group(self) -> FilterGroup {
        match self {
            Self::Price
            | Self::Change
            | Self::Turnover
            | Self::Volume
            | Self::MonthChange
            | Self::YearChange => FilterGroup::Quotes,
            Self::MarketCap | Self::FloatMarketCap | Self::Debt | Self::DebtRatio
            | Self::Assets | Self::Leverage | Self::BookValuePerShare | Self::BookValueGrowth
            | Self::Revenue | Self::NetIncome | Self::EarningsPerShare => FilterGroup::Size,
            Self::Pe | Self::Pb => FilterGroup::Valuation,
            Self::ReturnOnEquity | Self::NetMargin | Self::ReturnOnAssets | Self::AssetTurnover => {
                FilterGroup::Profitability
            }
            Self::ProfitGrowth | Self::RevenueGrowth | Self::EarningsPerShareGrowth
            | Self::AssetGrowth => FilterGroup::Growth,
            Self::Dividend | Self::DividendGrowth | Self::DividendPayout
            | Self::FiveYearAverageDividend | Self::DividendPerShare => FilterGroup::Dividends,
        }
    }

    // Market values and turnover are expressed in hundreds of millions,
    // percentage metrics in percentage points.
    pub(super) fn value(self, row: &ResultRow<'_>) -> Option<f64> {
        match self {
            Self::Price => number(&row.quote.last_done),
            Self::Change => number(&row.quote.change_percent).map(|change| change * 100.0),
            Self::Turnover => row
                .quote
                .turnover
                .is_finite()
                .then_some(row.quote.turnover / 1e8),
            Self::Volume => Some(row.quote.volume as f64),
            Self::MarketCap => {
                Some(Self::Price.value(row)? * row.fundamentals?.shares_in_billions * 10.0)
            }
            Self::FloatMarketCap => {
                Some(Self::MarketCap.value(row)? * row.fundamentals?.float_fraction)
            }
            Self::Debt => Some(row.fundamentals?.debt_in_hundred_millions),
            Self::DebtRatio => Some(row.fundamentals?.debt_ratio),
            Self::Pe => Some(row.fundamentals?.pe),
            Self::Pb => Some(row.fundamentals?.pb),
            Self::Dividend => Some(row.fundamentals?.dividend_yield_percent),
            Self::DividendGrowth => Some(row.fundamentals?.dividend_growth),
            Self::MonthChange => Some(row.fundamentals?.month_change),
            Self::YearChange => Some(row.fundamentals?.year_change),
            Self::ReturnOnEquity => Some(row.fundamentals?.return_on_equity),
            Self::NetMargin => Some(row.fundamentals?.net_margin),
            Self::ProfitGrowth => Some(row.fundamentals?.profit_growth),
            Self::RevenueGrowth => Some(row.fundamentals?.revenue_growth),
            Self::EarningsPerShareGrowth => Some(row.fundamentals?.earnings_per_share_growth),
            Self::Assets => row.fundamentals?.assets_in_hundred_millions,
            Self::Leverage => row.fundamentals?.leverage,
            Self::BookValuePerShare => row.fundamentals?.book_value_per_share,
            Self::BookValueGrowth => row.fundamentals?.book_value_growth,
            Self::Revenue => row.fundamentals?.revenue_in_hundred_millions,
            Self::NetIncome => row.fundamentals?.net_income_in_hundred_millions,
            Self::EarningsPerShare => row.fundamentals?.earnings_per_share,
            Self::ReturnOnAssets => row.fundamentals?.return_on_assets,
            Self::AssetTurnover => row.fundamentals?.asset_turnover,
            Self::AssetGrowth => row.fundamentals?.asset_growth,
            Self::DividendPayout => row.fundamentals?.dividend_payout,
            Self::FiveYearAverageDividend => row.fundamentals?.five_year_average_dividend,
            Self::DividendPerShare => row.fundamentals?.dividend_per_share,
        }
    }

    pub(super) fn display_value(self, row: &ResultRow<'_>) -> String {
        let Some(value) = self.value(row).filter(|value| value.is_finite()) else {
            return "—".into();
        };
        match self {
            Self::Price => row.quote.last_done.clone(),
            Self::Change => format_change_percent(&row.quote.change_percent),
            Self::Volume if value == 0.0 => "0".into(),
            Self::Volume => format_compact_cn(value),
            _ if self.unit() == "亿" && value == 0.0 => "0".into(),
            _ if self.unit() == "亿" => format_compact_cn(value * 1e8),
            _ if self.unit() == "%" => format!("{value:.2}%"),
            _ => format!("{value:.2}"),
        }
    }
}

fn number(value: &str) -> Option<f64> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FilterGroup {
    Quotes,
    Size,
    Valuation,
    Profitability,
    Growth,
    Dividends,
}

pub(super) const GROUPS: [FilterGroup; 6] = [
    FilterGroup::Quotes,
    FilterGroup::Size,
    FilterGroup::Valuation,
    FilterGroup::Profitability,
    FilterGroup::Growth,
    FilterGroup::Dividends,
];

impl FilterGroup {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Quotes => "行情",
            Self::Size => "公司规模与财务",
            Self::Valuation => "估值",
            Self::Profitability => "盈利",
            Self::Growth => "成长",
            Self::Dividends => "股息",
        }
    }

    pub(super) fn metrics(self) -> &'static [Metric] {
        use Metric::*;
        match self {
            Self::Quotes => &[Price, Change, MonthChange, YearChange, Volume, Turnover],
            Self::Size => &[
                MarketCap, FloatMarketCap, Assets, Debt, DebtRatio, Leverage, BookValuePerShare,
                BookValueGrowth, Revenue, NetIncome, EarningsPerShare,
            ],
            Self::Valuation => &[MarketCap, Pe, Pb],
            Self::Profitability => &[ReturnOnEquity, NetMargin, ReturnOnAssets, AssetTurnover],
            Self::Growth => &[RevenueGrowth, ProfitGrowth, EarningsPerShareGrowth, AssetGrowth],
            Self::Dividends => &[
                Dividend, DividendPayout, FiveYearAverageDividend, DividendGrowth, DividendPerShare,
            ],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Limit {
    AtLeast,
    Below,
    Above,
}

impl Limit {
    fn symbol(self) -> &'static str {
        match self {
            Self::AtLeast => "≥",
            Self::Below => "<",
            Self::Above => ">",
        }
    }

    #[cfg(test)]
    fn matches(self, value: f64, threshold: f64) -> bool {
        match self {
            Self::AtLeast => value >= threshold,
            Self::Below => value < threshold,
            Self::Above => value > threshold,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct FilterField(Metric, Limit);

impl FilterField {
    pub(super) fn metric(self) -> Metric {
        self.0
    }
    pub(super) fn group(self) -> FilterGroup {
        self.0.group()
    }

    pub(super) fn is_upper_bound(self) -> bool {
        self.1 == Below
    }

    pub(super) fn label(self) -> String {
        format!("{} {} {}", self.0.label(), self.1.symbol(), self.0.unit())
            .trim_end()
            .to_owned()
    }

    /// 转成官方 filter（区间端）。本地 `Above`/`AtLeast` → `min`，`Below` → `max`。
    /// 市值与报表指标的筛选端点以「亿」接收金额。
    pub(super) fn official_filter(self, threshold: f64) -> crate::store::OfficialFilter {
        let key = self.0.official_key().to_owned();
        let value = self.0.to_official_unit(threshold);
        let text = format!("{value}");
        let (min, max) = match self.1 {
            Limit::Above | Limit::AtLeast => (Some(text), None),
            Limit::Below => (None, Some(text)),
        };
        crate::store::OfficialFilter {
            key,
            min,
            max,
            value: None,
        }
    }

    pub(super) fn condition(self, threshold: f64) -> String {
        format!(
            "{} {} {threshold}{}",
            self.0.label(),
            self.1.symbol(),
            self.0.unit()
        )
    }

    pub(super) fn parse(self, input: &str) -> Option<f64> {
        number(input).filter(|value| self.0.allows_negative() || *value >= 0.0)
    }
}

use Limit::{Above, AtLeast, Below};

const PRICE_MIN: FilterField = FilterField(Metric::Price, Above);
const CHANGE_MIN: FilterField = FilterField(Metric::Change, Above);
const TURNOVER_MIN: FilterField = FilterField(Metric::Turnover, AtLeast);
const CAP_MIN: FilterField = FilterField(Metric::MarketCap, Above);
const PE_MIN: FilterField = FilterField(Metric::Pe, AtLeast);
const PE_MAX: FilterField = FilterField(Metric::Pe, Below);
const PB_MIN: FilterField = FilterField(Metric::Pb, AtLeast);
const PB_MAX: FilterField = FilterField(Metric::Pb, Below);
const DIVIDEND_MIN: FilterField = FilterField(Metric::Dividend, Above);
const CHANGE_MAX: FilterField = FilterField(Metric::Change, Below);
const MONTH_MIN: FilterField = FilterField(Metric::MonthChange, Above);
const MONTH_MAX: FilterField = FilterField(Metric::MonthChange, Below);
const YEAR_MIN: FilterField = FilterField(Metric::YearChange, Above);
const CAP_MAX: FilterField = FilterField(Metric::MarketCap, Below);
const FLOAT_MAX: FilterField = FilterField(Metric::FloatMarketCap, Below);
const DEBT_MAX: FilterField = FilterField(Metric::Debt, Below);
const DEBT_RATIO_MAX: FilterField = FilterField(Metric::DebtRatio, Below);
const ROE_MIN: FilterField = FilterField(Metric::ReturnOnEquity, Above);
const MARGIN_MIN: FilterField = FilterField(Metric::NetMargin, Above);
const PROFIT_MIN: FilterField = FilterField(Metric::ProfitGrowth, Above);
const REVENUE_MIN: FilterField = FilterField(Metric::RevenueGrowth, Above);
const EPS_MIN: FilterField = FilterField(Metric::EarningsPerShareGrowth, Above);
const DIVIDEND_GROWTH_MIN: FilterField = FilterField(Metric::DividendGrowth, Above);

pub(super) const FILTER_FIELDS: [FilterField; 60] = [
    PRICE_MIN,
    CHANGE_MIN,
    TURNOVER_MIN,
    CAP_MIN,
    PE_MIN,
    PE_MAX,
    PB_MIN,
    PB_MAX,
    DIVIDEND_MIN,
    CHANGE_MAX,
    MONTH_MIN,
    MONTH_MAX,
    YEAR_MIN,
    CAP_MAX,
    FLOAT_MAX,
    DEBT_MAX,
    DEBT_RATIO_MAX,
    ROE_MIN,
    MARGIN_MIN,
    PROFIT_MIN,
    REVENUE_MIN,
    EPS_MIN,
    DIVIDEND_GROWTH_MIN,
    FilterField(Metric::Price, Below),
    FilterField(Metric::DebtRatio, AtLeast),
    FilterField(Metric::NetMargin, Below),
    FilterField(Metric::FloatMarketCap, AtLeast),
    FilterField(Metric::Debt, AtLeast),
    FilterField(Metric::Assets, AtLeast),
    FilterField(Metric::Assets, Below),
    FilterField(Metric::Leverage, AtLeast),
    FilterField(Metric::Leverage, Below),
    FilterField(Metric::BookValuePerShare, AtLeast),
    FilterField(Metric::BookValuePerShare, Below),
    FilterField(Metric::BookValueGrowth, AtLeast),
    FilterField(Metric::BookValueGrowth, Below),
    FilterField(Metric::Revenue, AtLeast),
    FilterField(Metric::Revenue, Below),
    FilterField(Metric::NetIncome, AtLeast),
    FilterField(Metric::NetIncome, Below),
    FilterField(Metric::EarningsPerShare, AtLeast),
    FilterField(Metric::EarningsPerShare, Below),
    FilterField(Metric::ReturnOnEquity, Below),
    FilterField(Metric::ProfitGrowth, Below),
    FilterField(Metric::RevenueGrowth, Below),
    FilterField(Metric::EarningsPerShareGrowth, Below),
    FilterField(Metric::Dividend, Below),
    FilterField(Metric::DividendGrowth, Below),
    FilterField(Metric::ReturnOnAssets, AtLeast),
    FilterField(Metric::ReturnOnAssets, Below),
    FilterField(Metric::AssetTurnover, AtLeast),
    FilterField(Metric::AssetTurnover, Below),
    FilterField(Metric::AssetGrowth, AtLeast),
    FilterField(Metric::AssetGrowth, Below),
    FilterField(Metric::DividendPayout, AtLeast),
    FilterField(Metric::DividendPayout, Below),
    FilterField(Metric::FiveYearAverageDividend, AtLeast),
    FilterField(Metric::FiveYearAverageDividend, Below),
    FilterField(Metric::DividendPerShare, AtLeast),
    FilterField(Metric::DividendPerShare, Below),
];

pub(super) type Thresholds = [Option<f64>; FILTER_FIELDS.len()];

pub(super) fn published_thresholds(filters: &[crate::store::OfficialFilter]) -> Option<Thresholds> {
    let mut result = [None; FILTER_FIELDS.len()];
    for filter in filters {
        if filter.value.as_deref().is_some_and(|v| !v.is_empty()) {
            return None;
        }
        let mut found = false;
        for (upper, bound) in [(false, &filter.min), (true, &filter.max)] {
            let Some(text) = bound.as_deref().filter(|s| !s.is_empty()) else {
                continue;
            };
            let n: f64 = text.parse().ok()?;
            let index = FILTER_FIELDS.iter().position(|field| {
                field.0.official_key() == filter.key && (field.1 == Below) == upper
            })?;
            let value = n / FILTER_FIELDS[index].0.to_official_unit(1.);
            if !value.is_finite() || result[index].replace(value).is_some() {
                return None;
            }
            found = true;
        }
        if !found {
            return None;
        }
    }
    invalid_range(&result).is_none().then_some(result)
}

pub(super) fn invalid_range(thresholds: &Thresholds) -> Option<FilterField> {
    let fields = || FILTER_FIELDS.into_iter().zip(thresholds.iter().copied());
    for (lower, value) in fields() {
        let Some(min) = value.filter(|_| lower.1 != Below) else {
            continue;
        };
        if fields().any(|(upper, value)| {
            upper == FilterField(lower.0, Below)
                && value.is_some_and(|max| {
                    max < min || (max == min && !(min == 0.0 && lower.0.supports_zero_range()))
                })
        }) {
            return Some(lower);
        }
    }
    None
}

#[cfg(test)]
pub(super) fn filter_matches(
    row: &ResultRow<'_>,
    thresholds: &Thresholds,
    deepseek_only: bool,
) -> bool {
    (!deepseek_only || row.fundamentals.is_some_and(|data| data.deepseek_concept))
        && FILTER_FIELDS
            .iter()
            .zip(thresholds)
            .all(|(field, threshold)| {
                threshold.is_none_or(|threshold| {
                    field
                        .0
                        .value(row)
                        .is_some_and(|value| field.1.matches(value, threshold))
                })
            })
}

#[derive(Clone, Copy)]
pub(super) struct Strategy {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) description: &'static str,
    pub(super) deepseek_only: bool,
    rules: &'static [(FilterField, f64)],
    us_defaults: &'static [(FilterField, f64)],
}

impl Strategy {
    const fn new(
        id: &'static str,
        label: &'static str,
        description: &'static str,
        rules: &'static [(FilterField, f64)],
    ) -> Self {
        Self {
            id,
            label,
            description,
            deepseek_only: false,
            rules,
            us_defaults: &[],
        }
    }

    const fn with_us_defaults(mut self, rules: &'static [(FilterField, f64)]) -> Self {
        self.us_defaults = rules;
        self
    }

    pub(super) fn available_in(self, market: MarketFilter) -> bool {
        !self.deepseek_only || supports_deepseek(market)
    }

    pub(super) fn thresholds(self, market: MarketFilter) -> Thresholds {
        let mut thresholds = [None; FILTER_FIELDS.len()];
        let overrides = if market == MarketFilter::Us {
            self.us_defaults
        } else {
            &[]
        };
        for (field, threshold) in self.rules.iter().chain(overrides) {
            let index = FILTER_FIELDS
                .iter()
                .position(|known| known == field)
                .expect("strategy uses an editable filter");
            thresholds[index] = Some(*threshold);
        }
        thresholds
    }

    pub(super) fn initial_group(self) -> FilterGroup {
        if self.rules.is_empty() {
            return FilterGroup::Quotes;
        }
        GROUPS
            .into_iter()
            .max_by_key(|group| {
                self.rules
                    .iter()
                    .filter(|(field, _)| field.group() == *group)
                    .count()
            })
            .unwrap_or(FilterGroup::Quotes)
    }
}

pub(super) const CUSTOM: Strategy = Strategy::new("scr-create-strategy", "自定义策略", "", &[]);
pub(super) const GAINERS: Strategy = Strategy::new(
    "scr-preset-gainers",
    "今日大涨股票",
    "日涨幅超过 20%",
    &[(CHANGE_MIN, 20.0)],
);
const DEEPSEEK: Strategy = Strategy {
    deepseek_only: true,
    ..Strategy::new(
        "scr-preset-deepseek",
        "DeepSeek 概念",
        "按 DeepSeek 概念成分筛选",
        &[],
    )
};

pub(super) fn supports_deepseek(market: MarketFilter) -> bool {
    matches!(market, MarketFilter::Hk | MarketFilter::Us)
}

pub(super) fn presets(market: MarketFilter) -> impl Iterator<Item = Strategy> {
    PRESETS
        .into_iter()
        .filter(move |strategy| strategy.available_in(market))
}

const PRESETS: [Strategy; 17] = [
    GAINERS,
    Strategy::new(
        "scr-preset-ytd",
        "今年增长冠军",
        "年内涨幅超过 100%，并满足所在市场的市值门槛",
        &[(CAP_MIN, 1.0), (YEAR_MIN, 100.0)],
    )
    .with_us_defaults(&[(CAP_MIN, 0.1)]),
    DEEPSEEK,
    Strategy::new(
        "scr-preset-uptrend",
        "近期持续上升",
        "近 1 月上涨超过 20%，当日涨幅低于 5%",
        &[(PRICE_MIN, 0.1), (CHANGE_MAX, 5.0), (MONTH_MIN, 20.0)],
    ),
    Strategy::new(
        "scr-preset-decline",
        "近期极速急跌",
        "近 1 月下跌超过 20%，当日下跌超过 5%",
        &[(PRICE_MIN, 0.1), (CHANGE_MAX, -5.0), (MONTH_MAX, -20.0)],
    ),
    Strategy::new(
        "scr-preset-profit-growth",
        "高盈利高成长",
        "营业净利率超过 40%，营收与净利润增幅均超过 80%",
        &[(MARGIN_MIN, 40.0), (PROFIT_MIN, 80.0), (REVENUE_MIN, 80.0)],
    ),
    Strategy::new(
        "scr-preset-earnings",
        "业绩上涨",
        "营收与净利润增幅均超过 50%",
        &[(PROFIT_MIN, 50.0), (REVENUE_MIN, 50.0)],
    ),
    Strategy::new(
        "scr-preset-value",
        "低估值",
        "有一定规模，市盈率低于 15 倍、市净率低于 1.5 倍",
        &[(CAP_MIN, 100.0), (PE_MAX, 15.0), (PB_MAX, 1.5)],
    )
    .with_us_defaults(&[(CAP_MIN, 10.0)]),
    Strategy::new(
        "scr-preset-low-leverage-growth",
        "高成长低杠杆",
        "资产负债率低于 40%，营收与净利润增幅均超过 80%",
        &[
            (DEBT_RATIO_MAX, 40.0),
            (PROFIT_MIN, 80.0),
            (REVENUE_MIN, 80.0),
        ],
    ),
    Strategy::new(
        "scr-preset-dividend",
        "高股息",
        "股息率超过 6%，股息保持增长",
        &[(DIVIDEND_MIN, 6.0), (DIVIDEND_GROWTH_MIN, 0.0)],
    ),
    Strategy::new(
        "scr-preset-low-debt",
        "低负债公司",
        "总负债较低，资产负债率低于 5%",
        &[(DEBT_MAX, 1.0), (DEBT_RATIO_MAX, 5.0)],
    )
    .with_us_defaults(&[(DEBT_MAX, 0.1)]),
    Strategy::new(
        "scr-preset-dividend-growth",
        "高股息稳健成长",
        "股息率超过 6%，营收增幅超过 15%",
        &[(REVENUE_MIN, 15.0), (DIVIDEND_MIN, 6.0)],
    ),
    Strategy::new(
        "scr-preset-small-cap-growth",
        "小盘轻资产快速成长股",
        "小盘且低负债，每股收益快速增长",
        &[
            (CAP_MIN, 20.0),
            (CAP_MAX, 200.0),
            (DEBT_RATIO_MAX, 20.0),
            (EPS_MIN, 25.0),
        ],
    )
    .with_us_defaults(&[(CAP_MIN, 3.0)]),
    Strategy::new(
        "scr-preset-canslim",
        "CAN SLIM 法则",
        "结合流通市值、净资产收益率和业绩增长",
        &[
            (CAP_MIN, 1.0),
            (FLOAT_MAX, 100.0),
            (ROE_MIN, 15.0),
            (PROFIT_MIN, 50.0),
            (REVENUE_MIN, 15.0),
            (EPS_MIN, 50.0),
        ],
    )
    .with_us_defaults(&[(CAP_MIN, 0.1), (FLOAT_MAX, 10.0)]),
    Strategy::new(
        "scr-preset-buffett",
        "巴菲特策略",
        "有一定规模，净资产收益率与营业净利率较高",
        &[(CAP_MIN, 10.0), (ROE_MIN, 15.0), (MARGIN_MIN, 40.0)],
    )
    .with_us_defaults(&[(CAP_MIN, 1.0)]),
    Strategy::new(
        "scr-preset-quality",
        "高质量盈利公司",
        "兼顾低负债、盈利能力与每股收益增长",
        &[
            (DEBT_RATIO_MAX, 30.0),
            (ROE_MIN, 10.0),
            (MARGIN_MIN, 30.0),
            (PROFIT_MIN, 5.0),
            (EPS_MIN, 10.0),
        ],
    ),
    Strategy::new(
        "scr-preset-graham",
        "格雷厄姆选股策略",
        "低估值且营收增长的公司",
        &[
            (CAP_MIN, 100.0),
            (REVENUE_MIN, 3.0),
            (PE_MAX, 15.0),
            (PB_MAX, 1.5),
        ],
    )
    .with_us_defaults(&[(CAP_MIN, 10.0)]),
];

#[cfg(test)]
mod tests {
    use super::{
        CAP_MIN, DEBT_MAX, FILTER_FIELDS, FLOAT_MAX, GAINERS, PE_MAX, PE_MIN, PRESETS, ResultRow,
        filter_matches, invalid_range, presets,
    };
    use crate::prefs::MarketFilter;
    use lb_contract::Quote;
    use std::collections::HashMap;

    fn fixture_fundamentals() -> HashMap<String, super::ScreenerFundamentals> {
        serde_json::from_str(include_str!("../../../fixtures/screener_samples.json")).unwrap()
    }

    #[test]
    fn daily_gain_requires_more_than_twenty_percent() {
        for (change, expected) in [
            ("0.201", true),
            ("0.20", false),
            ("0.199", false),
            ("", false),
            ("NaN", false),
        ] {
            let quote = Quote {
                change_percent: change.into(),
                ..Quote::default()
            };
            let row = ResultRow {
                quote: &quote,
                fundamentals: None,
            };
            assert_eq!(
                filter_matches(&row, &GAINERS.thresholds(MarketFilter::Cn), false),
                expected
            );
        }
    }

    #[test]
    fn published_ranges_roundtrip_to_one_search_condition_per_metric() {
        use super::published_thresholds;
        use crate::store::{OfficialFilter, ScreenerMarket, search_body};
        let captured = serde_json::json!([{ "key":"filter_marketcap", "min":"0.1" }, {"key":"filter_prevclose", "min":"5", "max":"20"}]);
        let filters: Vec<OfficialFilter> = serde_json::from_value(captured.clone()).unwrap();
        let values = published_thresholds(&filters).unwrap();
        let args: Vec<_> = FILTER_FIELDS
            .iter()
            .zip(values)
            .filter_map(|(f, v)| v.map(|value| f.official_filter(value)))
            .collect();
        let body = search_body(ScreenerMarket::Us, &args, &[], &[], 0, 50);
        let result = body["filters"].as_array().unwrap();
        assert_eq!(result.len(), 2);
        assert!(
            captured
                .as_array()
                .unwrap()
                .iter()
                .all(|item| result.contains(item))
        );
        assert!(
            published_thresholds(&[OfficialFilter {
                key: "unknown".into(),
                ..filters[0].clone()
            }])
            .is_none()
        );
    }

    #[test]
    fn presets_have_unique_ids_and_editable_conditions() {
        let mut ids = std::collections::HashSet::new();
        for strategy in PRESETS {
            assert!(ids.insert(strategy.id), "{}", strategy.label);
            assert_eq!(
                strategy
                    .thresholds(MarketFilter::Us)
                    .iter()
                    .flatten()
                    .count(),
                strategy.rules.len()
            );
        }
    }

    #[test]
    fn valuation_filter_checks_both_bounds() {
        let quote = Quote::default();
        let values = fixture_fundamentals();
        let fundamentals = values.get("00700.HK").unwrap();
        let row = ResultRow {
            quote: &quote,
            fundamentals: Some(fundamentals),
        };
        let mut thresholds = FILTER_FIELDS.map(|field| match field {
            PE_MIN => Some(fundamentals.pe),
            PE_MAX => Some(fundamentals.pe + 1.0),
            _ => None,
        });
        assert!(invalid_range(&thresholds).is_none());
        assert!(filter_matches(&row, &thresholds, false));

        let lower = FILTER_FIELDS
            .iter()
            .position(|field| *field == PE_MIN)
            .unwrap();
        thresholds[lower] = Some(fundamentals.pe + 0.5);
        assert!(!filter_matches(&row, &thresholds, false));

        thresholds[lower] = Some(fundamentals.pe + 1.0);
        assert!(invalid_range(&thresholds).is_some());
    }

    #[test]
    fn catalog_and_monetary_thresholds_follow_the_selected_market() {
        let cn = MarketFilter::Cn;
        let hk = MarketFilter::Hk;
        let us = MarketFilter::Us;
        assert_eq!(presets(cn).count(), 16);
        assert_eq!(presets(hk).count(), 17);
        assert_eq!(presets(us).count(), 17);
        assert!(!presets(cn).any(|preset| preset.deepseek_only));
        assert!(presets(hk).any(|preset| preset.deepseek_only));
        assert!(presets(us).any(|preset| preset.deepseek_only));

        for (id, field, local, american) in [
            ("scr-preset-ytd", CAP_MIN, 1.0, 0.1),
            ("scr-preset-value", CAP_MIN, 100.0, 10.0),
            ("scr-preset-low-debt", DEBT_MAX, 1.0, 0.1),
            ("scr-preset-small-cap-growth", CAP_MIN, 20.0, 3.0),
            ("scr-preset-canslim", CAP_MIN, 1.0, 0.1),
            ("scr-preset-canslim", FLOAT_MAX, 100.0, 10.0),
            ("scr-preset-buffett", CAP_MIN, 10.0, 1.0),
            ("scr-preset-graham", CAP_MIN, 100.0, 10.0),
        ] {
            let preset = PRESETS.into_iter().find(|preset| preset.id == id).unwrap();
            let index = FILTER_FIELDS
                .iter()
                .position(|filter| *filter == field)
                .unwrap();
            assert_eq!(preset.thresholds(cn)[index], Some(local), "{id}");
            assert_eq!(preset.thresholds(hk)[index], Some(local), "{id}");
            assert_eq!(preset.thresholds(us)[index], Some(american), "{id}");
        }
    }

    #[test]
    fn each_preset_filters_each_market_with_fixture() {
        let fundamentals = fixture_fundamentals();
        let quotes: Vec<_> = [
            ("DEMO-GROWTH.SZ", 12.55, 10.30, 860_000),
            ("DEMO-DOWN.SH", 8.60, 9.30, 720_000),
            ("DEMO-INCOME.SH", 7.20, 7.28, 650_000),
            ("DEMO-GROWTH.HK", 11.20, 9.00, 920_000),
            ("DEMO-DOWN.HK", 6.60, 7.25, 750_000),
            ("DEMO-INCOME.HK", 6.40, 6.50, 800_000),
            ("03896.HK", 3.12, 3.15, 1_240_000),
            ("00992.HK", 16.22, 17.40, 2_080_000),
            ("NVDA.US", 143.16, 148.20, 19_400_000),
            ("CRM.US", 195.50, 193.25, 3_820_000),
            ("DEMO-GROWTH.US", 12.45, 10.05, 860_000),
            ("DEMO-DOWN.US", 6.35, 7.10, 570_000),
            ("DEMO-INCOME.US", 7.60, 7.55, 700_000),
            ("600519.SH", 1528.60, 1512.00, 3_420_000),
            ("300750.SZ", 268.40, 261.80, 24_860_000),
            ("00700.HK", 412.60, 405.20, 18_540_000),
            ("000858.SZ", 146.85, 145.10, 15_230_000),
            ("601318.SH", 55.20, 54.45, 62_100_000),
            ("600036.SH", 38.92, 39.20, 51_800_000),
            ("002594.SZ", 294.50, 288.90, 19_400_000),
            ("09988.HK", 88.35, 86.70, 64_300_000),
            ("03690.HK", 174.20, 176.80, 31_200_000),
            ("01810.HK", 28.95, 27.90, 142_000_000),
            ("00941.HK", 73.60, 73.15, 16_900_000),
        ]
        .into_iter()
        .map(|(symbol, last, prev, volume)| Quote {
            symbol: symbol.to_owned(),
            last_done: format!("{last:.2}"),
            change_percent: format!("{:.4}", (last - prev) / prev),
            volume,
            turnover: last * volume as f64,
            ..Quote::default()
        })
        .collect();

        for market in [MarketFilter::Cn, MarketFilter::Hk, MarketFilter::Us] {
            let rows: Vec<_> = quotes
                .iter()
                .filter(|quote| market.matches_symbol(&quote.symbol))
                .map(|quote| ResultRow {
                    quote,
                    fundamentals: fundamentals.get(&quote.symbol),
                })
                .collect();
            for strategy in presets(market) {
                let thresholds = strategy.thresholds(market);
                let matches = rows
                    .iter()
                    .filter(|row| filter_matches(row, &thresholds, strategy.deepseek_only))
                    .count();
                assert!(
                    (1..rows.len()).contains(&matches),
                    "{} {}: {matches}/{} matches",
                    market.label(),
                    strategy.label,
                    rows.len()
                );
            }
        }
    }
}
