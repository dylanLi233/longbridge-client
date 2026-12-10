use chrono::{DateTime, Months, NaiveDate, Utc};
use lb_contract::Candle;

use super::{BacktestRun, BacktestTrade, SignalDirection};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MovingAverageCross {
    fast: usize,
    slow: usize,
    pub(super) position_percent: f64,
}

impl Default for MovingAverageCross {
    fn default() -> Self {
        Self {
            fast: 10,
            slow: 30,
            position_percent: 50.,
        }
    }
}

impl MovingAverageCross {
    /// Accept the two equivalent forms emitted by the built-in and new-strategy templates.
    pub(super) fn parse(code: &str) -> Result<Self, &'static str> {
        let code = code.trim();
        let body = if let Some(meta) = code.strip_prefix("meta") {
            let (_, body) = meta
                .trim_start()
                .strip_prefix('{')
                .and_then(|meta| meta.split_once('}'))
                .ok_or("策略的 meta 块不完整。")?;
            body
        } else {
            code
        };
        let compact: String = body
            .lines()
            .map(|line| line.split_once("//").map_or(line, |(before, _)| before))
            .flat_map(str::chars)
            .filter(|ch| !ch.is_whitespace())
            .collect();
        let (parameters, body) = compact
            .strip_prefix("param{")
            .and_then(|code| code.split_once('}'))
            .ok_or("请在 param 块中设置 FAST 和 SLOW。")?;
        let (mut fast, mut slow) = (None, None);
        for parameter in parameters.trim_end_matches(',').split(',') {
            let (key, value) = parameter.split_once('=').ok_or("均线参数格式无效。")?;
            let value = value.parse::<usize>().map_err(|_| "均线周期须为整数。")?;
            match key {
                "FAST" if fast.is_none() => fast = Some(value),
                "SLOW" if slow.is_none() => slow = Some(value),
                _ => return Err("均线参数须包含且只包含 FAST 和 SLOW。"),
            }
        }
        let (fast, slow) = fast
            .zip(slow)
            .filter(|&(fast, slow)| fast > 0 && fast < slow && slow <= 120)
            .ok_or("周期须满足 1 ≤ FAST < SLOW ≤ 120。")?;
        let (body, fast_expr, slow_expr) =
            match body.strip_prefix("fast_ma=ma(close,FAST)slow_ma=ma(close,SLOW)") {
                Some(body) => (body, "fast_ma", "slow_ma"),
                None => (body, "ma(close,FAST)", "ma(close,SLOW)"),
            };
        let open = format!("ifcrossover({fast_expr},{slow_expr}){{open_long(qty=position_pct(");
        let close = format!("))}}ifcrossunder({fast_expr},{slow_expr}){{close_long()}}");
        let position_percent = body
            .strip_prefix(&open)
            .and_then(|body| body.strip_suffix(&close))
            .ok_or("本地回测支持双均线金叉开多、死叉平仓。请使用策略模板中的信号结构。")?
            .parse::<f64>()
            .ok()
            .filter(|value| *value > 0. && *value <= 100.)
            .ok_or("position_pct 须大于 0 且不超过 100。")?;
        Ok(Self {
            fast,
            slow,
            position_percent,
        })
    }

    pub(super) fn label(self) -> String {
        format!("双均线交叉（{} / {}）", self.fast, self.slow)
    }
}

#[derive(Clone, Copy)]
pub(super) enum DateRange {
    RecentMonths(u32),
    Between(NaiveDate, NaiveDate),
}

#[derive(Clone, Copy)]
pub(super) enum PositionSize {
    Fraction(f64),
    Shares(u64),
}

pub(super) struct Request {
    pub(super) strategy: MovingAverageCross,
    pub(super) id: String,
    pub(super) symbol: String,
    pub(super) range: DateRange,
    pub(super) initial_cash: f64,
    pub(super) slippage: f64,
    pub(super) commission: f64,
    pub(super) position: PositionSize,
    pub(super) as_of: DateTime<Utc>,
}

impl Request {
    pub(super) fn run(self, candles: Vec<Candle>) -> Result<BacktestRun, String> {
        let (zone, close_minute) = match self.symbol.rsplit('.').next() {
            Some("US") => ("America/New_York", 16 * 60),
            Some("HK") => ("Asia/Hong_Kong", 16 * 60 + 10),
            Some("SG") => ("Asia/Singapore", 17 * 60 + 16),
            Some("SH" | "SZ") => ("Asia/Shanghai", 15 * 60),
            _ => return Err("标的市场没有对应的收盘时间".into()),
        };
        let zone = jiff::tz::TimeZone::get(zone).map_err(|e| format!("读取交易所时区失败：{e}"))?;
        let local = |time: DateTime<Utc>| -> Result<_, String> {
            let ts = jiff::Timestamp::from_second(time.timestamp()).map_err(|e| e.to_string())?;
            let z = zone.to_datetime(ts);
            let day = NaiveDate::from_ymd_opt(z.year().into(), z.month() as u32, z.day() as u32)
                .ok_or("交易日期无效")?;
            Ok((day, i32::from(z.hour()) * 60 + i32::from(z.minute())))
        };
        let (today, minute) = local(self.as_of)?;
        let (from, to) = match self.range {
            DateRange::RecentMonths(months) => (
                today.checked_sub_months(Months::new(months)).ok_or("回测区间无效")?,
                today,
            ),
            DateRange::Between(from, to) if from < to && to <= today => (from, to),
            DateRange::Between(..) => return Err("回测起始日期须早于结束日期，结束日期不能晚于交易所今天".into()),
        };
        let mut days = Vec::with_capacity(candles.len());
        for candle in candles {
            let time = if candle.time.unsigned_abs() >= 100_000_000_000 {
                DateTime::from_timestamp_millis(candle.time)
            } else {
                DateTime::from_timestamp(candle.time, 0)
            };
            let time = time.ok_or("日线含有无效的交易日期")?;
            // A UTC midnight daily key carries a date; session instants carry local time.
            let day = if time.time() == chrono::NaiveTime::MIN {
                time.date_naive()
            } else {
                local(time)?.0
            };
            if day > to || (day == today && minute < close_minute) {
                continue;
            }
            if ![candle.open, candle.close]
                .into_iter()
                .all(|price| price.is_finite() && price > 0.)
            {
                return Err(format!("{day} 日线的开盘价或收盘价无效"));
            }
            days.push((day, candle));
        }
        days.sort_by_key(|&(day, _)| day);
        if days.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err("历史日线含重复交易日".into());
        }
        let (last_day, last) = *days.last().ok_or("暂无已完成的历史日线")?;
        let MovingAverageCross { fast, slow, .. } = self.strategy;
        let start = days.partition_point(|(day, _)| *day < from);
        if matches!(self.range, DateRange::Between(..)) && start <= slow {
            return Err(format!("所选起始日期前的日线不足，至少需要 {} 根预热日线", slow + 1));
        }
        let start = start.max(slow + 1);
        if days.len().saturating_sub(start) < 2 {
            return Err(format!(
                "区间内日线不足，双均线计算需要至少 {slow} 根预热日线和两个回测交易日"
            ));
        }
        let (first_day, first) = days[start];
        let spread = |end: usize| {
            let average = |period| {
                days[end - period..end]
                    .iter()
                    .map(|(_, candle)| candle.close)
                    .sum::<f64>()
                    / period as f64
            };
            average(fast) - average(slow)
        };
        let mut previous = spread(start - 1);
        let mut cash = self.initial_cash;
        let mut position: Option<(u64, f64)> = None;
        let mut trades = Vec::new();
        let mut daily_pnl = Vec::new();
        let mut equity = cash;
        let mut peak = cash;
        let mut max_drawdown: f64 = 0.;
        for (index, &(day, candle)) in days.iter().enumerate().skip(start) {
            // A signal at the previous close can first be filled at this open.
            let current = spread(index);
            if let Some((qty, cost)) = position {
                if previous >= 0. && current < 0. {
                    let price = candle.open * (1. - self.slippage);
                    let proceeds = price * qty as f64;
                    let commission = proceeds * self.commission;
                    cash += proceeds - commission;
                    trades.push(self.trade(
                        day,
                        SignalDirection::CloseLong,
                        price,
                        qty,
                        Some(proceeds - commission - cost),
                    ));
                    position = None;
                }
            } else if previous <= 0. && current > 0. {
                let price = candle.open * (1. + self.slippage);
                let unit_cost = price * (1. + self.commission);
                let qty = match self.position {
                    PositionSize::Fraction(fraction) => (cash * fraction / unit_cost).floor() as u64,
                    PositionSize::Shares(shares) => shares,
                };
                let cost = qty as f64 * unit_cost;
                if qty > 0 && cost <= cash {
                    cash -= cost;
                    position = Some((qty, cost));
                    trades.push(self.trade(day, SignalDirection::OpenLong, price, qty, None));
                }
            }
            previous = current;
            let market_value = position.map_or(0., |(qty, _)| qty as f64 * candle.close);
            let next_equity = cash + market_value;
            daily_pnl.push((next_equity / equity - 1.) * 100.);
            equity = next_equity;
            peak = peak.max(equity);
            max_drawdown = max_drawdown.max((1. - equity / peak) * 100.);
        }
        let realized = || trades.iter().filter_map(|trade| trade.pnl);
        let wins: Vec<_> = realized().filter(|pnl| *pnl > 0.).collect();
        let losses: Vec<_> = realized().filter(|pnl| *pnl < 0.).collect();
        let trade_count = realized().count() as u32;
        let win_count = wins.len() as u32;
        let profit_loss_ratio = (!wins.is_empty() && !losses.is_empty()).then(|| {
            (wins.iter().sum::<f64>() / wins.len() as f64)
                / (-losses.iter().sum::<f64>() / losses.len() as f64)
        });
        trades.reverse();
        let sample_count = daily_pnl.len() as f64;
        let mean = daily_pnl.iter().sum::<f64>() / sample_count;
        let sharpe = (daily_pnl
            .iter()
            .map(|change| (change - mean).powi(2))
            .sum::<f64>()
            / (sample_count - 1.))
            .sqrt();
        let sortino = (daily_pnl
            .iter()
            .map(|change| change.min(0.).powi(2))
            .sum::<f64>()
            / sample_count)
            .sqrt();
        let risk_ratio =
            |deviation: f64| (deviation > 0.).then(|| mean / deviation * 252_f64.sqrt());
        let relative_equity = equity / self.initial_cash;
        let strategy_return = (relative_equity - 1.) * 100.;
        let benchmark_return = (last.close / first.open - 1.) * 100.;
        let annualized_return =
            (relative_equity.powf(365.25 / (last_day - first_day).num_days() as f64) - 1.) * 100.;
        if ![
            strategy_return,
            benchmark_return,
            annualized_return,
            max_drawdown,
        ]
        .into_iter()
        .all(f64::is_finite)
        {
            return Err("回测结果超出数值范围，请检查历史行情与初始资金".into());
        }
        let sizing = match self.position {
            PositionSize::Fraction(fraction) => format!("单次投入可用资金的 {:.2}%", fraction * 100.),
            PositionSize::Shares(shares) => format!("固定 {shares} 股，资金不足时跳过开仓"),
        };
        Ok(BacktestRun {
            id: self.id,
            strategy_name: self.strategy.label(),
            symbol: self.symbol,
            range_label: format!("{first_day} 至 {last_day} · {} 个交易日", daily_pnl.len()),
            created_at: Utc::now()
                .with_timezone(&chrono::Local)
                .format("%m/%d %H:%M")
                .to_string(),
            strategy_return,
            annualized_return,
            benchmark_return,
            excess_return: strategy_return - benchmark_return,
            max_drawdown,
            trade_count,
            win_count,
            profit_loss_ratio,
            sharpe_ratio: risk_ratio(sharpe),
            sortino_ratio: risk_ratio(sortino),
            daily_pnl,
            trades,
            assumptions: format!(
                "收盘确认信号，在下一交易日开盘模拟成交。初始本金 {:.2}，{sizing}。单边滑点 {:.2}%，手续费 {:.2}%。税费和每手股数未计入。基准为同期持有同一标的。",
                self.initial_cash,
                self.slippage * 100.,
                self.commission * 100.
            ),
        })
    }

    fn trade(
        &self,
        day: NaiveDate,
        direction: SignalDirection,
        price: f64,
        qty: u64,
        pnl: Option<f64>,
    ) -> BacktestTrade {
        BacktestTrade {
            time: day.to_string(),
            symbol: self.symbol.clone(),
            direction,
            price,
            qty,
            commission: price * qty as f64 * self.commission,
            pnl,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history() -> (Request, Vec<Candle>) {
        let from = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
        let candles = (0..65)
            .map(|day| {
                let day_time = (from + chrono::Days::new(day))
                    .and_hms_opt(0, 0, 0)
                    .unwrap();
                Candle {
                    time: day_time.and_utc().timestamp(),
                    open: match day {
                        36 => 20.,
                        53 => 12.,
                        _ => 10.,
                    },
                    close: if (35..45).contains(&day) {
                        30.
                    } else if day >= 45 {
                        2.
                    } else {
                        10.
                    },
                    high: 30.,
                    low: 2.,
                    volume: 100,
                    turnover: 1000.,
                }
            })
            .collect();
        let request = Request {
            strategy: MovingAverageCross::default(),
            id: "test".into(),
            symbol: "AAPL.US".into(),
            range: DateRange::RecentMonths(3),
            initial_cash: 1000.,
            slippage: 0.01,
            commission: 0.0,
            position: PositionSize::Fraction(0.5),
            as_of: (from + chrono::Days::new(64))
                .and_hms_opt(15, 0, 0)
                .unwrap()
                .and_utc(),
        };
        (request, candles)
    }

    #[test]
    fn fills_at_next_open_and_excludes_todays_bar() {
        let (request, candles) = history();
        let run = request.run(candles).unwrap();
        assert_eq!(run.trades.len(), 2);
        let buy = &run.trades[1];
        assert_eq!(buy.time, "2025-02-06");
        assert_eq!(buy.symbol, "AAPL.US");
        assert_eq!(buy.qty, 24);
        assert!((buy.price - 20.2).abs() < 1e-9);
        assert_eq!(buy.pnl, None);
        assert_eq!(run.trade_count, 1);
        assert!(run.range_label.contains("2025-03-05"));
        assert!(run.profit_loss_ratio.is_none());
    }

    #[test]
    fn custom_dates_and_fixed_shares_include_both_commissions() {
        let (mut request, candles) = history();
        let date = |value: &str| value.parse::<NaiveDate>().unwrap();
        request.range = DateRange::Between(date("2025-02-05"), date("2025-03-01"));
        request.position = PositionSize::Shares(10);
        request.commission = 0.01;

        let run = request.run(candles).unwrap();
        assert!(run.range_label.starts_with("2025-02-05 至 2025-03-01"));
        let [sell, buy] = run.trades.as_slice() else {
            panic!("expected an entry and an exit");
        };
        assert_eq!(buy.qty, 10);
        assert_eq!(sell.qty, 10);
        assert!((buy.commission - 2.02).abs() < 1e-9);
        assert!((sell.commission - sell.price * 0.1).abs() < 1e-9);
        let net = (sell.price - buy.price) * 10. - buy.commission - sell.commission;
        assert!((sell.pnl.unwrap() - net).abs() < 1e-9);
        assert!((run.strategy_return - net / 10.).abs() < 1e-9);

        let (mut request, candles) = history();
        request.range = DateRange::Between(date("2025-01-10"), date("2025-03-01"));
        assert!(matches!(request.run(candles), Err(message) if message.contains("预热")));
    }

    #[test]
    fn final_day_uses_exchange_close_including_us_dst() {
        for (symbol, date, hour, minute) in [
            ("600519.SH", "2025-03-06", 7, 0),
            ("000001.SZ", "2025-03-06", 7, 0),
            ("00700.HK", "2025-03-06", 8, 10),
            ("D05.SG", "2025-03-06", 9, 16),
            ("AAPL.US", "2025-03-06", 21, 0),
            ("AAPL.US", "2025-06-06", 20, 0),
        ] {
            let day = date.parse::<NaiveDate>().unwrap();
            let close = day.and_hms_opt(hour, minute, 0).unwrap().and_utc();
            for (offset, included) in [(-1, false), (0, true)] {
                let (mut req, mut candles) = history();
                let end = candles.last().unwrap().time;
                for candle in &mut candles {
                    candle.time += day.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp() - end;
                }
                req.symbol = symbol.into();
                req.as_of = close + chrono::Duration::seconds(offset);
                assert_eq!(
                    req.run(candles)
                        .unwrap()
                        .range_label
                        .contains(&format!("至 {date}")),
                    included,
                    "{symbol} {date} {offset}"
                );
            }
        }
    }

    #[test]
    fn custom_script_controls_periods_and_position() {
        let code = r#"
            meta { title = "本地策略", type = "strategy" }
            param { FAST = 5, SLOW = 20 }
            if crossover(ma(close, FAST), ma(close, SLOW)) { open_long(qty = position_pct(25)) }
            if crossunder(ma(close, FAST), ma(close, SLOW)) { close_long() }
        "#;
        let strategy = MovingAverageCross::parse(code).unwrap();
        assert_eq!(
            strategy,
            MovingAverageCross {
                fast: 5,
                slow: 20,
                position_percent: 25.
            }
        );
        let (mut request, candles) = history();
        request.strategy = strategy;
        request.position = PositionSize::Fraction(strategy.position_percent / 100.);
        let run = request.run(candles).unwrap();
        assert_eq!(run.strategy_name, "双均线交叉（5 / 20）");
        assert_eq!(run.trades.last().unwrap().qty, 12);
        assert!(MovingAverageCross::parse(&code.replace("SLOW = 20", "SLOW = 5")).is_err());
        assert!(MovingAverageCross::parse(&code.replace("close_long()", "open_short()")).is_err());
        assert!(MovingAverageCross::parse(super::super::MA_CROSS_CODE).is_ok());
    }

    #[test]
    fn insufficient_history_cannot_create_a_report() {
        let (request, mut candles) = history();
        candles.truncate(30);
        assert!(matches!(request.run(candles), Err(message) if message.contains("预热")));
    }
}
