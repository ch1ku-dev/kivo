use egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

const ICON_STROKE: f32 = 1.25;

/// Minimal 3-block geometric mark echoing a squarified treemap.
pub fn draw_kivo_mark(painter: &Painter, center: Pos2, size: f32, accent: Color32) {
    let half = size * 0.5;
    let gap = 1.4;
    let left_w = (size - gap) * 0.56;
    let rx = center.x - half + left_w + gap;
    let rw = size - left_w - gap;
    let top_h = (size - gap) * 0.56;
    let by = center.y - half + top_h + gap;
    let bh = size - top_h - gap;
    let r = CornerRadius::same(1);

    let main = Rect::from_min_size(pos2(center.x - half, center.y - half), vec2(left_w, size));
    let top_r = Rect::from_min_size(pos2(rx, center.y - half), vec2(rw, top_h));
    let bot_r = Rect::from_min_size(pos2(rx, by), vec2(rw, bh));

    painter.rect_filled(main, r, accent);
    painter.rect_filled(
        top_r,
        r,
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 150),
    );
    painter.rect_filled(
        bot_r,
        r,
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 80),
    );
}

/// Split-pane sidebar collapse/expand toggle icon.
pub fn draw_sidebar_toggle(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let rect = Rect::from_center_size(center, vec2(size, size * 0.80));
    let stroke = Stroke::new(ICON_STROKE, color);
    painter.rect_stroke(rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
    let split_x = rect.left() + rect.width() * 0.34;
    painter.line_segment(
        [
            pos2(split_x, rect.top() + 0.5),
            pos2(split_x, rect.bottom() - 0.5),
        ],
        stroke,
    );
}

/// Crisp vector drive / SSD enclosure icon.
pub fn draw_drive(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let w = size;
    let h = size * 0.66;
    let rect = Rect::from_center_size(center, vec2(w, h));
    let stroke = Stroke::new(ICON_STROKE, color);

    painter.rect_stroke(rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
    let tray_y = rect.top() + h * 0.52;
    painter.line_segment(
        [
            pos2(rect.left() + 1.5, tray_y),
            pos2(rect.right() - 1.5, tray_y),
        ],
        Stroke::new(1.0, color.gamma_multiply(0.5)),
    );
    painter.circle_filled(pos2(rect.right() - 3.0, rect.bottom() - 2.4), 0.95, color);
}

/// Crisp tabbed folder icon with subtle translucent fill.
pub fn draw_folder(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let w = size;
    let h = size * 0.78;
    let x0 = center.x - w * 0.5;
    let y0 = center.y - h * 0.5;
    let tab_w = w * 0.42;
    let tab_h = h * 0.22;

    let body = Rect::from_min_max(pos2(x0, y0 + tab_h), pos2(x0 + w, y0 + h));
    let tab = Rect::from_min_max(pos2(x0, y0), pos2(x0 + tab_w, y0 + tab_h + 1.4));
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 38);
    let stroke = Stroke::new(ICON_STROKE, color);

    painter.rect_filled(tab, CornerRadius::same(1), fill);
    painter.rect_filled(body, CornerRadius::same(2), fill);
    painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Inside);
    painter.line_segment([pos2(x0, y0 + tab_h), pos2(x0, y0 + 0.9)], stroke);
    painter.line_segment([pos2(x0 + 0.5, y0), pos2(x0 + tab_w - 0.5, y0)], stroke);
    painter.line_segment(
        [
            pos2(x0 + tab_w, y0 + 0.5),
            pos2(x0 + tab_w + 1.1, y0 + tab_h),
        ],
        stroke,
    );
}

/// Minimal document icon with folded corner.
pub fn draw_file(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let w = size * 0.76;
    let h = size * 0.92;
    let x0 = center.x - w * 0.5;
    let y0 = center.y - h * 0.5;
    let fold = w * 0.34;
    let stroke = Stroke::new(ICON_STROKE, color);

    let pts = vec![
        pos2(x0, y0),
        pos2(x0 + w - fold, y0),
        pos2(x0 + w, y0 + fold),
        pos2(x0 + w, y0 + h),
        pos2(x0, y0 + h),
    ];
    painter.add(Shape::closed_line(pts, stroke));
    painter.line_segment(
        [pos2(x0 + w - fold, y0), pos2(x0 + w - fold, y0 + fold)],
        Stroke::new(1.0, color.gamma_multiply(0.75)),
    );
    painter.line_segment(
        [pos2(x0 + w - fold, y0 + fold), pos2(x0 + w, y0 + fold)],
        Stroke::new(1.0, color.gamma_multiply(0.75)),
    );
}

/// Asymmetric squarified grid icon for Treemap view.
pub fn draw_treemap(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let half = size * 0.5;
    let gap = 1.6;
    let left_w = (size - gap) * 0.54;
    let rx = center.x - half + left_w + gap;
    let rw = size - left_w - gap;
    let top_h = (size - gap) * 0.52;
    let by = center.y - half + top_h + gap;
    let bh = size - top_h - gap;
    let stroke = Stroke::new(1.15, color);
    let r = CornerRadius::same(1);

    let left = Rect::from_min_size(pos2(center.x - half, center.y - half), vec2(left_w, size));
    let top_r = Rect::from_min_size(pos2(rx, center.y - half), vec2(rw, top_h));
    let bot_r = Rect::from_min_size(pos2(rx, by), vec2(rw, bh));

    painter.rect_stroke(left, r, stroke, StrokeKind::Inside);
    painter.rect_stroke(top_r, r, stroke, StrokeKind::Inside);
    painter.rect_stroke(bot_r, r, stroke, StrokeKind::Inside);
}

/// Minimal 3-row list icon for Explorer view.
pub fn draw_explorer(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let half = size * 0.5;
    let stroke = Stroke::new(ICON_STROKE, color);
    for row in [-0.34_f32, 0.0, 0.34] {
        let y = center.y + size * row;
        painter.circle_filled(pos2(center.x - half + 1.1, y), 0.95, color);
        painter.line_segment(
            [pos2(center.x - half + 4.0, y), pos2(center.x + half, y)],
            stroke,
        );
    }
}

/// Descending horizontal bars icon for Largest Files view.
pub fn draw_largest(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let half = size * 0.5;
    let stroke = Stroke::new(1.4, color);
    for (row, width_ratio) in [(-0.34_f32, 1.0_f32), (0.0, 0.68), (0.34, 0.40)] {
        let y = center.y + size * row;
        let x0 = center.x - half;
        painter.line_segment([pos2(x0, y), pos2(x0 + size * width_ratio, y)], stroke);
    }
}

/// Clean magnifier icon for Search.
pub fn draw_search(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let radius = size * 0.32;
    let ring_center = pos2(center.x - size * 0.1, center.y - size * 0.1);
    let stroke = Stroke::new(ICON_STROKE, color);
    painter.circle_stroke(ring_center, radius, stroke);
    let dir = vec2(0.707, 0.707);
    painter.line_segment(
        [
            ring_center + dir * radius,
            ring_center + dir * (radius + size * 0.28),
        ],
        stroke,
    );
}

/// Minimal upward arrow icon.
pub fn draw_up_arrow(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let half = size * 0.40;
    let stroke = Stroke::new(ICON_STROKE, color);
    painter.line_segment(
        [
            pos2(center.x, center.y + half),
            pos2(center.x, center.y - half),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x - half * 0.85, center.y - half * 0.1),
            pos2(center.x, center.y - half),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x + half * 0.85, center.y - half * 0.1),
            pos2(center.x, center.y - half),
        ],
        stroke,
    );
}

/// Minimal circular refresh arrow icon.
pub fn draw_refresh(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let radius = size * 0.40;
    let stroke = Stroke::new(ICON_STROKE, color);
    let segments = 16;
    let start_angle = -std::f32::consts::FRAC_PI_2 + 0.55;
    let sweep = std::f32::consts::TAU - 1.1;
    let mut pts = Vec::with_capacity(segments + 1);
    for i in 0..=segments {
        let t = i as f32 / segments as f32;
        let a = start_angle + sweep * t;
        pts.push(pos2(
            center.x + radius * a.cos(),
            center.y + radius * a.sin(),
        ));
    }
    if let Some(&tip) = pts.last() {
        painter.add(Shape::line(pts, stroke));
        painter.line_segment([tip, pos2(tip.x - 3.2, tip.y - 0.6)], stroke);
        painter.line_segment([tip, pos2(tip.x - 0.6, tip.y + 3.2)], stroke);
    }
}

/// Minimal play triangle icon for Scan action.
pub fn draw_scan_play(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let half = size * 0.36;
    let pts = vec![
        pos2(center.x - half * 0.72, center.y - half),
        pos2(center.x + half, center.y),
        pos2(center.x - half * 0.72, center.y + half),
    ];
    painter.add(Shape::closed_line(pts, Stroke::new(ICON_STROKE, color)));
}

/// Window caption minimize glyph (`—`).
pub fn draw_win_min(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.0, color);
    painter.line_segment(
        [
            pos2(center.x - 5.0, center.y + 0.5),
            pos2(center.x + 5.0, center.y + 0.5),
        ],
        stroke,
    );
}

/// Window caption maximize glyph (`□`).
pub fn draw_win_max(painter: &Painter, center: Pos2, color: Color32) {
    let rect = Rect::from_center_size(center, vec2(9.5, 9.5));
    painter.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, color),
        StrokeKind::Inside,
    );
}

/// Window caption restore glyph (two overlapping squares).
pub fn draw_win_restore(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.0, color);
    let front = Rect::from_center_size(pos2(center.x - 1.0, center.y + 1.0), vec2(8.0, 8.0));
    painter.rect_stroke(front, CornerRadius::ZERO, stroke, StrokeKind::Inside);
    painter.line_segment(
        [
            pos2(center.x - 2.5, center.y - 3.0),
            pos2(center.x - 2.5, center.y - 5.0),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x - 2.5, center.y - 5.0),
            pos2(center.x + 5.0, center.y - 5.0),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x + 5.0, center.y - 5.0),
            pos2(center.x + 5.0, center.y + 2.5),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x + 3.0, center.y + 2.5),
            pos2(center.x + 5.0, center.y + 2.5),
        ],
        stroke,
    );
}

/// Window caption close glyph (`×`).
pub fn draw_win_close(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.05, color);
    let d = 4.6;
    painter.line_segment(
        [
            pos2(center.x - d, center.y - d),
            pos2(center.x + d, center.y + d),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x + d, center.y - d),
            pos2(center.x - d, center.y + d),
        ],
        stroke,
    );
}

/// Minimal clipboard copy icon for context menu quick actions.
pub fn draw_copy(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new(ICON_STROKE, color);
    let front = Rect::from_center_size(
        pos2(center.x + size * 0.12, center.y + size * 0.12),
        vec2(size * 0.56, size * 0.66),
    );
    painter.rect_stroke(front, CornerRadius::same(1), stroke, StrokeKind::Inside);
    let bx0 = center.x - size * 0.36;
    let by0 = center.y - size * 0.38;
    painter.line_segment([pos2(bx0, by0 + size * 0.50), pos2(bx0, by0)], stroke);
    painter.line_segment([pos2(bx0, by0), pos2(bx0 + size * 0.44, by0)], stroke);
}

/// Minimal arrow-in-box icon for Reveal in Explorer / external open.
pub fn draw_reveal(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new(ICON_STROKE, color);
    let half = size * 0.38;
    let x0 = center.x - half;
    let y0 = center.y - half;
    let x1 = center.x + half;
    let y1 = center.y + half;
    painter.line_segment([pos2(x0, y0 + 2.0), pos2(x0, y1)], stroke);
    painter.line_segment([pos2(x0, y1), pos2(x1 - 2.0, y1)], stroke);
    painter.line_segment([pos2(x0, y0 + 2.0), pos2(center.x - 0.5, y0 + 2.0)], stroke);
    painter.line_segment([pos2(x1 - 2.0, y1), pos2(x1 - 2.0, center.y + 0.5)], stroke);
    // Diagonal arrow top-right
    painter.line_segment([pos2(center.x - 1.0, center.y + 1.0), pos2(x1, y0)], stroke);
    painter.line_segment([pos2(x1 - 3.6, y0), pos2(x1, y0)], stroke);
    painter.line_segment([pos2(x1, y0), pos2(x1, y0 + 3.6)], stroke);
}

/// Minimal right-pointing chevron / enter indicator for opening items.
pub fn draw_enter(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new(ICON_STROKE, color);
    let half = size * 0.36;
    painter.line_segment(
        [
            pos2(center.x + half, center.y - half),
            pos2(center.x + half, center.y + 1.5),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x + half, center.y + 1.5),
            pos2(center.x - half, center.y + 1.5),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x - half, center.y + 1.5),
            pos2(center.x - half + 3.0, center.y - 1.5),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x - half, center.y + 1.5),
            pos2(center.x - half + 3.0, center.y + 4.5),
        ],
        stroke,
    );
}
