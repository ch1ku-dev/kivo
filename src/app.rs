use eframe::CreationContext;
use egui::{
    Align, Align2, CentralPanel, Color32, FontId, Frame, Layout, Margin, Panel, RichText,
    ScrollArea, Sense, Stroke, Ui, Vec2,
};

use crate::{
    drives::{self, format_bytes, DriveInfo},
    theme,
};

pub struct KivoApp {
    drives: Vec<DriveInfo>,
    selected_drive: Option<String>,
}

impl KivoApp {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        theme::apply_theme(&cc.egui_ctx);

        let mut app = Self {
            drives: Vec::new(),
            selected_drive: None,
        };
        app.refresh_drives();
        app
    }

    pub fn refresh_drives(&mut self) {
        let previous = self.selected_drive.clone();
        self.drives = drives::list_drives();

        // Keep previously selected drive if it is still available; otherwise pick the first.
        self.selected_drive = match previous {
            Some(ref root) if self.drives.iter().any(|d| &d.root == root) => Some(root.clone()),
            _ => self.drives.first().map(|d| d.root.clone()),
        };
    }

    fn selected_drive_info(&self) -> Option<&DriveInfo> {
        let root = self.selected_drive.as_deref()?;
        self.drives.iter().find(|d| d.root == root)
    }

    fn render_top_bar(&mut self, ui: &mut Ui) {
        let resp = Panel::top("top_bar")
            .exact_size(46.0)
            .frame(
                Frame::new()
                    .fill(theme::BG_SURFACE)
                    .inner_margin(Margin::symmetric(16, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    // Subtle accent indicator dot
                    let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter()
                        .circle_filled(dot_rect.center(), 3.5, theme::ACCENT);

                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("KIVO")
                            .strong()
                            .size(15.0)
                            .color(theme::TEXT_PRIMARY),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let refresh_btn = egui::Button::new(
                            RichText::new("Refresh Drives").color(theme::TEXT_PRIMARY),
                        )
                        .fill(theme::BG_ELEVATED)
                        .stroke(theme::hairline_stroke())
                        .corner_radius(theme::CONTROL_CORNER_RADIUS)
                        .min_size(Vec2::new(108.0, 28.0));

                        if ui.add(refresh_btn).clicked() {
                            self.refresh_drives();
                        }

                        let scan_btn =
                            egui::Button::new(RichText::new("Scan").color(theme::TEXT_DISABLED))
                                .fill(theme::BG_SURFACE)
                                .stroke(theme::hairline_stroke())
                                .corner_radius(theme::CONTROL_CORNER_RADIUS)
                                .min_size(Vec2::new(64.0, 28.0));

                        ui.add_enabled(false, scan_btn);

                        // Disabled search hint (Ctrl+P)
                        let search_size = Vec2::new(220.0, 28.0);
                        let (search_rect, _) = ui.allocate_exact_size(search_size, Sense::hover());
                        let painter = ui.painter();
                        painter.rect(
                            search_rect,
                            theme::CONTROL_CORNER_RADIUS,
                            theme::BG_CANVAS,
                            theme::hairline_stroke(),
                            egui::StrokeKind::Inside,
                        );
                        painter.text(
                            search_rect.left_center() + Vec2::new(10.0, 0.0),
                            Align2::LEFT_CENTER,
                            "Search files & folders...",
                            FontId::proportional(12.5),
                            theme::TEXT_DISABLED,
                        );
                        painter.text(
                            search_rect.right_center() + Vec2::new(-10.0, 0.0),
                            Align2::RIGHT_CENTER,
                            "Ctrl+P",
                            FontId::monospace(11.0),
                            theme::TEXT_DISABLED,
                        );
                    });
                });
            });

        let rect = resp.response.rect;
        ui.painter().line_segment(
            [
                egui::pos2(rect.left(), rect.bottom() - 0.5),
                egui::pos2(rect.right(), rect.bottom() - 0.5),
            ],
            theme::hairline_stroke(),
        );
    }

    fn render_status_bar(&self, ui: &mut Ui) {
        let resp = Panel::bottom("status_bar")
            .exact_size(28.0)
            .frame(
                Frame::new()
                    .fill(theme::BG_SURFACE)
                    .inner_margin(Margin::symmetric(16, 0)),
            )
            .show(ui, |ui| {
                let count = self.drives.len();
                let noun = if count == 1 { "drive" } else { "drives" };
                let status_text = format!("{count} {noun} detected · Read-only mode");

                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new(status_text)
                            .size(11.5)
                            .color(theme::TEXT_SECONDARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("Phase 1 · Shell")
                                .size(11.5)
                                .color(theme::TEXT_DISABLED),
                        );
                    });
                });
            });

        let rect = resp.response.rect;
        ui.painter().line_segment(
            [
                egui::pos2(rect.left(), rect.top() + 0.5),
                egui::pos2(rect.right(), rect.top() + 0.5),
            ],
            theme::hairline_stroke(),
        );
    }

    fn render_sidebar(&mut self, ui: &mut Ui) {
        let resp = Panel::left("sidebar")
            .exact_size(theme::SIDEBAR_WIDTH)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(theme::BG_SURFACE)
                    .inner_margin(Margin::symmetric(12, 16)),
            )
            .show(ui, |ui| {
                let rect = ui.max_rect();

                ui.label(
                    RichText::new("DRIVES")
                        .size(11.0)
                        .strong()
                        .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(8.0);

                let mut newly_selected: Option<String> = None;

                ScrollArea::vertical()
                    .id_salt("drives_scroll")
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if self.drives.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("No accessible drives found.")
                                    .size(12.5)
                                    .color(theme::TEXT_DISABLED),
                            );
                        } else {
                            for drive in &self.drives {
                                let is_selected =
                                    self.selected_drive.as_deref() == Some(drive.root.as_str());
                                if render_drive_row(ui, drive, is_selected) {
                                    newly_selected = Some(drive.root.clone());
                                }
                                ui.add_space(6.0);
                            }
                        }
                    });

                if let Some(root) = newly_selected {
                    self.selected_drive = Some(root);
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.label(
                        RichText::new("Treemap, list view, and snapshots arrive in later phases.")
                            .size(11.5)
                            .color(theme::TEXT_DISABLED),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("VIEWS")
                            .size(11.0)
                            .strong()
                            .color(theme::TEXT_SECONDARY),
                    );
                    ui.add_space(8.0);
                    let line_y = ui.cursor().top();
                    ui.painter().line_segment(
                        [
                            egui::pos2(rect.left(), line_y),
                            egui::pos2(rect.right(), line_y),
                        ],
                        theme::hairline_stroke(),
                    );
                    ui.add_space(12.0);
                });
            });

        let rect = resp.response.rect;
        ui.painter().line_segment(
            [
                egui::pos2(rect.right() - 0.5, rect.top()),
                egui::pos2(rect.right() - 0.5, rect.bottom()),
            ],
            theme::hairline_stroke(),
        );
    }

    fn render_main_canvas(&self, ui: &mut Ui) {
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::BG_CANVAS)
                    .inner_margin(Margin::same(32)),
            )
            .show(ui, |ui| {
                let avail = ui.available_size();
                ui.vertical_centered(|ui| {
                    let top_pad = (avail.y * 0.24).max(16.0);
                    ui.add_space(top_pad);

                    let card_width = 460.0_f32.min(avail.x);
                    ui.allocate_ui_with_layout(
                        Vec2::new(card_width, 0.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            Frame::new()
                                .fill(theme::BG_SURFACE)
                                .stroke(theme::hairline_stroke())
                                .corner_radius(theme::CONTROL_CORNER_RADIUS)
                                .inner_margin(Margin::same(24))
                                .show(ui, |ui| {
                                    ui.set_width(card_width - 48.0);

                                    if let Some(drive) = self.selected_drive_info() {
                                        render_selected_drive_summary(ui, drive);
                                    } else {
                                        ui.label(
                                            RichText::new("No Drive Selected")
                                                .heading()
                                                .color(theme::TEXT_PRIMARY),
                                        );
                                        ui.add_space(8.0);
                                        ui.label(
                                            RichText::new(
                                                "Select a drive to inspect storage. Scanning lands in Phase 2.",
                                            )
                                            .size(13.5)
                                            .color(theme::TEXT_SECONDARY),
                                        );
                                    }
                                });
                        },
                    );
                });
            });
    }
}

impl eframe::App for KivoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // NOTE: No continuous repaint requests — keeps idle CPU usage near zero.
        self.render_top_bar(ui);
        self.render_status_bar(ui);
        self.render_sidebar(ui);
        self.render_main_canvas(ui);
    }
}

fn render_drive_row(ui: &mut Ui, drive: &DriveInfo, selected: bool) -> bool {
    let row_size = Vec2::new(ui.available_width(), 58.0);
    let (rect, response) = ui.allocate_exact_size(row_size, Sense::click());

    let fill = if selected || response.hovered() {
        theme::BG_ELEVATED
    } else {
        Color32::TRANSPARENT
    };
    let border = if selected {
        Stroke::new(1.0, theme::BORDER_HAIRLINE)
    } else {
        Stroke::NONE
    };

    let painter = ui.painter();
    painter.rect(
        rect,
        theme::CONTROL_CORNER_RADIUS,
        fill,
        border,
        egui::StrokeKind::Inside,
    );

    if selected {
        let indicator = egui::Rect::from_min_max(
            rect.left_top() + Vec2::new(0.0, 10.0),
            egui::pos2(rect.left() + 2.5, rect.bottom() - 10.0),
        );
        painter.rect_filled(indicator, theme::BAR_CORNER_RADIUS, theme::ACCENT);
    }

    let pad_x = 12.0;
    let pct = (drive.usage_ratio * 100.0).round() as u32;

    // Top row: root letter + percentage
    painter.text(
        egui::pos2(rect.left() + pad_x, rect.top() + 14.0),
        Align2::LEFT_CENTER,
        &drive.root,
        FontId::monospace(13.0),
        theme::TEXT_PRIMARY,
    );
    painter.text(
        egui::pos2(rect.right() - pad_x, rect.top() + 14.0),
        Align2::RIGHT_CENTER,
        format!("{pct}%"),
        FontId::monospace(11.5),
        theme::TEXT_SECONDARY,
    );

    // Minimal horizontal capacity bar (3px tall, 2px radius)
    let bar_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + pad_x, rect.top() + 28.0),
        egui::pos2(rect.right() - pad_x, rect.top() + 31.0),
    );
    draw_capacity_bar(painter, bar_rect, drive.usage_ratio);

    // Bottom row: used / total
    let capacity_label = format!(
        "{} / {}",
        format_bytes(drive.used_bytes),
        format_bytes(drive.total_bytes)
    );
    painter.text(
        egui::pos2(rect.left() + pad_x, rect.top() + 45.0),
        Align2::LEFT_CENTER,
        capacity_label,
        FontId::proportional(11.5),
        theme::TEXT_SECONDARY,
    );

    response.clicked()
}

fn render_selected_drive_summary(ui: &mut Ui, drive: &DriveInfo) {
    let pct = drive.usage_ratio * 100.0;

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&drive.root)
                .font(FontId::monospace(24.0))
                .strong()
                .color(theme::TEXT_PRIMARY),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{pct:.1}% used"))
                    .font(FontId::monospace(12.5))
                    .color(theme::ACCENT),
            );
        });
    });

    ui.add_space(12.0);

    let (bar_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
    draw_capacity_bar(ui.painter(), bar_rect, drive.usage_ratio);

    ui.add_space(16.0);

    ui.columns(3, |cols| {
        render_metric(&mut cols[0], "TOTAL", &format_bytes(drive.total_bytes));
        render_metric(&mut cols[1], "USED", &format_bytes(drive.used_bytes));
        render_metric(&mut cols[2], "FREE", &format_bytes(drive.free_bytes));
    });

    ui.add_space(18.0);
    let divider_y = ui.cursor().top();
    let x_range = ui.available_rect_before_wrap();
    ui.painter().line_segment(
        [
            egui::pos2(x_range.left(), divider_y),
            egui::pos2(x_range.right(), divider_y),
        ],
        theme::hairline_stroke(),
    );
    ui.add_space(16.0);

    ui.label(
        RichText::new("Select a drive to inspect storage. Scanning lands in Phase 2.")
            .size(13.0)
            .color(theme::TEXT_SECONDARY),
    );
}

fn render_metric(ui: &mut Ui, label: &str, value: &str) {
    ui.label(
        RichText::new(label)
            .size(10.5)
            .strong()
            .color(theme::TEXT_SECONDARY),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new(value)
            .font(FontId::monospace(14.0))
            .color(theme::TEXT_PRIMARY),
    );
}

fn draw_capacity_bar(painter: &egui::Painter, rect: egui::Rect, ratio: f32) {
    painter.rect_filled(rect, theme::BAR_CORNER_RADIUS, theme::BORDER_HAIRLINE);

    let clamped = ratio.clamp(0.0, 1.0);
    if clamped > 0.0 {
        let fill_width = (rect.width() * clamped).max(2.0).min(rect.width());
        let fill_rect = egui::Rect::from_min_max(
            rect.min,
            egui::pos2(rect.left() + fill_width, rect.bottom()),
        );
        painter.rect_filled(fill_rect, theme::BAR_CORNER_RADIUS, theme::ACCENT);
    }
}
