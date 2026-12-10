use std::{collections::HashMap, path::Path, sync::Arc, time::Duration};

use anyhow::{Context as _, Result, ensure};
use gpui_kit::component::dock::{
    BasePanelView, DockArea, DockAreaState, DockLayout, DockPlacement, DockState, PanelInfo, PanelState,
};
use gpui_kit::{App, Window, px};
use rusqlite::{Connection, OptionalExtension, params, types::ValueRef};
use serde::{Deserialize, Serialize};

use crate::{
    panels::{
        stock_account::{STOCK_POSITIONS, STOCK_TRADE},
        stock_orders::{GRID_ORDERS, HISTORY_ORDERS, TODAY_ORDERS},
        watchlist_research::{FINANCIAL_PANEL, PROFILE_PANEL},
    },
    prefs::AppPrefs,
};

const MAINSPACE_ID: &str = "main";
const MAINSPACE_VERSION: i32 = 2;
const STOCK_BOTTOM_TABS: &[&str] = &[STOCK_TRADE, TODAY_ORDERS, HISTORY_ORDERS, GRID_ORDERS, STOCK_POSITIONS];
const WATCHLIST_RIGHT_TABS: &[&str] = &["quotes", "news", FINANCIAL_PANEL, PROFILE_PANEL];

#[derive(Clone, Copy)]
pub(crate) enum LayoutPage {
    Stock,
    Watchlist,
    Screener,
    Tiles,
}

impl LayoutPage {
    fn id(self) -> &'static str {
        match self {
            Self::Stock => "stocks",
            Self::Watchlist => "watchlist/groups",
            Self::Screener => "screener",
            Self::Tiles => "custom",
        }
    }

    pub(crate) fn version(self) -> usize {
        match self {
            Self::Stock => 3,
            Self::Watchlist | Self::Screener | Self::Tiles => 1,
        }
    }

    fn metadata(self) -> (&'static str, &'static str) {
        match self {
            Self::Stock => ("个股", r#""ChartCandlestick""#),
            Self::Watchlist => ("自选", r#""Heart""#),
            Self::Screener => ("选股器", r#""Filter""#),
            Self::Tiles => ("自定义", r#""Layout""#),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct WorkspaceLayout {
    dock_area: DockAreaState,
}

pub(crate) struct LayoutStore(Connection);

impl LayoutStore {
    pub(crate) fn open_default() -> Result<Self> {
        let dir = AppPrefs::path()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .context("找不到 lb-ui 配置目录")?;
        std::fs::create_dir_all(&dir).with_context(|| format!("创建 {}", dir.display()))?;
        let path = dir.join("layouts.sqlite3");
        Self::open(&path).with_context(|| format!("打开 {}", path.display()))
    }

    fn open(path: &Path) -> Result<Self> {
        let connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_millis(100))?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS mainspace_tabs (
                id VARCHAR,
                version INT,
                mainspace_id VARCHAR,
                mainspace_version INT,
                value BLOB,
                name TEXT,
                icon TEXT,
                info TEXT,
                PRIMARY KEY (id, version, mainspace_id, mainspace_version)
            );",
        )?;
        Ok(Self(connection))
    }

    fn load(&self, page: LayoutPage) -> Result<Option<DockAreaState>> {
        let value: Option<Vec<u8>> = self
            .0
            .query_row(
                "SELECT value FROM mainspace_tabs WHERE id = ?1 AND version = ?2
             AND mainspace_id = ?3 AND mainspace_version = ?4",
                params![
                    page.id(),
                    page.version() as i64,
                    MAINSPACE_ID,
                    MAINSPACE_VERSION
                ],
                |row| match row.get_ref(0)? {
                    ValueRef::Text(value) | ValueRef::Blob(value) => Ok(value.to_vec()),
                    _ => Err(rusqlite::Error::InvalidQuery),
                },
            )
            .optional()?;
        value
            .map(|bytes| {
                let mut layout: WorkspaceLayout = serde_json::from_slice(&bytes)?;
                ensure!(
                    layout.dock_area.version == Some(page.version()),
                    "布局版本不一致"
                );
                match page {
                    LayoutPage::Stock => add_dock_tabs(
                        &mut layout.dock_area, DockPlacement::Bottom, TODAY_ORDERS,
                        STOCK_BOTTOM_TABS,
                    ),
                    LayoutPage::Watchlist => add_dock_tabs(
                        &mut layout.dock_area, DockPlacement::Right, "quotes",
                        &[FINANCIAL_PANEL, PROFILE_PANEL],
                    ),
                    _ => {}
                }
                Ok(layout.dock_area)
            })
            .transpose()
    }

    pub(crate) fn restore(&self, page: LayoutPage) -> Option<DockAreaState> {
        match self.load(page) {
            Ok(layout) => layout,
            Err(error) => {
                eprintln!(
                    "[layout] 读取 {} 失败，将使用默认布局: {error:#}",
                    page.id()
                );
                None
            }
        }
    }

    fn save(&self, page: LayoutPage, dock_area: DockAreaState) -> Result<()> {
        ensure!(dock_area.version == Some(page.version()), "布局版本不一致");
        let (name, icon) = page.metadata();
        let value = serde_json::to_string(&WorkspaceLayout { dock_area })?;
        let info = serde_json::json!({"main": {"id": page.id()}}).to_string();
        self.0.execute(
            "INSERT INTO mainspace_tabs (id, version, mainspace_id, mainspace_version, value, name, icon, info)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (id, version, mainspace_id, mainspace_version) DO UPDATE SET value = excluded.value
             WHERE mainspace_tabs.value IS NOT excluded.value",
            params![page.id(), page.version() as i64, MAINSPACE_ID, MAINSPACE_VERSION, value, name, icon, info],
        )?;
        Ok(())
    }

    pub(crate) fn persist(&self, page: LayoutPage, state: DockAreaState) {
        if let Err(error) = self.save(page, state) {
            eprintln!("[layout] 保存 {} 失败: {error:#}", page.id());
        }
    }
}

fn add_dock_tabs(
    layout: &mut DockAreaState,
    placement: DockPlacement,
    anchor: &str,
    names: &[&str],
) {
    fn contains(panel: &PanelState, name: &str) -> bool {
        panel.panel_name == name || panel.children.iter().any(|child| contains(child, name))
    }

    fn tab_group<'a>(panel: &'a mut PanelState, anchor: Option<&str>) -> Option<&'a mut PanelState> {
        if matches!(panel.info, PanelInfo::Tabs { .. })
            && anchor.is_none_or(|name| panel.children.iter().any(|child| child.panel_name == name))
        {
            return Some(panel);
        }
        panel.children.iter_mut().find_map(|child| tab_group(child, anchor))
    }

    let absent = |name| {
        std::iter::once(&layout.center)
            .chain([&layout.left_dock, &layout.right_dock, &layout.bottom_dock]
                .into_iter().filter_map(|dock| dock.as_ref().map(DockState::panel)))
            .all(|panel| !contains(panel, name))
    };
    let tabs: Vec<_> = names.iter().copied().filter(|name| absent(name)).map(PanelState::new).collect();
    if tabs.is_empty() {
        return;
    }
    let region = match placement {
        DockPlacement::Bottom => &mut layout.bottom_dock,
        DockPlacement::Right => &mut layout.right_dock,
        _ => return,
    };
    if let Some(dock) = region {
        let mut panel = dock.panel().clone();
        let anchor = contains(&panel, anchor).then_some(anchor);
        if (anchor.is_some() || placement == DockPlacement::Bottom)
            && let Some(group) = tab_group(&mut panel, anchor)
        {
            group.children.extend(tabs);
            *dock = DockState::new(panel, placement, dock.size(), dock.open());
        }
    } else if placement == DockPlacement::Bottom {
        let panel = PanelState {
            panel_name: "TabPanel".to_owned(),
            children: tabs,
            info: PanelInfo::tabs(0),
        };
        *region = Some(DockState::new(panel, placement, px(240.), true));
    }
}

const DOCK_PLACEMENTS: [DockPlacement; 3] = [
    DockPlacement::Left,
    DockPlacement::Right,
    DockPlacement::Bottom,
];
const MIN_CENTER_WIDTH: f64 = 240.;
const MIN_CENTER_HEIGHT: f32 = 220.;

/// Reuse this workspace's panel entities, which are also used by navigation and actions.
pub(crate) fn restore_dock(
    page: LayoutPage,
    dock: &gpui_kit::Entity<DockArea>,
    state: DockAreaState,
    window: &mut Window,
    cx: &mut App,
) -> Result<()> {
    let area = dock.read(cx);
    let mut panels: HashMap<_, _> = std::iter::once(DockPlacement::Center)
        .chain(DOCK_PLACEMENTS)
        .filter_map(|placement| area.layout(placement))
        .flat_map(|tree| tree.panels())
        .filter_map(|id| area.panel(id))
        .map(|panel| (panel.panel_name(cx), panel.clone()))
        .collect();
    let panel_count = panels.len();
    let center = build_layout(page, &state.center, &mut panels, cx)?.context("布局缺少中心面板")?;
    let mut docks = Vec::new();
    for (placement, region) in
        DOCK_PLACEMENTS
            .into_iter()
            .zip([state.left_dock, state.right_dock, state.bottom_dock])
    {
        if let Some(region) = region {
            ensure!(
                region.placement() == placement
                    && region.size().as_f32().is_finite()
                    && region.size() > px(0.),
                "无效的停靠区 {placement:?}"
            );
            if let Some(layout) = build_layout(page, region.panel(), &mut panels, cx)? {
                docks.push((placement, region, layout));
            }
        }
    }
    ensure!(panels.len() < panel_count, "布局没有可用面板");

    let viewport = window.viewport_size();
    let side_width: f64 = docks
        .iter()
        .filter(|(placement, _, _)| *placement != DockPlacement::Bottom)
        .map(|(_, region, _)| f64::from(region.size().as_f32()))
        .sum();
    // Leave room for the center when restoring a layout on a smaller display.
    let side_budget = (f64::from(viewport.width.as_f32()) - MIN_CENTER_WIDTH).max(0.);
    let scale = if side_width > side_budget {
        side_budget / side_width
    } else {
        1.
    } as f32;
    dock.update(cx, |area, cx| {
        area.set_center(center, window, cx);
        for placement in DOCK_PLACEMENTS {
            area.remove_dock(placement, window, cx);
        }
        for (placement, region, layout) in docks {
            let size = if placement == DockPlacement::Bottom {
                region
                    .size()
                    .min((viewport.height - px(MIN_CENTER_HEIGHT)).max(px(0.)))
            } else {
                region.size() * scale
            };
            area.set_dock(placement, layout, window, cx);
            area.set_dock_size(placement, size, window, cx);
            if area.is_dock_open(placement) != region.open() {
                area.toggle_dock(placement, window, cx);
            }
        }
    });
    Ok(())
}

fn build_layout(
    page: LayoutPage,
    state: &PanelState,
    panels: &mut HashMap<&'static str, Arc<dyn BasePanelView>>,
    cx: &App,
) -> Result<Option<DockLayout>> {
    match &state.info {
        PanelInfo::Stack { sizes, axis } => {
            ensure!(
                state.panel_name == "StackPanel"
                    && *axis <= 1
                    && sizes.len() == state.children.len(),
                "无效的拆分节点"
            );
            let mut layout = if *axis == 0 {
                DockLayout::h_split()
            } else {
                DockLayout::v_split()
            };
            let mut removed_all = !state.children.is_empty();
            for (child, size) in state.children.iter().zip(sizes) {
                ensure!(
                    size.as_f32().is_finite() && *size >= px(0.),
                    "无效的拆分尺寸"
                );
                if let Some(child) = build_layout(page, child, panels, cx)? {
                    removed_all = false;
                    layout = layout.child(child, (*size > px(0.)).then_some(*size));
                }
            }
            Ok((!removed_all).then_some(layout))
        }
        PanelInfo::Tabs { active_index } => {
            ensure!(
                state.panel_name == "TabPanel" && *active_index < state.children.len().max(1),
                "无效的面板标签组"
            );
            let mut layout = DockLayout::tabs();
            let mut active = 0;
            let mut remaining = 0;
            let mut children: Vec<_> = state.children.iter().enumerate().collect();
            let order = match page {
                LayoutPage::Stock => Some(STOCK_BOTTOM_TABS),
                LayoutPage::Watchlist => Some(WATCHLIST_RIGHT_TABS),
                _ => None,
            };
            if let Some(order) = order {
                let slots: Vec<_> = children.iter().enumerate().filter_map(|(slot, (_, panel))| {
                    order.contains(&panel.panel_name.as_str()).then_some(slot)
                }).collect();
                if slots.len() == order.len() {
                    let mut ordered: Vec<_> = slots.iter().map(|&slot| children[slot]).collect();
                    ordered.sort_by_key(|(_, panel)| order.iter().position(|name| *name == panel.panel_name));
                    for (slot, panel) in slots.into_iter().zip(ordered) {
                        children[slot] = panel;
                    }
                }
            }
            for (index, child) in children {
                ensure!(
                    matches!(child.info, PanelInfo::Panel(_)) && child.children.is_empty(),
                    "无效的面板节点"
                );
                // Older stock and watchlist layouts can still contain these panels.
                if matches!(child.panel_name.as_str(), "financial-hub" | "wiki")
                    || (matches!(page, LayoutPage::Watchlist) && child.panel_name == "discussion")
                    || (matches!(page, LayoutPage::Stock) && matches!(child.panel_name.as_str(), "FlowPanel" | "AlertsPanel"))
                {
                    continue;
                }
                let panel = panels
                    .remove(child.panel_name.as_str())
                    .with_context(|| format!("不支持或重复的面板 {}", child.panel_name))?;
                if index == *active_index {
                    active = remaining;
                }
                remaining += 1;
                layout = layout.panel_view(panel, cx);
            }
            Ok((remaining > 0 || state.children.is_empty()).then(|| layout.active_index(active)))
        }
        PanelInfo::Panel(_) => anyhow::bail!("布局节点缺少容器: {}", state.panel_name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_blob_layout_and_ignores_previous_versions() {
        let dir = tempfile::tempdir().unwrap();
        let store = LayoutStore::open(&dir.path().join("layouts.sqlite3")).unwrap();
        let page = LayoutPage::Stock;
        let previous = br#"{"dock_area":{"version":2,"center":{"panel_name":"StackPanel","children":[{"panel_name":"TabPanel","children":[{"panel_name":"chart-hub","children":[],"info":{"panel":null}}],"info":{"tabs":{"active_index":0}}}],"info":{"stack":{"sizes":[800.0],"axis":0}}}}}"#;
        let mut current: serde_json::Value = serde_json::from_slice(previous).unwrap();
        current["dock_area"]["version"] = serde_json::json!(page.version());
        let current = serde_json::to_vec(&current).unwrap();
        let insert = "INSERT INTO mainspace_tabs (id, version, mainspace_id, mainspace_version, value) VALUES ('stocks', ?1, 'main', 2, ?2)";
        store
            .0
            .execute(insert, params![2, previous.as_slice()])
            .unwrap();
        assert!(store.load(page).unwrap().is_none());
        store
            .0
            .execute(insert, params![page.version() as i64, current])
            .unwrap();
        let loaded = store.load(page).unwrap().unwrap();
        assert_eq!(
            loaded.center.children[0].children[0].panel_name,
            "chart-hub"
        );
        assert!(store.load(LayoutPage::Watchlist).unwrap().is_none());
    }
}
