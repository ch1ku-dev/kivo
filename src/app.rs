use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use eframe::CreationContext;
use egui::{
    Align, Align2, CentralPanel, Color32, FontId, Frame, Layout, Margin, Panel, RichText,
    ScrollArea, Sense, Stroke, Ui, Vec2,
};

use crate::{
    drives::{self, format_bytes, DriveInfo},
    model::{NodeId, ScanTree},
    scanner::{self, ScanEvent, ScanHandle},
    theme,
};

const SCAN_REPAINT_INTERVAL: Duration = Duration::from_millis(50);

struct ActiveScan {
    root_path: PathBuf,
    handle: ScanHandle,
    started_at: Instant,
    files: u64,
    dirs: u64,
    bytes: u64,
    errors: u64,
    current_path: String,
    cancelling: bool,
}

enum ScanState {
    Idle,
    Scanning(ActiveScan),
    Finished {
        tree: ScanTree,
        top_children: Vec<NodeId>,
    },
    Cancelled {
        root_path: PathBuf,
    },
}

pub struct KivoApp {
    drives: Vec<DriveInfo>,
    selected_drive: Option<String>,
    scan_state: ScanState,
}

impl KivoApp {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        theme::apply_theme(&cc.egui_ctx);

        let mut app = Self {
            drives: Vec::new(),
            selected_drive: None,
            scan_state: ScanState::Idle,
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

    fn is_scanning(&self) -> bool {
        matches!(self.scan_state, ScanState::Scanning(_))
    }

    fn selected_drive_info(&self) -> Option<&DriveInfo> {
        let root = self.selected_drive.as_deref()?;
        self.drives.iter().find(|d| d.root == root)
    }

    fn start_scan(&mut self, root_path: PathBuf) {
        if self.is_scanning() {
            return;
        }
        let initial_path = root_path.to_string_lossy().into_owned();
        let handle = scanner::start_scan(root_path.clone());
        self.scan_state = ScanState::Scanning(ActiveScan {
            root_path,
            handle,
            started_at: Instant::now(),
            files: 0,
            dirs: 0,
            bytes: 0,
            errors: 0,
            current_path: initial_path,
            cancelling: false,
        });
    }

    fn poll_scan_events(&mut self, ctx: &egui::Context) {
        let mut transition: Option<ScanState> = None;

        if let ScanState::Scanning(active) = &mut self.scan_state {
            let mut disconnected = false;
            loop {
                match active.handle.receiver().try_recv() {
                    Ok(ScanEvent::Progress {
                        files,
                        dirs,
                        bytes,
                        errors,
                        current_path,
                    }) => {
                        active.files = files;
                        active.dirs = dirs;
                        active.bytes = bytes;
                        active.errors = errors;
                        active.current_path = current_path;
                    }
                    Ok(ScanEvent::Finished(tree)) => {
                        let top_children = tree.children_sorted_by_size(tree.root_id);
                        transition = Some(ScanState::Finished { tree, top_children });
                        break;
                    }
                    Ok(ScanEvent::Cancelled) => {
                        transition = Some(ScanState::Cancelled {
                            root_path: active.root_path.clone(),
                        });
                        break;
                    }
                    Err(crossbeam_channel::TryRecvError::Empty) => break,
                    Err(crossbeam_channel::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }

            if transition.is_none() && disconnected {
                transition = Some(ScanState::Cancelled {
                    root_path: active.root_path.clone(),
                });
            }
        }

        if let Some(next_state) = transition {
            self.scan_state = next_state;
        }

        // Request periodic repaints ONLY while a scan is actively running.
        if self.is_scanning() {
            ctx.request_repaint_after(SCAN_REPAINT_INTERVAL);
        }
    }

    fn render_top_bar(&mut self, ui: &mut Ui) {
        let scanning = self.is_scanning();
        let can_scan = !scanning && self.selected_drive.is_some();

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

                        let open_text_color = if scanning {
                            theme::TEXT_DISABLED
                        } else {
                            theme::TEXT_PRIMARY
                        };
                        let open_btn =
                            egui::Button::new(RichText::new("Open Folder…").color(open_text_color))
                                .fill(if scanning {
                                    theme::BG_SURFACE
                                } else {
                                    theme::BG_ELEVATED
                                })
                                .stroke(theme::hairline_stroke())
                                .corner_radius(theme::CONTROL_CORNER_RADIUS)
                                .min_size(Vec2::new(104.0, 28.0));

                        if ui.add_enabled(!scanning, open_btn).clicked() {
                            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                self.start_scan(folder);
                            }
                        }

                        let scan_fill = if can_scan {
                            theme::ACCENT
                        } else {
                            theme::BG_SURFACE
                        };
                        let scan_stroke = if can_scan {
                            Stroke::new(1.0, theme::ACCENT)
                        } else {
                            theme::hairline_stroke()
                        };
                        let scan_text_color = if can_scan {
                            Color32::from_rgb(0xFF, 0xFF, 0xFF)
                        } else {
                            theme::TEXT_DISABLED
                        };
                        let scan_btn =
                            egui::Button::new(RichText::new("Scan").color(scan_text_color))
                                .fill(scan_fill)
                                .stroke(scan_stroke)
                                .corner_radius(theme::CONTROL_CORNER_RADIUS)
                                .min_size(Vec2::new(68.0, 28.0));

                        if ui.add_enabled(can_scan, scan_btn).clicked() {
                            if let Some(root) = self.selected_drive.clone() {
                                self.start_scan(PathBuf::from(root));
                            }
                        }

                        // Disabled search hint (Ctrl+P)
                        let search_size = Vec2::new(210.0, 28.0);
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
        let status_text = match &self.scan_state {
            ScanState::Idle => {
                let count = self.drives.len();
                let noun = if count == 1 { "drive" } else { "drives" };
                format!("{count} {noun} detected · Read-only mode")
            }
            ScanState::Scanning(active) => {
                if active.cancelling {
                    "Cancelling scan… · Read-only mode".to_owned()
                } else {
                    "Scanning…".to_owned()
                }
            }
            ScanState::Cancelled { .. } => "Scan cancelled".to_owned(),
            ScanState::Finished { tree, .. } => {
                let total = tree.root().map_or(0, |r| r.total_size);
                format!(
                    "Scanned {} in {} · {} access denied · Read-only mode",
                    format_bytes(total),
                    format_duration(tree.elapsed),
                    format_count(tree.access_denied),
                )
            }
        };

        let resp = Panel::bottom("status_bar")
            .exact_size(28.0)
            .frame(
                Frame::new()
                    .fill(theme::BG_SURFACE)
                    .inner_margin(Margin::symmetric(16, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new(status_text)
                            .size(11.5)
                            .color(theme::TEXT_SECONDARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("Phase 2 · Scanner")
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
                        RichText::new("Treemap, search, and snapshots arrive in later phases.")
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

    fn render_main_canvas(&mut self, ui: &mut Ui) {
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::BG_CANVAS)
                    .inner_margin(Margin::same(24)),
            )
            .show(ui, |ui| match &self.scan_state {
                ScanState::Idle => {
                    self.render_idle_state(ui, None);
                }
                ScanState::Cancelled { root_path } => {
                    let note = format!("Scan cancelled for {}.", root_path.to_string_lossy());
                    self.render_idle_state(ui, Some(&note));
                }
                ScanState::Scanning(active) => {
                    let elapsed = active.started_at.elapsed();
                    if render_scanning_state(ui, active, elapsed) {
                        active.handle.cancel();
                        if let ScanState::Scanning(a) = &mut self.scan_state {
                            a.cancelling = true;
                        }
                    }
                }
                ScanState::Finished { tree, top_children } => {
                    render_finished_state(ui, tree, top_children);
                }
            });
    }

    fn render_idle_state(&self, ui: &mut Ui, notice: Option<&str>) {
        let avail = ui.available_size();
        ui.vertical_centered(|ui| {
            let top_pad = (avail.y * 0.22).max(16.0);
            ui.add_space(top_pad);

            let card_width = 480.0_f32.min(avail.x);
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
                                render_selected_drive_summary(ui, drive, notice);
                            } else {
                                ui.label(
                                    RichText::new("No Drive Selected")
                                        .heading()
                                        .color(theme::TEXT_PRIMARY),
                                );
                                ui.add_space(8.0);
                                let msg = notice.unwrap_or(
                                    "Select a drive or click Open Folder… to scan storage.",
                                );
                                ui.label(
                                    RichText::new(msg).size(13.5).color(theme::TEXT_SECONDARY),
                                );
                            }
                        });
                },
            );
        });
    }
}

impl eframe::App for KivoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_scan_events(ui.ctx());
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

    let bar_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + pad_x, rect.top() + 28.0),
        egui::pos2(rect.right() - pad_x, rect.top() + 31.0),
    );
    draw_capacity_bar(painter, bar_rect, drive.usage_ratio);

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

fn render_selected_drive_summary(ui: &mut Ui, drive: &DriveInfo, notice: Option<&str>) {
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
    draw_horizontal_divider(ui);
    ui.add_space(14.0);

    let message =
        notice.unwrap_or("Click Scan to analyze this drive, or Open Folder… to pick any path.");
    ui.label(
        RichText::new(message)
            .size(13.0)
            .color(theme::TEXT_SECONDARY),
    );
}

fn render_scanning_state(ui: &mut Ui, active: &ActiveScan, elapsed: Duration) -> bool {
    let mut cancel_clicked = false;
    let avail = ui.available_size();

    ui.vertical_centered(|ui| {
        let top_pad = (avail.y * 0.20).max(16.0);
        ui.add_space(top_pad);

        let card_width = 560.0_f32.min(avail.x);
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

                        ui.horizontal(|ui| {
                            let label = if active.cancelling {
                                "Cancelling…"
                            } else {
                                "Scanning"
                            };
                            ui.label(
                                RichText::new(label)
                                    .size(17.0)
                                    .strong()
                                    .color(theme::TEXT_PRIMARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format_duration(elapsed))
                                        .font(FontId::monospace(12.5))
                                        .color(theme::ACCENT),
                                );
                            });
                        });

                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(truncate_middle(&active.root_path.to_string_lossy(), 64))
                                .font(FontId::monospace(12.5))
                                .color(theme::TEXT_SECONDARY),
                        );

                        ui.add_space(16.0);

                        // Subtle animated-free matte indeterminate progress track
                        let (bar_rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 3.0),
                            Sense::hover(),
                        );
                        let painter = ui.painter();
                        painter.rect_filled(
                            bar_rect,
                            theme::BAR_CORNER_RADIUS,
                            theme::BORDER_HAIRLINE,
                        );
                        let t = (elapsed.as_secs_f32() * 0.65).fract();
                        let seg_w = bar_rect.width() * 0.28;
                        let start_x = bar_rect.left() + (bar_rect.width() + seg_w) * t - seg_w;
                        let seg_left = start_x.max(bar_rect.left());
                        let seg_right = (start_x + seg_w).min(bar_rect.right());
                        if seg_right > seg_left {
                            painter.rect_filled(
                                egui::Rect::from_min_max(
                                    egui::pos2(seg_left, bar_rect.top()),
                                    egui::pos2(seg_right, bar_rect.bottom()),
                                ),
                                theme::BAR_CORNER_RADIUS,
                                theme::ACCENT,
                            );
                        }

                        ui.add_space(18.0);

                        ui.columns(4, |cols| {
                            render_metric(&mut cols[0], "FILES", &format_count(active.files));
                            render_metric(&mut cols[1], "FOLDERS", &format_count(active.dirs));
                            render_metric(&mut cols[2], "SCANNED", &format_bytes(active.bytes));
                            render_metric(&mut cols[3], "ERRORS", &format_count(active.errors));
                        });

                        ui.add_space(16.0);
                        draw_horizontal_divider(ui);
                        ui.add_space(12.0);

                        ui.label(
                            RichText::new(truncate_middle(&active.current_path, 66))
                                .font(FontId::monospace(11.5))
                                .color(theme::TEXT_DISABLED),
                        );

                        ui.add_space(16.0);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let btn = egui::Button::new(RichText::new("Cancel").color(
                                if active.cancelling {
                                    theme::TEXT_DISABLED
                                } else {
                                    theme::TEXT_PRIMARY
                                },
                            ))
                            .fill(theme::BG_ELEVATED)
                            .stroke(theme::hairline_stroke())
                            .corner_radius(theme::CONTROL_CORNER_RADIUS)
                            .min_size(Vec2::new(82.0, 28.0));

                            if ui.add_enabled(!active.cancelling, btn).clicked() {
                                cancel_clicked = true;
                            }
                        });
                    });
            },
        );
    });

    cancel_clicked
}

fn render_finished_state(ui: &mut Ui, tree: &ScanTree, top_children: &[NodeId]) {
    let root = tree.root();
    let total_size = root.map_or(0, |r| r.total_size);
    let file_count = root.map_or(0, |r| r.file_count);
    let dir_count = root.map_or(0, |r| r.dir_count);

    // Summary header card
    Frame::new()
        .fill(theme::BG_SURFACE)
        .stroke(theme::hairline_stroke())
        .corner_radius(theme::CONTROL_CORNER_RADIUS)
        .inner_margin(Margin::symmetric(20, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(truncate_middle(&tree.root_path.to_string_lossy(), 72))
                        .font(FontId::monospace(15.0))
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format_duration(tree.elapsed))
                            .font(FontId::monospace(12.0))
                            .color(theme::TEXT_SECONDARY),
                    );
                });
            });

            ui.add_space(12.0);

            let stat_cols = if tree.access_denied > 0 { 4 } else { 3 };
            ui.columns(stat_cols, |cols| {
                render_metric(&mut cols[0], "TOTAL SCANNED", &format_bytes(total_size));
                render_metric(&mut cols[1], "FILES", &format_count(file_count));
                render_metric(&mut cols[2], "FOLDERS", &format_count(dir_count));
                if tree.access_denied > 0 {
                    render_metric(
                        &mut cols[3],
                        "ACCESS DENIED",
                        &format_count(tree.access_denied),
                    );
                }
            });
        });

    ui.add_space(16.0);

    // Section header
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("TOP ITEMS")
                .size(11.0)
                .strong()
                .color(theme::TEXT_SECONDARY),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!(
                    "{} immediate {}",
                    format_count(top_children.len() as u64),
                    if top_children.len() == 1 {
                        "entry"
                    } else {
                        "entries"
                    }
                ))
                .size(11.5)
                .color(theme::TEXT_DISABLED),
            );
        });
    });
    ui.add_space(6.0);

    // Table surface
    Frame::new()
        .fill(theme::BG_SURFACE)
        .stroke(theme::hairline_stroke())
        .corner_radius(theme::CONTROL_CORNER_RADIUS)
        .inner_margin(Margin::symmetric(0, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            // Column headers
            let header_size = Vec2::new(ui.available_width(), 30.0);
            let (hrect, _) = ui.allocate_exact_size(header_size, Sense::hover());
            let hp = ui.painter();
            let col_layout = TableCols::from_rect(hrect);

            hp.text(
                egui::pos2(col_layout.name_x, hrect.center().y),
                Align2::LEFT_CENTER,
                "NAME",
                FontId::proportional(10.5),
                theme::TEXT_SECONDARY,
            );
            hp.text(
                egui::pos2(col_layout.items_right, hrect.center().y),
                Align2::RIGHT_CENTER,
                "FILES",
                FontId::proportional(10.5),
                theme::TEXT_SECONDARY,
            );
            hp.text(
                egui::pos2(col_layout.share_right, hrect.center().y),
                Align2::RIGHT_CENTER,
                "SHARE",
                FontId::proportional(10.5),
                theme::TEXT_SECONDARY,
            );
            hp.text(
                egui::pos2(col_layout.size_right, hrect.center().y),
                Align2::RIGHT_CENTER,
                "SIZE",
                FontId::proportional(10.5),
                theme::TEXT_SECONDARY,
            );
            hp.line_segment(
                [hrect.left_bottom(), hrect.right_bottom()],
                theme::hairline_stroke(),
            );

            if top_children.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("This folder is empty.")
                            .size(13.0)
                            .color(theme::TEXT_DISABLED),
                    );
                });
                ui.add_space(24.0);
                return;
            }

            let max_height = ui.available_height().max(120.0);
            ScrollArea::vertical()
                .id_salt("top_children_scroll")
                .max_height(max_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (idx, &child_id) in top_children.iter().enumerate() {
                        let Some(node) = tree.node(child_id) else {
                            continue;
                        };
                        let share = if total_size > 0 {
                            (node.total_size as f64 / total_size as f64).clamp(0.0, 1.0) as f32
                        } else {
                            0.0
                        };

                        let row_size = Vec2::new(ui.available_width(), 38.0);
                        let (rrect, resp) = ui.allocate_exact_size(row_size, Sense::hover());
                        let painter = ui.painter();
                        let cols = TableCols::from_rect(rrect);

                        if resp.hovered() {
                            painter.rect_filled(
                                rrect,
                                egui::CornerRadius::ZERO,
                                theme::BG_ELEVATED,
                            );
                        }

                        // Subtle type pill
                        let tag = if node.is_dir { "DIR" } else { "FILE" };
                        let tag_color = if node.is_dir {
                            theme::ACCENT
                        } else {
                            theme::TEXT_DISABLED
                        };
                        painter.text(
                            egui::pos2(cols.tag_x, rrect.center().y),
                            Align2::LEFT_CENTER,
                            tag,
                            FontId::monospace(10.0),
                            tag_color,
                        );

                        let max_name_chars =
                            ((cols.items_right - cols.name_x - 80.0) / 7.2).max(12.0) as usize;
                        painter.text(
                            egui::pos2(cols.name_x, rrect.center().y),
                            Align2::LEFT_CENTER,
                            truncate_end(&node.name, max_name_chars),
                            FontId::proportional(13.0),
                            theme::TEXT_PRIMARY,
                        );

                        let items_label = if node.is_dir {
                            format_count(node.file_count)
                        } else {
                            "—".to_owned()
                        };
                        painter.text(
                            egui::pos2(cols.items_right, rrect.center().y),
                            Align2::RIGHT_CENTER,
                            items_label,
                            FontId::monospace(11.5),
                            theme::TEXT_SECONDARY,
                        );

                        // Inline share bar + percentage
                        let bar_rect = egui::Rect::from_min_max(
                            egui::pos2(cols.bar_left, rrect.center().y - 1.5),
                            egui::pos2(cols.bar_right, rrect.center().y + 1.5),
                        );
                        draw_capacity_bar(painter, bar_rect, share);

                        painter.text(
                            egui::pos2(cols.share_right, rrect.center().y),
                            Align2::RIGHT_CENTER,
                            format!("{:.1}%", share * 100.0),
                            FontId::monospace(11.5),
                            theme::TEXT_SECONDARY,
                        );

                        painter.text(
                            egui::pos2(cols.size_right, rrect.center().y),
                            Align2::RIGHT_CENTER,
                            format_bytes(node.total_size),
                            FontId::monospace(12.0),
                            theme::TEXT_PRIMARY,
                        );

                        if idx + 1 < top_children.len() {
                            painter.line_segment(
                                [rrect.left_bottom(), rrect.right_bottom()],
                                theme::hairline_stroke(),
                            );
                        }

                        if resp.hovered() {
                            let full = tree.full_path(child_id);
                            resp.on_hover_text(full.to_string_lossy().into_owned());
                        }
                    }
                });
        });
}

struct TableCols {
    tag_x: f32,
    name_x: f32,
    items_right: f32,
    bar_left: f32,
    bar_right: f32,
    share_right: f32,
    size_right: f32,
}

impl TableCols {
    fn from_rect(rect: egui::Rect) -> Self {
        let size_right = rect.right() - 16.0;
        let share_right = size_right - 104.0;
        let bar_right = share_right - 50.0;
        let bar_left = bar_right - 72.0;
        let items_right = bar_left - 24.0;
        let tag_x = rect.left() + 16.0;
        let name_x = tag_x + 42.0;
        Self {
            tag_x,
            name_x,
            items_right,
            bar_left,
            bar_right,
            share_right,
            size_right,
        }
    }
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

fn draw_horizontal_divider(ui: &mut Ui) {
    let y = ui.cursor().top();
    let range = ui.available_rect_before_wrap();
    ui.painter().line_segment(
        [egui::pos2(range.left(), y), egui::pos2(range.right(), y)],
        theme::hairline_stroke(),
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

fn format_duration(duration: Duration) -> String {
    let secs = duration.as_secs_f64();
    if secs < 1.0 {
        format!("{:.0} ms", secs * 1000.0)
    } else if secs < 60.0 {
        format!("{secs:.2}s")
    } else {
        let total = duration.as_secs();
        let mins = total / 60;
        let rem = total % 60;
        format!("{mins}m {rem:02}s")
    }
}

fn format_count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn truncate_middle(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars <= 3 {
        return s.to_owned();
    }
    let keep = max_chars - 1;
    let head = keep / 3;
    let tail = keep - head;
    let start: String = s.chars().take(head).collect();
    let end: String = s.chars().skip(count - tail).collect();
    format!("{start}…{end}")
}

fn truncate_end(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars <= 1 {
        return s.to_owned();
    }
    let head: String = s.chars().take(max_chars - 1).collect();
    format!("{head}…")
}
