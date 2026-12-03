//! 个股右侧栏「资讯 / 讨论」面板数据。
//!
//! 数据源：`/v2/social/topics`（实测 200，返回 `{ topics, hots, total }`）。
//!
//! **为什么 news 面板也走这个接口**：二进制里确有 `/social/security/articles`
//! 这个路径，但实测任何参数组合都返回 `400 / 1901400`（参数校验失败），
//! 属内部或需特殊权限的接口。而 `social/topics` 返回的 `topics[]` 本身就带
//! `body`（HTML 正文）、`cover`、`detail_url`、`created_at`，正是资讯文章形态。
//! 与其硬猜一个 400 的接口，用已验证的数据源更可靠。

use lb_client::{LbClient, desktop_counter_id};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct Topic {
    /// 已剥离 HTML 标签的纯文本正文（面板里只做纯文本渲染）
    pub text: String,
    pub title: Option<String>,
    pub created_at: Option<i64>,
    pub comments_count: u64,
    pub detail_url: Option<String>,
    /// 关联标的（`ST/US/NBIS` 这种 counter_id），官方在资讯卡片上展示
    pub counter_ids: Vec<String>,
    /// 话题标签，官方显示为分类徽标
    pub hashtags: Vec<TopicTag>,
    /// 正文长度，用来区分长文资讯与短帖
    pub body_len: usize,
}

#[derive(Debug, Clone)]
pub struct TopicTag {
    pub name: String,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Topics {
    pub items: Vec<Topic>,
    pub total: u64,
}

#[derive(Deserialize)]
struct Wire {
    #[serde(default)]
    topics: Vec<WireTopic>,
    #[serde(default, deserialize_with = "optional_integer")]
    total: Option<u64>,
}

#[derive(Deserialize)]
struct WireTopic {
    /// HTML 正文
    #[serde(default)]
    body: Option<String>,
    /// 纯文本摘要（比 body 短，优先用作标题）
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    cover: Option<String>,
    #[serde(default)]
    detail_url: Option<String>,
    #[serde(default, deserialize_with = "optional_integer")]
    created_at: Option<i64>,
    #[serde(default, deserialize_with = "optional_integer")]
    created_at_micro: Option<i64>,
    #[serde(default, deserialize_with = "optional_integer")]
    comments_count: Option<u64>,
    #[serde(default)]
    hashtags: Option<serde_json::Value>,
    #[serde(default)]
    counter_ids: Option<Vec<String>>,
}

fn optional_integer<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + std::str::FromStr,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Integer<T> {
        Number(T),
        Text(String),
    }
    Ok(match Option::<Integer<T>>::deserialize(deserializer)? {
        Some(Integer::Number(number)) => Some(number),
        Some(Integer::Text(text)) => text.trim().parse().ok(),
        None => None,
    })
}

/// 去掉 HTML 标签、解常见实体、压掉连续空白。
///
/// 只做纯文本化，不引入 HTML 解析依赖 —— 面板不做富文本渲染，
/// 留标签反而更糟。
fn strip_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                // 块级标签转成空格，避免两段文字粘在一起
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let unescaped = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    unescaped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 时间戳统一成秒（接口里秒/毫秒/微秒都出现过）。
fn normalize_timestamp(seconds: Option<i64>, micros: Option<i64>) -> Option<i64> {
    if let Some(micros) = micros
        && micros > 0
    {
        return Some(micros / 1_000_000);
    }
    let seconds = seconds.filter(|value| *value > 0)?;
    // 兼容毫秒写法
    Some(if seconds >= 100_000_000_000 {
        seconds / 1000
    } else {
        seconds
    })
}

/// 解析 `hashtags`。实测这个字段是个对象数组，
/// 每条带 `name` / `label_text` / `topics_count` 等，也会出现空数组。
fn parse_tags(raw: Option<&serde_json::Value>) -> Vec<TopicTag> {
    let Some(rows) = raw.and_then(|value| value.as_array()) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let name = row
                .get("name")
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())?
                .to_owned();
            let label = row
                .get("label_text")
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            Some(TopicTag { name, label })
        })
        .collect()
}

pub(super) async fn load(client: &LbClient, symbol: &str) -> Result<Topics, String> {
    let counter_id = desktop_counter_id(symbol);
    let response = client
        .social_topics(&[("counter_id", counter_id.as_str()), ("size", "50")])
        .await
        .map_err(|error| error.to_string())?;

    decode(&response.data)
        .map(|topics| topics.for_counter(&counter_id))
        .map_err(|error| format!("资讯响应无法解析：{error}"))
}

impl Topics {
    fn for_counter(mut self, counter_id: &str) -> Self {
        // The feed can return site-wide results even when counter_id is present.
        self.items.retain(|topic| topic.counter_ids.iter().any(|id| id == counter_id));
        self.items.truncate(20);
        self.total = self.items.len() as u64;
        self
    }
}

pub(super) fn decode(data: &serde_json::Value) -> Result<Topics, serde_json::Error> {
    let wire = Wire::deserialize(data)?;
    let items: Vec<Topic> = wire
        .topics
        .iter()
        .filter_map(|topic| {
            let body = topic.body.as_deref().unwrap_or_default();
            let text = strip_html(body);
            let title = topic
                .description
                .as_deref()
                .map(strip_html)
                .filter(|value| !value.is_empty())
                .or_else(|| {
                    // 没有 description 就截正文开头当标题
                    (!text.is_empty()).then(|| text.chars().take(48).collect())
                });
            if text.is_empty() && title.is_none() && topic.cover.is_none() {
                return None;
            }
            Some(Topic {
                body_len: text.chars().count(),
                counter_ids: topic
                    .counter_ids
                    .clone()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|id| !id.trim().is_empty())
                    .collect(),
                hashtags: parse_tags(topic.hashtags.as_ref()),
                text,
                title,
                created_at: normalize_timestamp(topic.created_at, topic.created_at_micro),
                comments_count: topic.comments_count.unwrap_or(0),
                detail_url: topic.detail_url.clone().filter(|url| !url.is_empty()),
            })
        })
        .collect();

    Ok(Topics {
        total: wire.total.unwrap_or(items.len() as u64),
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::{decode, normalize_timestamp, strip_html};

    #[test]
    fn strips_tags_and_collapses_whitespace() {
        let html = "<p>第一段</p><figure class=\"image\"><img src=\"x\"/></figure><p>第二段&nbsp;内容</p>";
        assert_eq!(strip_html(html), "第一段 第二段 内容");
    }

    /// 真实响应形状（IX/SH/000001 实测）。
    #[test]
    fn decodes_real_topic_payload() {
        let data = serde_json::json!({
            "total": 25698,
            "hots": [],
            "topics": [{
                "body": "<p>AI 基础设施的竞争，已经进入新的阶段。</p>",
                "description": "AI 云公司的资本市场考验提前到来",
                "cover": "https://example.com/cover.png",
                "detail_url": "https://longbridge.com/topics/1",
                "created_at": 1767225600,
                "created_at_micro": 1767225600123456_i64,
                "comments_count": 12
            }]
        });
        let parsed = decode(&data).expect("真实响应必须能解析");
        assert_eq!(parsed.total, 25698);
        assert_eq!(parsed.items.len(), 1);
        let topic = &parsed.items[0];
        assert_eq!(topic.title.as_deref(), Some("AI 云公司的资本市场考验提前到来"));
        assert_eq!(topic.text, "AI 基础设施的竞争，已经进入新的阶段。");
        assert_eq!(topic.comments_count, 12);
        // 微秒优先，折算回秒
        assert_eq!(topic.created_at, Some(1_767_225_600));
    }

    #[test]
    fn stock_news_excludes_unrelated_site_feed_entries() {
        let data = serde_json::json!({"total": 25_000, "topics": [
            {"description": "Google", "counter_ids": ["ST/US/GOOG"]},
            {"description": "Nvidia", "counter_ids": ["ST/US/NVDA"]},
            {"description": "Untagged"}
        ]});
        let parsed = decode(&data).unwrap().for_counter("ST/US/GOOG");
        assert_eq!(parsed.total, 1);
        assert_eq!(parsed.items[0].title.as_deref(), Some("Google"));
    }

    #[test]
    fn accepts_numeric_strings_in_stock_news() {
        let data = serde_json::json!({
            "total": "20", "topics": [{"description": "标题", "created_at": "1796212970",
                "created_at_micro": "1796212970123456", "comments_count": "4"}]
        });
        let parsed = decode(&data).unwrap();
        assert_eq!(parsed.total, 20);
        assert_eq!(parsed.items[0].created_at, Some(1_796_212_970));
        assert_eq!(parsed.items[0].comments_count, 4);
    }

    #[test]
    fn timestamp_normalisation_handles_all_units() {
        assert_eq!(normalize_timestamp(Some(1_767_225_600), None), Some(1_767_225_600));
        // 毫秒
        assert_eq!(
            normalize_timestamp(Some(1_767_225_600_000), None),
            Some(1_767_225_600)
        );
        // 微秒优先
        assert_eq!(
            normalize_timestamp(Some(1), Some(1_767_225_600_000_000)),
            Some(1_767_225_600)
        );
        assert_eq!(normalize_timestamp(None, None), None);
        assert_eq!(normalize_timestamp(Some(0), None), None);
    }

    /// 没有 description 时用正文开头当标题；完全空的行丢掉。
    #[test]
    fn falls_back_to_body_head_and_skips_empty_rows() {
        let data = serde_json::json!({
            "topics": [
                {"body": "<p>只有正文没有摘要</p>"},
                {},
                {"description": "只有摘要"}
            ]
        });
        let parsed = decode(&data).unwrap();
        assert_eq!(parsed.items.len(), 2);
        assert_eq!(parsed.items[0].title.as_deref(), Some("只有正文没有摘要"));
        assert_eq!(parsed.items[1].title.as_deref(), Some("只有摘要"));
    }

    /// 实测响应里 `counter_ids` 与 `hashtags` 是资讯卡片的关键信息
    /// （关联标的 + 话题分类），必须解出来供面板展示。
    #[test]
    fn decodes_related_symbols_and_hashtags() {
        let data = serde_json::json!({
            "total": 25698,
            "topics": [{
                "body": "<p>正文</p>",
                "description": "港股打新",
                "counter_ids": ["ST/HK/3364", "", "ST/HK/3707"],
                "hashtags": [
                    {"name": "今天你打新了吗", "label_text": "IPO", "topics_count": 132},
                    {"name": "", "label_text": "空名字要丢掉"}
                ]
            }]
        });
        let parsed = decode(&data).unwrap();
        let topic = &parsed.items[0];
        // 空字符串的 counter_id 要过滤掉
        assert_eq!(topic.counter_ids, ["ST/HK/3364", "ST/HK/3707"]);
        // 没有 name 的标签整条丢掉
        assert_eq!(topic.hashtags.len(), 1);
        assert_eq!(topic.hashtags[0].name, "今天你打新了吗");
        assert_eq!(topic.hashtags[0].label.as_deref(), Some("IPO"));
        assert_eq!(topic.body_len, 2);
    }

    /// `hashtags` 在真实响应里也可能是空数组或结构异常，不能因此丢掉整条资讯。
    #[test]
    fn tolerates_missing_or_malformed_tags() {
        let data = serde_json::json!({
            "topics": [
                {"body": "<p>甲</p>", "hashtags": []},
                {"body": "<p>乙</p>", "hashtags": null},
                {"body": "<p>丙</p>", "hashtags": {"weird": 1}},
                {"body": "<p>丁</p>"}
            ]
        });
        let parsed = decode(&data).unwrap();
        assert_eq!(parsed.items.len(), 4);
        assert!(parsed.items.iter().all(|topic| topic.hashtags.is_empty()));
        assert!(parsed.items.iter().all(|topic| topic.counter_ids.is_empty()));
    }
}
