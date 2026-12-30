use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};

use crate::{
    drives::format_bytes,
    model::{NodeId, ScanTree},
    theme,
};

const MAX_SIBLINGS_PER_LEVEL: usize = 60;
const MIN_TILE_AREA_PX2: f32 = 16.0;
const NEST_MIN_WIDTH: f32 = 140.0;
const NEST_MIN_HEIGHT: f32 = 100.0;
const NEST_HEADER_HEIGHT: f32 = 20.0;
const TILE_GAP: f32 = 2.0;
const TILE_RADIUS: u8 = 2;
const LABEL_MIN_WIDTH: f32 = 64.0;
const LABEL_MIN_HEIGHT: f32 = 28.0;
const SIZE_LABEL_MIN_HEIGHT: f32 = 46.0;
const SIZE_TOLERANCE_PX: f32 = 0.5;

const STROKE_SELECTED: Color32 = Color32::from_rgb(0x4A, 0x8F, 0xE7);
const STROKE_HOVERED: Color32 = Color32::from_rgb(0x8B, 0xB9, 0xF8);
const FILL_OTHER: Color32 = Color32::from_rgb(0x23, 0x2A, 0x34);

// Restrained 6-tone matte dark palette (slate-blues, steel-teals, cool graphites)
const PALETTE: [Color32; 6] = [
    Color32::from_rgb(0x2E, 0x4F, 0x77),
    Color32::from_rgb(0x35, 0x5B, 0x8A),
    Color32::from_rgb(0x2D, 0x5F, 0x6A),
    Color32::from_rgb(0x3A, 0x7C, 0x88),
    Color32::from_rgb(0x36, 0x41, 0x52),
    Color32::from_rgb(0x2B, 0x34, 0x42),
];

#[derive(Debug, Clone)]
pub struct TreemapTile {
    pub node_id: Option<NodeId>,
    pub label: String,
    pub size: u64,
    pub file_count: u64,
    pub is_dir: bool,
    pub is_other: bool,
    pub has_nested_children: bool,
    pub rect: Rect,
    pub fill: Color32,
}

#[derive(Debug, Clone, Copy)]
struct CacheKey {
    scan_generation: u64,
    dir_id: NodeId,
    origin_x: f32,
    origin_y: f32,
    width: f32,
    height: f32,
}

impl CacheKey {
    fn matches(self, other: Self) -> bool {
        self.scan_generation == other.scan_generation
            && self.dir_id == other.dir_id
            && (self.origin_x - other.origin_x).abs() <= SIZE_TOLERANCE_PX
            && (self.origin_y - other.origin_y).abs() <= SIZE_TOLERANCE_PX
            && (self.width - other.width).abs() <= SIZE_TOLERANCE_PX
            && (self.height - other.height).abs() <= SIZE_TOLERANCE_PX
    }
}

#[derive(Default)]
pub struct TreemapCache {
    key: Option<CacheKey>,
    tiles: Vec<TreemapTile>,
}

impl TreemapCache {
    pub fn ensure_layout(
        &mut self,
        tree: &ScanTree,
        scan_generation: u64,
        dir_id: NodeId,
        bounds: Rect,
    ) -> &[TreemapTile] {
        let next_key = CacheKey {
            scan_generation,
            dir_id,
            origin_x: bounds.left(),
            origin_y: bounds.top(),
            width: bounds.width(),
            height: bounds.height(),
        };

        if let Some(prev) = self.key {
            if prev.matches(next_key) {
                return &self.tiles;
            }
        }

        self.tiles = build_treemap(tree, dir_id, bounds);
        self.key = Some(next_key);
        &self.tiles
    }
}

#[derive(Debug, Clone)]
pub struct TreemapInteraction {
    pub hovered: Option<usize>,
    pub clicked: Option<usize>,
    pub double_clicked: Option<usize>,
    pub response: Response,
}

#[derive(Debug, Clone)]
struct LayoutItem {
    node_id: Option<NodeId>,
    label: String,
    size: u64,
    file_count: u64,
    is_dir: bool,
    is_other: bool,
}

/// Computes the 2-level nested squarified treemap layout for `dir_id` within `bounds`.
pub fn build_treemap(tree: &ScanTree, dir_id: NodeId, bounds: Rect) -> Vec<TreemapTile> {
    if !is_valid_rect(bounds) {
        return Vec::new();
    }

    let items = collect_grouped_children(tree, dir_id, bounds);
    if items.is_empty() {
        return Vec::new();
    }

    let weights: Vec<u64> = items.iter().map(|i| i.size).collect();
    let rects = squarify_rects(&weights, bounds);
    let mut tiles = Vec::with_capacity(rects.len());

    for (item, raw_rect) in items.into_iter().zip(rects) {
        let tile_rect = inset_rect(raw_rect, TILE_GAP * 0.5);
        if !is_valid_rect(tile_rect) {
            continue;
        }

        let base_fill = if item.is_other {
            FILL_OTHER
        } else {
            color_for_name(&item.label)
        };

        let mut nested_tiles = Vec::new();
        if let Some(child_dir_id) = item.node_id {
            if item.is_dir
                && tile_rect.width() >= NEST_MIN_WIDTH
                && tile_rect.height() >= NEST_MIN_HEIGHT
            {
                let inner_bounds = Rect::from_min_max(
                    Pos2::new(tile_rect.left() + 3.0, tile_rect.top() + NEST_HEADER_HEIGHT),
                    Pos2::new(tile_rect.right() - 3.0, tile_rect.bottom() - 3.0),
                );
                if is_valid_rect(inner_bounds) {
                    let sub_items = collect_grouped_children(tree, child_dir_id, inner_bounds);
                    if !sub_items.is_empty() {
                        let sub_weights: Vec<u64> = sub_items.iter().map(|s| s.size).collect();
                        let sub_rects = squarify_rects(&sub_weights, inner_bounds);
                        for (sub, sub_raw) in sub_items.into_iter().zip(sub_rects) {
                            let sub_rect = inset_rect(sub_raw, TILE_GAP * 0.4);
                            if !is_valid_rect(sub_rect) {
                                continue;
                            }
                            let sub_fill = if sub.is_other {
                                FILL_OTHER
                            } else {
                                darken_color(color_for_name(&sub.label), 0.86)
                            };
                            nested_tiles.push(TreemapTile {
                                node_id: sub.node_id,
                                label: sub.label,
                                size: sub.size,
                                file_count: sub.file_count,
                                is_dir: sub.is_dir,
                                is_other: sub.is_other,
                                has_nested_children: false,
                                rect: sub_rect,
                                fill: sub_fill,
                            });
                        }
                    }
                }
            }
        }

        let has_nested = !nested_tiles.is_empty();
        tiles.push(TreemapTile {
            node_id: item.node_id,
            label: item.label,
            size: item.size,
            file_count: item.file_count,
            is_dir: item.is_dir,
            is_other: item.is_other,
            has_nested_children: has_nested,
            rect: tile_rect,
            fill: base_fill,
        });
        tiles.extend(nested_tiles);
    }

    tiles
}

/// Renders cached `tiles` and returns hit-tested pointer interactions.
pub fn render_treemap(
    ui: &mut Ui,
    bounds: Rect,
    tiles: &[TreemapTile],
    selected_node: Option<NodeId>,
) -> TreemapInteraction {
    let response = ui.allocate_rect(bounds, Sense::click());
    let hover_pos = response.hover_pos();
    let hovered_idx = hover_pos.and_then(|pos| hit_test(tiles, pos));

    let painter = ui.painter_at(bounds);
    painter.rect_filled(
        bounds,
        CornerRadius::same(TILE_RADIUS),
        Color32::TRANSPARENT,
    );

    let radius = CornerRadius::same(TILE_RADIUS);

    for (idx, tile) in tiles.iter().enumerate() {
        let is_hovered = hovered_idx == Some(idx);
        let is_selected = tile.node_id.is_some() && tile.node_id == selected_node;

        let fill = if tile.has_nested_children {
            // Subtle darker frame behind nested children so the header strip reads clearly
            let frame_fill = darken_color(tile.fill, 0.62);
            if is_hovered {
                lighten_color(frame_fill, 12)
            } else {
                frame_fill
            }
        } else if is_hovered {
            lighten_color(tile.fill, 14)
        } else {
            tile.fill
        };

        painter.rect_filled(tile.rect, radius, fill);

        if tile.has_nested_children {
            draw_nested_header(&painter, tile);
        } else {
            draw_tile_labels(&painter, tile);
        }

        if is_selected {
            painter.rect_stroke(
                tile.rect,
                radius,
                Stroke::new(1.5, STROKE_SELECTED),
                StrokeKind::Inside,
            );
        } else if is_hovered {
            painter.rect_stroke(
                tile.rect,
                radius,
                Stroke::new(1.5, STROKE_HOVERED),
                StrokeKind::Inside,
            );
        }
    }

    let clicked = if response.clicked() {
        hovered_idx
    } else {
        None
    };
    let double_clicked = if response.double_clicked() {
        hovered_idx
    } else {
        None
    };

    TreemapInteraction {
        hovered: hovered_idx,
        clicked,
        double_clicked,
        response,
    }
}

/// Finds the deepest (topmost rendered) tile containing `pos`.
fn hit_test(tiles: &[TreemapTile], pos: Pos2) -> Option<usize> {
    tiles.iter().enumerate().rev().find_map(|(idx, tile)| {
        if tile.rect.contains(pos) {
            Some(idx)
        } else {
            None
        }
    })
}

fn draw_nested_header(painter: &Painter, tile: &TreemapTile) {
    let header_rect = Rect::from_min_max(
        Pos2::new(tile.rect.left() + 6.0, tile.rect.top()),
        Pos2::new(
            tile.rect.right() - 6.0,
            tile.rect.top() + NEST_HEADER_HEIGHT,
        ),
    );
    if header_rect.width() < 32.0 {
        return;
    }

    let clipped = painter.with_clip_rect(header_rect);
    let size_text = format_bytes(tile.size);
    let show_size = header_rect.width() >= 130.0;

    let name_max_px = if show_size {
        (header_rect.width() - 78.0).max(24.0)
    } else {
        header_rect.width()
    };
    let name_chars = (name_max_px / 6.8).max(4.0) as usize;

    clipped.text(
        Pos2::new(header_rect.left(), header_rect.center().y),
        Align2::LEFT_CENTER,
        truncate_end(&tile.label, name_chars),
        FontId::proportional(11.5),
        theme::TEXT_PRIMARY,
    );

    if show_size {
        clipped.text(
            Pos2::new(header_rect.right(), header_rect.center().y),
            Align2::RIGHT_CENTER,
            size_text,
            FontId::monospace(10.5),
            theme::TEXT_SECONDARY,
        );
    }
}

fn draw_tile_labels(painter: &Painter, tile: &TreemapTile) {
    let w = tile.rect.width();
    let h = tile.rect.height();
    if w < LABEL_MIN_WIDTH || h < LABEL_MIN_HEIGHT {
        return;
    }

    let inner = tile.rect.shrink2(Vec2::new(6.0, 4.0));
    if !is_valid_rect(inner) {
        return;
    }

    let clipped = painter.with_clip_rect(inner);
    let name_chars = (inner.width() / 6.8).max(3.0) as usize;
    let name_color = if tile.is_other {
        theme::TEXT_SECONDARY
    } else {
        theme::TEXT_PRIMARY
    };

    clipped.text(
        Pos2::new(inner.left(), inner.top() + 8.0),
        Align2::LEFT_CENTER,
        truncate_end(&tile.label, name_chars),
        FontId::proportional(11.5),
        name_color,
    );

    if h >= SIZE_LABEL_MIN_HEIGHT {
        let size_chars = (inner.width() / 6.6).max(3.0) as usize;
        clipped.text(
            Pos2::new(inner.left(), inner.top() + 24.0),
            Align2::LEFT_CENTER,
            truncate_end(&format_bytes(tile.size), size_chars),
            FontId::monospace(10.5),
            theme::TEXT_SECONDARY,
        );
    }
}

fn collect_grouped_children(tree: &ScanTree, dir_id: NodeId, bounds: Rect) -> Vec<LayoutItem> {
    let sorted = tree.children_sorted_by_size(dir_id);
    if sorted.is_empty() {
        return Vec::new();
    }

    let mut non_zero: Vec<LayoutItem> = Vec::new();
    let mut total_bytes: u64 = 0;

    for child_id in sorted {
        let Some(node) = tree.node(child_id) else {
            continue;
        };
        if node.total_size == 0 {
            continue;
        }
        total_bytes = total_bytes.saturating_add(node.total_size);
        non_zero.push(LayoutItem {
            node_id: Some(child_id),
            label: node.name.clone(),
            size: node.total_size,
            file_count: node.file_count,
            is_dir: node.is_dir,
            is_other: false,
        });
    }

    if total_bytes == 0 || non_zero.is_empty() {
        return Vec::new();
    }

    let container_area = (bounds.width() as f64) * (bounds.height() as f64);
    let mut kept: Vec<LayoutItem> = Vec::new();
    let mut other_bytes: u64 = 0;
    let mut other_count: u64 = 0;
    let mut other_files: u64 = 0;

    for item in non_zero {
        let projected_area = (item.size as f64 / total_bytes as f64) * container_area;
        if kept.len() < MAX_SIBLINGS_PER_LEVEL && projected_area >= MIN_TILE_AREA_PX2 as f64 {
            kept.push(item);
        } else {
            other_bytes = other_bytes.saturating_add(item.size);
            other_count += 1;
            other_files = other_files.saturating_add(if item.is_dir { item.file_count } else { 1 });
        }
    }

    if other_count > 0 && other_bytes > 0 {
        let noun = if other_count == 1 { "item" } else { "items" };
        kept.push(LayoutItem {
            node_id: None,
            label: format!("Other ({other_count} {noun})"),
            size: other_bytes,
            file_count: other_files,
            is_dir: false,
            is_other: true,
        });
    }

    kept.sort_by_key(|a| std::cmp::Reverse(a.size));
    kept
}

/// Pure Bruls-Huizing-van Wijk squarified treemap layout.
///
/// Expects `weights` in descending order for best aspect ratios; handles empty slices,
/// zero weights, and degenerate rectangles cleanly without panicking or producing NaNs.
pub fn squarify_rects(weights: &[u64], bounds: Rect) -> Vec<Rect> {
    if weights.is_empty() || !is_valid_rect(bounds) {
        return Vec::new();
    }

    let total_weight: f64 = weights.iter().map(|&w| w as f64).sum();
    if total_weight <= 0.0 || !total_weight.is_finite() {
        return Vec::new();
    }

    let total_area = (bounds.width() as f64) * (bounds.height() as f64);
    let scale = total_area / total_weight;
    let areas: Vec<f64> = weights.iter().map(|&w| (w as f64) * scale).collect();

    let mut out = Vec::with_capacity(areas.len());
    let mut x = bounds.left() as f64;
    let mut y = bounds.top() as f64;
    let mut w = bounds.width() as f64;
    let mut h = bounds.height() as f64;

    let mut row_start = 0usize;
    while row_start < areas.len() {
        if w <= 0.0 || h <= 0.0 {
            break;
        }
        let side = w.min(h);
        if side <= 0.0 {
            break;
        }

        let mut row_end = row_start + 1;
        let mut row_sum = areas[row_start];
        let mut row_min = areas[row_start];
        let mut row_max = areas[row_start];
        let mut current_worst = worst_aspect(row_sum, row_min, row_max, side);

        while row_end < areas.len() {
            let next = areas[row_end];
            if next <= 0.0 {
                row_end += 1;
                continue;
            }
            let next_sum = row_sum + next;
            let next_min = row_min.min(next);
            let next_max = row_max.max(next);
            let next_worst = worst_aspect(next_sum, next_min, next_max, side);

            if next_worst <= current_worst {
                row_sum = next_sum;
                row_min = next_min;
                row_max = next_max;
                current_worst = next_worst;
                row_end += 1;
            } else {
                break;
            }
        }

        if row_sum <= 0.0 {
            for _ in row_start..row_end {
                out.push(Rect::from_min_size(
                    Pos2::new(x as f32, y as f32),
                    Vec2::ZERO,
                ));
            }
            row_start = row_end;
            continue;
        }

        if w >= h {
            // Lay out a vertical strip along the left edge.
            let strip_w = (row_sum / h).min(w);
            let mut cursor_y = y;
            for &area in &areas[row_start..row_end] {
                let tile_h = if strip_w > 0.0 {
                    (area / strip_w).min((y + h) - cursor_y).max(0.0)
                } else {
                    0.0
                };
                out.push(Rect::from_min_max(
                    Pos2::new(x as f32, cursor_y as f32),
                    Pos2::new((x + strip_w) as f32, (cursor_y + tile_h) as f32),
                ));
                cursor_y += tile_h;
            }
            x += strip_w;
            w = (w - strip_w).max(0.0);
        } else {
            // Lay out a horizontal strip along the top edge.
            let strip_h = (row_sum / w).min(h);
            let mut cursor_x = x;
            for &area in &areas[row_start..row_end] {
                let tile_w = if strip_h > 0.0 {
                    (area / strip_h).min((x + w) - cursor_x).max(0.0)
                } else {
                    0.0
                };
                out.push(Rect::from_min_max(
                    Pos2::new(cursor_x as f32, y as f32),
                    Pos2::new((cursor_x + tile_w) as f32, (y + strip_h) as f32),
                ));
                cursor_x += tile_w;
            }
            y += strip_h;
            h = (h - strip_h).max(0.0);
        }

        row_start = row_end;
    }

    out
}

fn worst_aspect(sum: f64, min: f64, max: f64, side: f64) -> f64 {
    if sum <= 0.0 || min <= 0.0 || side <= 0.0 {
        return f64::INFINITY;
    }
    let s2 = side * side;
    let sum2 = sum * sum;
    ((s2 * max) / sum2).max(sum2 / (s2 * min))
}

fn is_valid_rect(rect: Rect) -> bool {
    rect.width().is_finite()
        && rect.height().is_finite()
        && rect.width() > 0.0
        && rect.height() > 0.0
}

fn inset_rect(rect: Rect, amount: f32) -> Rect {
    let inset_x = amount.min(rect.width() * 0.25);
    let inset_y = amount.min(rect.height() * 0.25);
    rect.shrink2(Vec2::new(inset_x, inset_y))
}

/// Deterministic FNV-1a hash mapped to the restrained 6-tone palette.
fn color_for_name(name: &str) -> Color32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in name.bytes() {
        hash ^= u32::from(byte.to_ascii_lowercase());
        hash = hash.wrapping_mul(16_777_619);
    }
    PALETTE[(hash as usize) % PALETTE.len()]
}

fn darken_color(color: Color32, factor: f32) -> Color32 {
    let f = factor.clamp(0.0, 1.0);
    Color32::from_rgb(
        (color.r() as f32 * f) as u8,
        (color.g() as f32 * f) as u8,
        (color.b() as f32 * f) as u8,
    )
}

fn lighten_color(color: Color32, lift: u8) -> Color32 {
    Color32::from_rgb(
        color.r().saturating_add(lift),
        color.g().saturating_add(lift),
        color.b().saturating_add(lift),
    )
}

fn truncate_end(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars <= 1 {
        return s.to_owned();
    }
    let head: String = s.chars().take(max_chars - 1).collect();
    format!("{head}…")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Node;
    use std::path::PathBuf;

    fn sample_bounds() -> Rect {
        Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(800.0, 500.0))
    }

    #[test]
    fn squarify_area_matches_container_within_epsilon() {
        let bounds = sample_bounds();
        let weights = vec![600, 300, 200, 100, 50, 25, 10];
        let rects = squarify_rects(&weights, bounds);

        assert_eq!(rects.len(), weights.len());
        let expected_area = (bounds.width() * bounds.height()) as f64;
        let actual_area: f64 = rects
            .iter()
            .map(|r| {
                assert!(r.width().is_finite() && r.height().is_finite());
                assert!(r.width() >= 0.0 && r.height() >= 0.0);
                (r.width() as f64) * (r.height() as f64)
            })
            .sum();

        assert!(
            (actual_area - expected_area).abs() < 1.0,
            "expected {expected_area}, got {actual_area}"
        );
    }

    #[test]
    fn squarify_handles_empty_single_zero_weights_and_zero_bounds() {
        let bounds = sample_bounds();
        assert!(squarify_rects(&[], bounds).is_empty());
        assert!(squarify_rects(&[0, 0, 0], bounds).is_empty());
        assert!(squarify_rects(&[100], Rect::ZERO).is_empty());

        let single = squarify_rects(&[42], bounds);
        assert_eq!(single.len(), 1);
        assert!((single[0].width() - bounds.width()).abs() < 0.01);
        assert!((single[0].height() - bounds.height()).abs() < 0.01);
    }

    #[test]
    fn build_treemap_is_deterministic_and_handles_empty_dir() {
        let empty = ScanTree::new(PathBuf::from(r"D:\Empty"));
        assert!(build_treemap(&empty, empty.root_id, sample_bounds()).is_empty());

        let mut tree = ScanTree::new(PathBuf::from(r"D:\Root"));
        tree.add_child(tree.root_id, Node::new_file("a.bin".into(), None, 700));
        tree.add_child(tree.root_id, Node::new_file("b.bin".into(), None, 300));
        tree.compute_totals();

        let first = build_treemap(&tree, tree.root_id, sample_bounds());
        let second = build_treemap(&tree, tree.root_id, sample_bounds());
        assert_eq!(first.len(), second.len());
        for (a, b) in first.iter().zip(second.iter()) {
            assert_eq!(a.label, b.label);
            assert_eq!(a.rect, b.rect);
            assert_eq!(a.fill, b.fill);
        }
    }

    #[test]
    fn build_treemap_groups_tail_items_into_other() {
        let mut tree = ScanTree::new(PathBuf::from(r"D:\Many"));
        for i in 0..80 {
            let size = (100 - i) as u64;
            tree.add_child(
                tree.root_id,
                Node::new_file(format!("f{i}.dat"), None, size),
            );
        }
        tree.compute_totals();

        let tiles = build_treemap(&tree, tree.root_id, sample_bounds());
        let other = tiles.iter().find(|t| t.is_other);
        assert!(other.is_some(), "tail items beyond cap should be grouped");
        assert!(tiles.len() <= MAX_SIBLINGS_PER_LEVEL + 1);
    }
}
