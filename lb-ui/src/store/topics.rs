//! 个股、股票列表与选股器共用的股票资讯和缓存。

use std::time::{Duration, Instant};

use gpui_kit::Task;
use lb_client::{LbClient, desktop_counter_id};
use serde::Deserialize;

pub(crate) const STOCK_NEWS_REFRESH: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct StockNewsCache {
    pub data: super::RemoteData<Result<StockNews, String>>,
    pub request: Option<Task<()>>,
    pub next_auto_refresh: Option<Instant>,
    pub refresh_error: Option<String>,
}

impl StockNewsCache {
    pub fn due(&self, now: Instant) -> bool {
        self.request.is_none() && self.next_auto_refresh.is_none_or(|time| time <= now)
    }

    pub fn complete(&mut self, result: Result<StockNews, String>) {
        match result {
            Err(error) if matches!(self.data, super::RemoteData::Ready(Ok(_))) => {
                self.refresh_error = Some(error);
            }
            result => {
                self.data = super::RemoteData::Ready(result);
                self.refresh_error = None;
            }
        }
    }
}

#[derive(Deserialize)]
pub struct StockNews {
    articles: Vec<StockNewsArticle>,
}

#[derive(Deserialize)]
pub struct StockNewsArticle {
    pub(crate) title: String,
    detail_url: Option<String>,
    #[serde(default, deserialize_with = "optional_integer")]
    pub(crate) published_at: Option<i64>,
    post_source: Option<NewsSource>,
    counter_ids: Vec<String>,
}

#[derive(Deserialize)]
struct NewsSource {
    name: String,
}

impl StockNewsArticle {
    pub(crate) fn source(&self) -> Option<&str> {
        self.post_source.as_ref().map(|source| source.name.as_str()).filter(|name| !name.is_empty())
    }

    pub(crate) fn url(&self) -> Option<&str> {
        self.detail_url.as_deref().filter(|url| url.starts_with("https://"))
    }
}

impl StockNews {
    pub fn articles(&self) -> &[StockNewsArticle] {
        &self.articles
    }

    pub(super) async fn load(client: &LbClient, symbol: &str) -> Result<Self, String> {
        let counter_id = desktop_counter_id(symbol);
        let payload = client.stock_news_posts(&counter_id).await
            .map_err(|error| super::live::session_error_detail(&error))?;
        Self::decode(payload.data, &counter_id)
    }

    fn decode(data: serde_json::Value, counter_id: &str) -> Result<Self, String> {
        let mut news: Self = serde_json::from_value(data)
            .map_err(|_| "资讯响应格式无效".to_owned())?;
        news.articles.retain(|article| {
            !article.title.trim().is_empty() && article.counter_ids.iter().any(|id| id == counter_id)
        });
        news.articles.sort_by_key(|article| std::cmp::Reverse(article.published_at));
        Ok(news)
    }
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

#[cfg(test)]
mod tests {
    use super::StockNews;

    #[test]
    fn stock_news_matches_symbol_and_sorts_by_publication_time() {
        let news = StockNews::decode(serde_json::json!({
            "articles": [
                {"title": "旧报道", "published_at": "99", "counter_ids": ["ST/SH/600583"]},
                {"title": "其他公司", "published_at": 101, "counter_ids": ["ST/SH/600519"]},
                {"title": "新报道", "published_at": 100, "counter_ids": ["ST/SH/600583"],
                 "post_source": {"name": "观点网"}}
            ]
        }), "ST/SH/600583").unwrap();
        assert_eq!(news.articles().len(), 2);
        assert_eq!(news.articles()[0].title, "新报道");
        assert_eq!(news.articles()[0].source(), Some("观点网"));
        assert_eq!(news.articles()[1].published_at, Some(99));
    }
}
