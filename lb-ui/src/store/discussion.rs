//! 个股「讨论」面板数据。
//!
//! **实测结论：`/v2/social/comments` 拿不到个股讨论帖。**
//!
//! 已逐个试过的参数组合（全部 HTTP 200 且 `total: 0`）：
//!   - `counter_id=ST/SH/600519`
//!   - `topic_id=ST/SH/600519`
//!   - `symbol=600519.SH`
//!   - `target_type` × {stock, counter, security, topic, post, article}
//!     + `target_id=ST/SH/600519`
//!
//! `target_type`/`target_id` 才是官方参数对（从二进制里挨着
//! `/v2/social/comments` 捞到），但个股本身不是 comment 的 target ——
//! 它要的是一条 **topic 的 id**，评论挂在具体帖子下面。
//!
//! 而 `/v2/social/topics?counter_id=` 也**不按 counter_id 过滤**：
//! 用 `ST/SH/600519` 请求，返回的却是 NBIS / CRWV / MDR / 快手 / 阿里
//! 的资讯长文，`detail_url` 全是 `m.lbctrl.com/social/<id>` 文章页，
//! `comments_count` 恒为 0。`total=25698` 是全站文章总数。
//!
//! 所以目前没有可靠的「个股股民讨论」数据源。面板如实告知，
//! 不拿资讯文章冒充讨论、也不编造空态。

use lb_client::{LbClient, RestResponse, desktop_counter_id};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;

#[derive(Deserialize)]
pub struct DiscussionComment {
    #[serde(default, deserialize_with = "optional", alias = "author_nickname")]
    nickname: Option<String>,
    #[serde(default, deserialize_with = "optional", alias = "user")]
    author: Option<Author>,
    #[serde(default, deserialize_with = "optional", alias = "text")]
    content: Option<String>,
    #[serde(
        default,
        deserialize_with = "time_label",
        alias = "timestamp",
        alias = "create_time"
    )]
    pub created_at: Option<String>,
    #[serde(default, deserialize_with = "like_count", alias = "likes_count")]
    pub like_count: Option<u64>,
}

#[derive(Deserialize)]
struct Author {
    #[serde(default, deserialize_with = "optional", alias = "name")]
    nickname: Option<String>,
}

impl DiscussionComment {
    pub fn nickname(&self) -> Option<&str> {
        self.nickname
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| self.author.as_ref()?.nickname.as_deref())
            .filter(|name| !name.trim().is_empty())
    }

    pub fn content(&self) -> Option<&str> {
        self.content
            .as_deref()
            .filter(|text| !text.trim().is_empty())
    }
}

fn optional<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(deserializer)?).ok())
}

fn like_count<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value.as_u64().or_else(|| value.as_str()?.parse().ok()))
}

fn time_label<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    fn format_time(value: Value) -> Option<String> {
        let timestamp = value
            .as_i64()
            .or_else(|| value.as_str()?.trim().parse().ok());
        let time = match timestamp {
            Some(ms) if ms.unsigned_abs() >= 100_000_000_000 => {
                chrono::DateTime::from_timestamp_millis(ms)?
            }
            Some(seconds) => chrono::DateTime::from_timestamp_secs(seconds)?,
            None => {
                let text = value.as_str()?.trim();
                return (!text.is_empty()).then(|| text.to_owned());
            }
        };
        let offset = chrono::FixedOffset::east_opt(8 * 3600)?;
        let local = time.naive_utc().checked_add_offset(offset)?;
        Some(local.format("%Y-%m-%d %H:%M").to_string())
    }

    Ok(format_time(Value::deserialize(deserializer)?))
}

fn parse_comments(data: &Value) -> Option<Vec<DiscussionComment>> {
    let rows = data.as_array().or_else(|| {
        ["comments", "list", "items"]
            .iter()
            .find_map(|key| data.get(key)?.as_array())
    })?;
    let comments: Vec<_> = rows
        .iter()
        .filter(|row| row.is_object())
        .filter_map(|row| DiscussionComment::deserialize(row).ok())
        .filter(|comment| {
            comment.content().is_some()
                || comment.nickname().is_some()
                || comment.created_at.is_some()
                || comment.like_count.is_some()
        })
        .collect();
    (rows.is_empty() || !comments.is_empty()).then_some(comments)
}

pub(super) async fn load(client: &LbClient, symbol: &str) -> Option<Vec<DiscussionComment>> {
    probe(symbol, async |query| client.social_comments(&query).await).await
}

async fn probe(
    symbol: &str,
    mut fetch: impl AsyncFnMut([(&str, &str); 3]) -> lb_client::Result<RestResponse<Value>>,
) -> Option<Vec<DiscussionComment>> {
    let counter_id = desktop_counter_id(symbol);
    let mut empty = None;
    for (key, value) in [
        ("counter_id", counter_id.as_str()),
        ("topic_id", counter_id.as_str()),
        ("symbol", symbol),
    ] {
        let query = [(key, value), ("offset", "0"), ("limit", "20")];
        match fetch(query).await {
            Ok(response) => match parse_comments(&response.data) {
                Some(comments) => {
                    eprintln!(
                        "讨论 {symbol}：{key} 探测 HTTP {}，有效评论 {} 条",
                        response.status.as_u16(),
                        comments.len()
                    );
                    if !comments.is_empty() {
                        return Some(comments);
                    }
                    empty = Some(comments);
                }
                None => eprintln!(
                    "讨论 {symbol}：{key} 探测 HTTP {}，评论列表缺失或内容无效",
                    response.status.as_u16()
                ),
            },
            Err(error) => eprintln!("讨论 {symbol}：{key} 探测失败：{error}"),
        }
    }
    empty
}

#[cfg(test)]
mod tests {
    use lb_client::LbError;
    use serde_json::json;

    use super::{RestResponse, parse_comments, probe};

    #[test]
    fn parses_sparse_comments_and_skips_invalid_rows() {
        let data = json!({"comments": [
            null,
            {},
            {"author":{"nickname":"海风"}, "text":"关注这只股票", "timestamp":1767225600000_i64, "likes_count":"12"},
            {"nickname":false, "content":"继续观察", "create_time":{}, "like_count":[]},
            {"nickname":"小林", "like_count":0}
        ]});
        let rows = parse_comments(&data).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].nickname(), Some("海风"));
        assert_eq!(rows[0].content(), Some("关注这只股票"));
        assert_eq!(rows[0].created_at.as_deref(), Some("2026-01-01 08:00"));
        assert_eq!(rows[0].like_count, Some(12));
        assert_eq!(rows[1].nickname(), None);
        assert_eq!(rows[1].content(), Some("继续观察"));
        assert_eq!(rows[1].created_at, None);
        assert_eq!(rows[1].like_count, None);
        assert_eq!(rows[2].content(), None);
        assert_eq!(rows[2].like_count, Some(0));
    }

    #[test]
    fn distinguishes_empty_lists_from_unknown_payloads() {
        assert!(parse_comments(&json!([])).unwrap().is_empty());
        assert!(parse_comments(&json!({"list":[{"text":" "}]})).is_none());
        assert!(parse_comments(&json!({"comments":null})).is_none());
        assert!(parse_comments(&json!(null)).is_none());
    }

    #[tokio::test]
    async fn probes_in_order_after_empty_and_error_responses() {
        let mut attempts = Vec::new();
        let comments = probe("00700.HK", async |query| {
            let (parameter, value) = query[0];
            attempts.push((parameter.to_owned(), value.to_owned()));
            assert_eq!(query[1..], [("offset", "0"), ("limit", "20")]);
            let status = 200_u16.try_into().unwrap();
            let data = match parameter {
                "counter_id" => json!({"comments": []}),
                "topic_id" => {
                    return Err(LbError::Rest {
                        endpoint: "/v2/social/comments".into(),
                        status,
                        code: Some(400000),
                    });
                }
                _ => json!([{"content":"讨论内容"}]),
            };
            Ok(RestResponse { status, data })
        })
        .await;
        assert_eq!(
            attempts
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect::<Vec<_>>(),
            [
                ("counter_id", "ST/HK/700"),
                ("topic_id", "ST/HK/700"),
                ("symbol", "00700.HK"),
            ]
        );
        assert_eq!(comments.unwrap()[0].content(), Some("讨论内容"));
    }

    #[tokio::test]
    async fn returns_none_if_all_probes_fail() {
        let mut attempts = 0;
        let result = probe("US/AAPL", async |_| {
            attempts += 1;
            Err(LbError::Invalid("test response"))
        })
        .await;
        assert_eq!(attempts, 3);
        assert!(result.is_none());
    }

    #[tokio::test]
    async fn keeps_a_confirmed_empty_list_when_other_probes_fail() {
        let result = probe("US/AAPL", async |query| match query[0].0 {
            "counter_id" => Ok(RestResponse {
                status: 200_u16.try_into().unwrap(),
                data: json!({"comments": []}),
            }),
            "topic_id" => Ok(RestResponse {
                status: 200_u16.try_into().unwrap(),
                data: json!({"comments": [{}]}),
            }),
            _ => Err(LbError::Invalid("test response")),
        })
        .await;
        assert!(result.unwrap().is_empty());
    }
}
