use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::prefs::MarketFilter;

use super::model::{CUSTOM, FILTER_FIELDS, FilterField, Strategy, Thresholds, presets};

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct SavedStrategy {
    pub(super) name: String,
    pub(super) market: MarketFilter,
    pub(super) deepseek_only: bool,
    #[serde(default)]
    pub(super) scope: [Option<crate::store::ScopeOption>; 2],
    #[serde(default)]
    pub(super) updated_at: u64,
    preset_id: String,
    filters: Vec<(FilterField, f64)>,
}

impl SavedStrategy {
    pub(super) fn new(
        name: String,
        market: MarketFilter,
        preset: Strategy,
        thresholds: Thresholds,
        deepseek_only: bool,
    ) -> Self {
        Self {
            name,
            market,
            deepseek_only,
            scope: [None, None],
            updated_at: now_unix_secs(),
            preset_id: preset.id.to_owned(),
            filters: FILTER_FIELDS
                .into_iter()
                .zip(thresholds)
                .filter_map(|(field, value)| Some((field, value?)))
                .collect(),
        }
    }

    pub(super) fn preset(&self) -> Strategy {
        presets(self.market)
            .find(|preset| preset.id == self.preset_id)
            .unwrap_or(CUSTOM)
    }

    pub(super) fn thresholds(&self) -> Thresholds {
        FILTER_FIELDS.map(|field| {
            self.filters
                .iter()
                .find_map(|&(saved, value)| (field == saved).then_some(value))
        })
    }
}

pub(super) fn strategy_path() -> Result<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .or_else(|| {
            std::env::home_dir().map(|home| {
                home.join(if cfg!(target_os = "macos") {
                    "Library/Application Support"
                } else {
                    ".config"
                })
            })
        })
        .context("找不到本机配置目录")?;
    Ok(config.join("lb-ui").join("screener-strategies.json"))
}

pub(super) fn load(path: &Path) -> Result<Vec<SavedStrategy>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).context("已保存策略的文件无法读取"),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error).context("无法打开已保存策略的文件"),
    }
}

fn write_atomic(path: &Path, strategies: &[SavedStrategy]) -> Result<()> {
    let temporary_path = path.with_extension("tmp");
    let mut temporary_file = File::create(&temporary_path).context("无法写入策略文件")?;
    serde_json::to_writer(&mut temporary_file, strategies).context("无法写入策略条件")?;
    temporary_file.flush().context("无法写入策略文件")?;
    temporary_file.sync_all().context("无法同步策略文件")?;
    drop(temporary_file);
    fs::rename(&temporary_path, path).context("无法保存策略文件")?;
    Ok(())
}

fn open_lock(path: &Path) -> Result<File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("无法创建策略目录")?;
    }
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))
        .context("无法打开策略锁")?;
    lock.lock().context("无法锁定策略文件")?;
    Ok(lock)
}

pub(super) fn save(
    path: &Path,
    strategy: SavedStrategy,
    overwrite: bool,
) -> Result<(Vec<SavedStrategy>, usize)> {
    let _lock = open_lock(path)?;
    let mut strategies = load(path)?;
    let existing = strategies
        .iter()
        .position(|item| item.market == strategy.market && item.name == strategy.name);
    let index = if overwrite {
        let index = existing.context("找不到要更新的策略")?;
        strategies[index] = strategy;
        index
    } else {
        ensure!(existing.is_none(), "这个市场已有同名策略");
        strategies.push(strategy);
        strategies.len() - 1
    };

    write_atomic(path, &strategies)?;
    Ok((strategies, index))
}

pub(super) fn rename(
    path: &Path,
    market: MarketFilter,
    old_name: &str,
    new_name: &str,
) -> Result<Vec<SavedStrategy>> {
    let new_name = new_name.trim();
    ensure!(!new_name.is_empty(), "请输入新的策略名称");
    let _lock = open_lock(path)?;
    let mut strategies = load(path)?;
    let index = strategies
        .iter()
        .position(|item| item.market == market && item.name == old_name)
        .context("找不到要重命名的策略")?;
    if old_name != new_name {
        ensure!(
            !strategies
                .iter()
                .any(|item| item.market == market && item.name == new_name),
            "这个市场已有同名策略"
        );
        strategies[index].name = new_name.to_owned();
        strategies[index].updated_at = now_unix_secs();
        write_atomic(path, &strategies)?;
    }
    Ok(strategies)
}

pub(super) fn delete(
    path: &Path,
    market: MarketFilter,
    name: &str,
) -> Result<Vec<SavedStrategy>> {
    let _lock = open_lock(path)?;
    let mut strategies = load(path)?;
    let before = strategies.len();
    strategies.retain(|item| !(item.market == market && item.name == name));
    ensure!(strategies.len() < before, "找不到要删除的策略");
    write_atomic(path, &strategies)?;
    Ok(strategies)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_strategy_round_trips_and_can_be_updated() {
        let directory =
            std::env::temp_dir().join(format!("lb-ui-strategy-test-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("strategies.json");
        let market = MarketFilter::Hk;
        let preset = presets(market)
            .find(|item| item.id == "scr-preset-value")
            .unwrap();
        let mut thresholds = preset.thresholds(market);
        let new = |market, thresholds| {
            SavedStrategy::new("自订低估值".into(), market, preset, thresholds, false)
        };

        assert!(load(&path).unwrap().is_empty());
        assert_eq!(save(&path, new(market, thresholds), false).unwrap().1, 0);
        assert!(save(&path, new(market, thresholds), false).is_err());
        save(&path, new(MarketFilter::Us, thresholds), false).unwrap();

        thresholds[0] = Some(12.0);
        let mut updated = new(market, thresholds);
        updated.scope[1] = Some(crate::store::ScopeOption { id: 71, name: "AI 数据中心".into() });
        save(&path, updated, true).unwrap();
        let reloaded = load(&path).unwrap();
        assert_eq!(reloaded.len(), 2);
        assert_eq!(reloaded[0].market, market);
        assert_eq!(reloaded[0].scope[1].as_ref().unwrap().id, 71);
        assert_eq!(reloaded[0].preset().id, preset.id);
        assert_eq!(reloaded[0].thresholds(), thresholds);
        assert_eq!(reloaded[1].thresholds(), preset.thresholds(market));

        let renamed = rename(&path, market, "自订低估值", "精选低估值").unwrap();
        assert_eq!(renamed[0].name, "精选低估值");
        let after_delete = delete(&path, market, "精选低估值").unwrap();
        assert_eq!(after_delete.len(), 1);
        assert_eq!(after_delete[0].market, MarketFilter::Us);

        fs::remove_dir_all(directory).unwrap();
    }
}
