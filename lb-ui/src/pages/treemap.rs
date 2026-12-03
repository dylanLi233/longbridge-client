//! Squarified treemap 布局（Bruls et al.）。
//!
//! 输入：带权重的条目 + 目标矩形 → 输出每个条目的矩形。
//! 保证越接近正方形的块越靠前放置，面积 ∝ 权重。

/// 输入条目（权重必须 ≥ 0）
pub struct TreemapItem<T> {
    pub payload: T,
    pub weight: f64,
}

/// 输出矩形（归一化坐标，origin 在左上）
#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 主入口：`items` 权重和为 0 时返回空。`width`/`height` 是画布像素。
///
/// 标准 Bruls et al. squarified treemap：
/// 每次沿剩余矩形的**短边**方向切一行，行内块数贪心到「最差长宽比」不再改善为止。
/// 之前的实现在「加进 row 后的长宽比」算错了（用剩余矩形而不是 row 的边长），
/// 导致每行只放 1 块、133 个行业全成横条。
#[cfg(test)]
fn squarify<T: Clone>(items: &[TreemapItem<T>], width: f64, height: f64) -> Vec<(T, Rect)> {
    squarify_with_min(items, width, height, 0.0)
}

/// 带「最小短边」阈值的变体：布局结果仍有短边低于 `min_side` 的块时，
/// 逐轮剔除最小权重条目并重排（面积守恒，无空洞）；画布实在放不下
/// 或剔无可剔时放弃阈值，返回最后一趟结果。对齐官方热力图：
/// 截图实测其最小可见格短边约 7–9px，尾部标的不再碎成 1–3px。
pub fn squarify_with_min<T: Clone>(
    items: &[TreemapItem<T>],
    width: f64,
    height: f64,
    min_side: f64,
) -> Vec<(T, Rect)> {
    layout_tiles(items, width, height, min_side, 1.0)
}

pub(super) fn squarify_groups<T: Clone>(
    items: &[TreemapItem<T>],
    width: f64,
    height: f64,
    min_side: f64,
) -> Vec<(T, Rect)> {
    // A slightly wider first strip keeps a dominant industry from occupying
    // the full height when the next industry fits underneath it.
    layout_tiles(items, width, height, min_side, 1.2)
}

fn layout_tiles<T: Clone>(
    items: &[TreemapItem<T>],
    width: f64,
    height: f64,
    min_side: f64,
    first_strip_tolerance: f64,
) -> Vec<(T, Rect)> {
    if width <= 0.0 || height <= 0.0 || items.is_empty() {
        return Vec::new();
    }
    let mut ordered: Vec<_> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.weight.is_finite() && item.weight > 0.0)
        .map(|(index, item)| (index, item.weight))
        .collect();
    if ordered.is_empty() {
        return Vec::new();
    }
    ordered.sort_by(|a, b| b.1.total_cmp(&a.1));
    let canvas_area = width * height;
    let layout = |count: usize| {
        let weights = &ordered[..count];
        let total: f64 = weights.iter().map(|(_, weight)| weight).sum();
        if !total.is_finite() {
            return Vec::new();
        }
        let areas: Vec<_> = weights
            .iter()
            .map(|&(index, weight)| (index, weight / total * canvas_area))
            .collect();
        squarify_pass(&areas, items, width, height, first_strip_tolerance)
    };
    let fits = |tiles: &[(T, Rect)]| {
        tiles
            .iter()
            .all(|(_, rect)| rect.w.min(rect.h) + 1e-6 >= min_side)
    };
    let full = layout(ordered.len());
    if fits(&full) {
        return full;
    }

    // 搜索可铺开的降序前缀，每次重排都铺满画布。即使窄窗放不下
    // 最小格，也保留一个可读标的，不留空白。
    let mut lower = 1;
    let mut upper = ordered.len();
    let mut best = layout(lower);
    while upper - lower > 1 {
        let middle = (lower + upper) / 2;
        let candidate = layout(middle);
        if fits(&candidate) {
            lower = middle;
            best = candidate;
        } else {
            upper = middle;
        }
    }
    best
}

/// 单趟 squarify：`ordered` 是 (原索引, 已归一化面积) 的降序序列。
fn squarify_pass<T: Clone>(
    ordered: &[(usize, f64)],
    items: &[TreemapItem<T>],
    width: f64,
    height: f64,
    first_strip_tolerance: f64,
) -> Vec<(T, Rect)> {
    let mut result: Vec<(T, Rect)> = Vec::with_capacity(ordered.len());

    let mut rect = Rect {
        x: 0.0,
        y: 0.0,
        w: width,
        h: height,
    };
    let mut row: Vec<(usize, f64)> = Vec::new();
    let mut row_area = 0.0f64;

    // 一行的最差长宽比：w = 行沿方向的边长（剩余矩形的短边）
    let worst = |row_area: f64, side: f64, areas: &[(usize, f64)]| -> f64 {
        if row_area <= 0.0 || side <= 0.0 || areas.is_empty() {
            return f64::INFINITY;
        }
        let s2 = row_area * row_area;
        let w2 = side * side;
        areas
            .iter()
            .map(|(_, a)| {
                let r = *a;
                (w2 * r / s2).max(s2 / (w2 * r))
            })
            .fold(0.0f64, f64::max)
    };

    // 把当前行铺进剩余矩形，沿短边方向切
    let place_row = |row: &mut Vec<(usize, f64)>,
                     row_area: &mut f64,
                     rect: &mut Rect,
                     result: &mut Vec<(T, Rect)>| {
        if row.is_empty() {
            return;
        }
        // 短边方向：w >= h 时沿 h 方向排（行是竖条，占一段 x）
        let along_h = rect.w >= rect.h;
        let thickness = *row_area / if along_h { rect.h } else { rect.w };
        let mut offset = if along_h { rect.y } else { rect.x };
        for (ix, area) in row.iter() {
            let len = area / thickness;
            let cell = if along_h {
                Rect {
                    x: rect.x,
                    y: offset,
                    w: thickness,
                    h: len,
                }
            } else {
                Rect {
                    x: offset,
                    y: rect.y,
                    w: len,
                    h: thickness,
                }
            };
            offset += len;
            result.push((items[*ix].payload.clone(), cell));
        }
        if along_h {
            rect.x += thickness;
            rect.w -= thickness;
        } else {
            rect.y += thickness;
            rect.h -= thickness;
        }
        *row_area = 0.0;
        row.clear();
    };

    for &(ix, area) in ordered {
        // 当前剩余矩形的短边 = 行的沿方向长度
        let side = rect.w.min(rect.h);
        let mut candidate = row.clone();
        candidate.push((ix, area));
        let with = worst(row_area + area, side, &candidate);
        let without = worst(row_area, side, &row);
        let tolerance = if result.is_empty() && row.len() == 1 {
            first_strip_tolerance
        } else {
            1.0
        };
        if row.is_empty() || with <= without * tolerance {
            row.push((ix, area));
            row_area += area;
        } else {
            place_row(&mut row, &mut row_area, &mut rect, &mut result);
            row.push((ix, area));
            row_area = area;
        }
        if rect.w <= 1e-9 || rect.h <= 1e-9 {
            break;
        }
    }
    place_row(&mut row, &mut row_area, &mut rect, &mut result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// squarify 的核心目标：块要接近正方形。真实权重（市值分布极不均）下，
    /// 前几块的长宽比不该超过 ~4；之前的实现每行 1 块，第一块就是 6.5。
    #[test]
    fn real_weights_produce_reasonable_aspect_ratios() {
        let weights: Vec<f64> = vec![
            16.46, 9.97, 5.05, 4.2, 3.8, 3.1, 2.9, 2.5, 2.2, 2.0, 1.8, 1.6, 1.5, 1.4, 1.3, 1.2,
            1.1, 1.0, 0.9, 0.8, 0.7, 0.6, 0.55, 0.5, 0.45, 0.4, 0.35, 0.3, 0.25, 0.2,
        ];
        let items: Vec<TreemapItem<&str>> = weights
            .iter()
            .map(|w| TreemapItem {
                payload: "",
                weight: *w,
            })
            .collect();
        let layout = squarify(&items, 1000.0, 600.0);
        assert_eq!(layout.len(), weights.len());
        // 前 10 块（占 80% 面积）长宽比都该合理
        for (i, (_, r)) in layout.iter().enumerate().take(10) {
            let ratio = (r.w / r.h).max(r.h / r.w);
            assert!(ratio < 4.0, "块 #{i} 长宽比 {ratio:.2} 过扁：{r:?}");
        }
        // 覆盖全画布且不重叠（面积和 = 画布）
        let total: f64 = layout.iter().map(|(_, r)| r.w * r.h).sum();
        assert!((total - 600_000.0).abs() < 1e-3, "total={total}");
        for (_, r) in &layout {
            assert!(r.x >= -1e-6 && r.y >= -1e-6);
            assert!(
                r.x + r.w <= 1000.0 + 1e-6 && r.y + r.h <= 600.0 + 1e-6,
                "越界 {r:?}"
            );
        }
    }

    #[test]
    fn covers_canvas_and_proportions() {
        let items = vec![
            TreemapItem {
                payload: "a",
                weight: 4.0,
            },
            TreemapItem {
                payload: "b",
                weight: 2.0,
            },
            TreemapItem {
                payload: "c",
                weight: 1.0,
            },
            TreemapItem {
                payload: "d",
                weight: 1.0,
            },
        ];
        let layout = squarify(&items, 100.0, 100.0);
        assert_eq!(layout.len(), 4);
        // 面积总和 = 画布
        let total: f64 = layout.iter().map(|(_, r)| r.w * r.h).sum();
        assert!((total - 10000.0).abs() < 1e-6, "total={total}");
        // 权重比 = 面积比
        let area = |name: &str| {
            layout
                .iter()
                .find(|(p, _)| *p == name)
                .map(|(_, r)| r.w * r.h)
                .unwrap()
        };
        assert!((area("a") / area("b") - 2.0).abs() < 1e-6);
        // 全部在画布内
        for (_, r) in &layout {
            assert!(r.x >= -1e-6 && r.y >= -1e-6);
            assert!(r.x + r.w <= 100.0 + 1e-6);
            assert!(r.y + r.h <= 100.0 + 1e-6);
        }
    }

    #[test]
    fn empty_and_degenerate_inputs() {
        assert!(squarify::<&str>(&[], 100.0, 100.0).is_empty());
        assert!(
            squarify(
                &[TreemapItem {
                    payload: "x",
                    weight: 0.0
                }],
                100.0,
                100.0
            )
            .is_empty()
        );
        assert!(
            squarify(
                &[TreemapItem {
                    payload: "x",
                    weight: 1.0
                }],
                0.0,
                100.0
            )
            .is_empty()
        );
    }

    /// 对齐官方截图（最小可见格短边 7–9px）：低于阈值的尾部标的整块剔除，
    /// 其余条目重新归一化铺满画布，短边全部达标且无空洞。
    #[test]
    fn min_side_drops_unrepresentable_tails_and_refills_canvas() {
        let items: Vec<_> = (0..40)
            .map(|ix| TreemapItem {
                payload: ix,
                weight: 100.0 / (ix as f64 + 1.).powf(1.35),
            })
            .collect();
        let min = 8.0;
        let layout = squarify_with_min(&items, 320.0, 200.0, min);
        assert!(!layout.is_empty(), "{}", layout.len());
        let mut total = 0.0;
        for (ix, rect) in &layout {
            assert!(rect.w.min(rect.h) >= min - 1e-6, "{ix} 太小 {rect:?}");
            assert!(rect.x >= -1e-6 && rect.y >= -1e-6);
            assert!(rect.x + rect.w <= 320.0 + 1e-6 && rect.y + rect.h <= 200.0 + 1e-6);
            total += rect.w * rect.h;
        }
        assert!((total - 320.0 * 200.0).abs() < 1e-3, "total={total}");
        let mut kept: Vec<_> = layout.iter().map(|(payload, _)| *payload).collect();
        kept.sort_unstable();
        kept.dedup();
        assert_eq!(kept.len(), layout.len());
        // 阈值放行所有条目时与普通 squarify 等价
        let all: Vec<_> = (0..12)
            .map(|ix| TreemapItem {
                payload: ix,
                weight: 12. - ix as f64,
            })
            .collect();
        let plain = squarify(&all, 300.0, 150.0);
        let with_min = squarify_with_min(&all, 300.0, 150.0, 1.0);
        assert_eq!(plain.len(), with_min.len());
        for ((_, a), (_, b)) in plain.iter().zip(with_min.iter()) {
            assert!((a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9);
        }
    }

    #[test]
    fn single_item_fills_canvas() {
        let layout = squarify(
            &[TreemapItem {
                payload: 1,
                weight: 5.0,
            }],
            200.0,
            100.0,
        );
        assert_eq!(layout.len(), 1);
        let (_, r) = &layout[0];
        assert!((r.w - 200.0).abs() < 1e-6 && (r.h - 100.0).abs() < 1e-6);
    }
}
