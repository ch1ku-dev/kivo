use std::{
    cmp::Ordering,
    path::PathBuf,
    time::{Duration, Instant},
};

use eframe::CreationContext;
use egui::{
    Align, Align2, CentralPanel, Color32, FontId, Frame, Id, Key, Layout, Margin, Modifiers, Panel,
    RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2,
};

use crate::{
    drives::{self, format_bytes, DriveInfo},
    model::{NodeId, ScanTree},
    scanner::{self, ScanEvent, ScanHandle},
    shell, theme,
    treemap::{self, TreemapCache},
};

const SCAN_REPAINT_INTERVAL: Duration = Duration::from_millis(50);
const TOAST_DURATION: Duration = Duration::from_secs(4);
const LARGEST_FILES_LIMIT: usize = 200;
const SEARCH_RESULTS_LIMIT: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveView {
    Explorer,
    Treemap,
    LargestFiles,
    Search,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortColumn {
    Name,
    Size,
    Files,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    fn toggle(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Self::Asc => "▲",
            Self::Desc => "▼",
        }
    }
}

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

struct ScanSession {
    tree: ScanTree,
    scan_generation: u64,
    largest_files: Vec<NodeId>,
    current_dir: NodeId,
    sort_col: SortColumn,
    sort_dir: SortDirection,
    cached_children: Vec<NodeId>,
    selected_node: Option<NodeId>,
    treemap_cache: TreemapCache,
    treemap_context_node: Option<NodeId>,
    cached_search_query: String,
    cached_search_results: Vec<NodeId>,
}

impl ScanSession {
    fn new(tree: ScanTree, scan_generation: u64) -> Self {
        let root_id = tree.root_id;
        let largest_files = tree.largest_files(LARGEST_FILES_LIMIT);
        let mut session = Self {
            tree,
            scan_generation,
            largest_files,
            current_dir: root_id,
            sort_col: SortColumn::Size,
            sort_dir: SortDirection::Desc,
            cached_children: Vec::new(),
            selected_node: None,
            treemap_cache: TreemapCache::default(),
            treemap_context_node: None,
            cached_search_query: String::new(),
            cached_search_results: Vec::new(),
        };
        session.rebuild_children_cache();
        session
    }

    fn rebuild_children_cache(&mut self) {
        if self.sort_col == SortColumn::Size && self.sort_dir == SortDirection::Desc {
            self.cached_children = self.tree.children_sorted_by_size(self.current_dir);
            return;
        }

        let Some(dir) = self.tree.node(self.current_dir) else {
            self.cached_children.clear();
            return;
        };

        let mut children = dir.children.clone();
        let col = self.sort_col;
        let sort_dir = self.sort_dir;
        let nodes = &self.tree.nodes;

        children.sort_by(|&a, &b| {
            let (Some(na), Some(nb)) = (nodes.get(a as usize), nodes.get(b as usize)) else {
                return Ordering::Equal;
            };

            let ord = match col {
                SortColumn::Name => na
                    .name
                    .to_ascii_lowercase()
                    .cmp(&nb.name.to_ascii_lowercase()),
                SortColumn::Size => na.total_size.cmp(&nb.total_size),
                SortColumn::Files => {
                    let fa = if na.is_dir { na.file_count } else { 0 };
                    let fb = if nb.is_dir { nb.file_count } else { 0 };
                    fa.cmp(&fb)
                }
            };

            let directed = match sort_dir {
                SortDirection::Asc => ord,
                SortDirection::Desc => ord.reverse(),
            };

            directed
                .then_with(|| nb.is_dir.cmp(&na.is_dir))
                .then_with(|| {
                    na.name
                        .to_ascii_lowercase()
                        .cmp(&nb.name.to_ascii_lowercase())
                })
        });

        self.cached_children = children;
    }

    fn navigate_to(&mut self, dir_id: NodeId) {
        if self.tree.node(dir_id).is_some_and(|n| n.is_dir) {
            self.current_dir = dir_id;
            self.selected_node = None;
            self.rebuild_children_cache();
        }
    }

    fn navigate_up(&mut self) -> bool {
        if self.current_dir == self.tree.root_id {
            return false;
        }
        if let Some(parent) = self.tree.node(self.current_dir).and_then(|n| n.parent) {
            self.navigate_to(parent);
            return true;
        }
        false
    }

    fn toggle_sort(&mut self, col: SortColumn) {
        if self.sort_col == col {
            self.sort_dir = self.sort_dir.toggle();
        } else {
            self.sort_col = col;
            self.sort_dir = match col {
                SortColumn::Name => SortDirection::Asc,
                SortColumn::Size | SortColumn::Files => SortDirection::Desc,
            };
        }
        self.rebuild_children_cache();
    }

    fn ensure_search_cache(&mut self, query: &str) {
        if self.cached_search_query != query {
            self.cached_search_results = self.tree.search(query, SEARCH_RESULTS_LIMIT);
            self.cached_search_query.clear();
            self.cached_search_query.push_str(query);
        }
    }

    fn reveal_parent_of(&mut self, node_id: NodeId) {
        if let Some(parent) = self.tree.node(node_id).and_then(|n| n.parent) {
            self.current_dir = parent;
            self.selected_node = Some(node_id);
            self.rebuild_children_cache();
        }
    }
}

enum ScanState {
    Idle,
    Scanning(ActiveScan),
    Finished(ScanSession),
    Cancelled { root_path: PathBuf },
}

enum PendingAction {
    NavigateDir(NodeId),
    NavigateUp,
    ToggleSort(SortColumn),
    SelectNode(NodeId),
    ShowInExplorer(NodeId),
    OpenFolder(PathBuf),
    RevealInExplorer(PathBuf),
    CopyPath(PathBuf),
    SwitchView(ActiveView),
}

pub struct KivoApp {
    drives: Vec<DriveInfo>,
    selected_drive: Option<String>,
    scan_state: ScanState,
    scan_generation: u64,
    active_view: ActiveView,
    search_query: String,
    search_focus_requested: bool,
    status_toast: Option<(String, Instant)>,
}

impl KivoApp {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        theme::apply_theme(&cc.egui_ctx);

        let mut app = Self {
            drives: Vec::new(),
            selected_drive: None,
            scan_state: ScanState::Idle,
            scan_generation: 0,
            active_view: ActiveView::Explorer,
            search_query: String::new(),
            search_focus_requested: false,
            status_toast: None,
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

    fn has_scan(&self) -> bool {
        matches!(self.scan_state, ScanState::Finished(_))
    }

    fn selected_drive_info(&self) -> Option<&DriveInfo> {
        let root = self.selected_drive.as_deref()?;
        self.drives.iter().find(|d| d.root == root)
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.status_toast = Some((msg.into(), Instant::now()));
    }

    fn search_widget_id() -> Id {
        Id::unique("kivo_search_input")
    }

    fn start_scan(&mut self, root_path: PathBuf) {
        if self.is_scanning() {
            return;
        }
        let initial_path = root_path.to_string_lossy().into_owned();
        let handle = scanner::start_scan(root_path.clone());
        self.search_query.clear();
        self.active_view = ActiveView::Explorer;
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
                        self.scan_generation = self.scan_generation.wrapping_add(1);
                        transition = Some(ScanState::Finished(ScanSession::new(
                            tree,
                            self.scan_generation,
                        )));
                        self.active_view = ActiveView::Explorer;
                        self.search_query.clear();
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

        // Expire transient toast without continuous polling.
        if let Some((_, created_at)) = &self.status_toast {
            let elapsed = created_at.elapsed();
            if elapsed >= TOAST_DURATION {
                self.status_toast = None;
            } else if !self.is_scanning() {
                ctx.request_repaint_after(TOAST_DURATION - elapsed);
            }
        }

        // Request periodic repaints ONLY while a scan is actively running.
        if self.is_scanning() {
            ctx.request_repaint_after(SCAN_REPAINT_INTERVAL);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if !self.has_scan() {
            return;
        }

        let search_id = Self::search_widget_id();
        let search_has_focus = ctx.memory(|m| m.has_focus(search_id));

        let focus_search = ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::P) || i.consume_key(Modifiers::COMMAND, Key::F)
        });
        if focus_search {
            self.active_view = ActiveView::Search;
            self.search_focus_requested = true;
            return;
        }

        let pressed_escape = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if pressed_escape && (search_has_focus || self.active_view == ActiveView::Search) {
            self.search_query.clear();
            self.active_view = ActiveView::Explorer;
            ctx.memory_mut(|m| m.surrender_focus(search_id));
            return;
        }

        let reveal_shortcut =
            ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::E));
        if reveal_shortcut {
            let target_path = match &self.scan_state {
                ScanState::Finished(session) => {
                    session.selected_node.map(|id| session.tree.full_path(id))
                }
                _ => None,
            };
            if let Some(path) = target_path {
                self.apply_action(ctx, PendingAction::RevealInExplorer(path));
            }
            return;
        }

        if search_has_focus {
            return;
        }

        if matches!(self.active_view, ActiveView::Explorer | ActiveView::Treemap) {
            let pressed_back = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace));
            if pressed_back {
                self.apply_action(ctx, PendingAction::NavigateUp);
                return;
            }

            let pressed_enter = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            if pressed_enter {
                let selected_dir = match &self.scan_state {
                    ScanState::Finished(session) => session
                        .selected_node
                        .filter(|&id| session.tree.node(id).is_some_and(|n| n.is_dir)),
                    _ => None,
                };
                if let Some(dir_id) = selected_dir {
                    self.apply_action(ctx, PendingAction::NavigateDir(dir_id));
                }
            }
        }
    }

    fn apply_action(&mut self, ctx: &egui::Context, action: PendingAction) {
        match action {
            PendingAction::NavigateDir(dir_id) => {
                if let ScanState::Finished(session) = &mut self.scan_state {
                    session.navigate_to(dir_id);
                    if self.active_view != ActiveView::Treemap {
                        self.active_view = ActiveView::Explorer;
                    }
                }
            }
            PendingAction::NavigateUp => {
                if let ScanState::Finished(session) = &mut self.scan_state {
                    session.navigate_up();
                }
            }
            PendingAction::ToggleSort(col) => {
                if let ScanState::Finished(session) = &mut self.scan_state {
                    session.toggle_sort(col);
                }
            }
            PendingAction::SelectNode(id) => {
                if let ScanState::Finished(session) = &mut self.scan_state {
                    session.selected_node = Some(id);
                }
            }
            PendingAction::ShowInExplorer(id) => {
                if let ScanState::Finished(session) = &mut self.scan_state {
                    session.reveal_parent_of(id);
                    self.active_view = ActiveView::Explorer;
                }
            }
            PendingAction::OpenFolder(path) => match shell::open_folder(&path) {
                Ok(()) => self.set_toast(format!("Opened {}", path.to_string_lossy())),
                Err(err) => self.set_toast(err),
            },
            PendingAction::RevealInExplorer(path) => match shell::reveal_in_explorer(&path) {
                Ok(()) => self.set_toast("Revealed in Explorer"),
                Err(err) => self.set_toast(err),
            },
            PendingAction::CopyPath(path) => {
                ctx.copy_text(path.to_string_lossy().into_owned());
                self.set_toast("Copied path to clipboard");
            }
            PendingAction::SwitchView(view) => {
                self.active_view = view;
                if view == ActiveView::Search {
                    self.search_focus_requested = true;
                }
            }
        }
    }

    fn render_top_bar(&mut self, ui: &mut Ui) {
        let scanning = self.is_scanning();
        let has_scan = self.has_scan();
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

                        // Search box (interactive once a scan is loaded)
                        if has_scan {
                            let search_id = Self::search_widget_id();
                            let box_size = Vec2::new(248.0, 28.0);
                            let (box_rect, _) = ui.allocate_exact_size(box_size, Sense::hover());
                            ui.painter().rect(
                                box_rect,
                                theme::CONTROL_CORNER_RADIUS,
                                theme::BG_CANVAS,
                                theme::hairline_stroke(),
                                egui::StrokeKind::Inside,
                            );

                            let inner_rect = box_rect.shrink2(Vec2::new(10.0, 2.0));
                            ui.scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(inner_rect)
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    let edit_width = if self.search_query.is_empty() {
                                        inner_rect.width()
                                    } else {
                                        (inner_rect.width() - 24.0).max(40.0)
                                    };
                                    let edit = TextEdit::singleline(&mut self.search_query)
                                        .id(search_id)
                                        .frame(egui::Frame::NONE)
                                        .desired_width(edit_width)
                                        .align(Align2::LEFT_CENTER)
                                        .hint_text(
                                            RichText::new("Search files…  Ctrl+P")
                                                .color(theme::TEXT_DISABLED),
                                        )
                                        .text_color(theme::TEXT_PRIMARY)
                                        .font(FontId::proportional(12.5));

                                    let edit_resp = ui.add(edit);

                                    if self.search_focus_requested {
                                        edit_resp.request_focus();
                                        self.search_focus_requested = false;
                                    }

                                    if edit_resp.changed() && !self.search_query.trim().is_empty() {
                                        self.active_view = ActiveView::Search;
                                    }

                                    if !self.search_query.is_empty() {
                                        let clear_btn = egui::Button::new(
                                            RichText::new("×")
                                                .size(13.5)
                                                .color(theme::TEXT_SECONDARY),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE)
                                        .min_size(Vec2::new(18.0, 18.0));
                                        if ui.add(clear_btn).clicked() {
                                            self.search_query.clear();
                                            if self.active_view == ActiveView::Search {
                                                self.active_view = ActiveView::Explorer;
                                            }
                                        }
                                    }
                                },
                            );
                        } else {
                            let search_size = Vec2::new(248.0, 28.0);
                            let (search_rect, _) =
                                ui.allocate_exact_size(search_size, Sense::hover());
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
                        }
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
        let status_text = if let Some((toast, _)) = &self.status_toast {
            toast.clone()
        } else {
            match &self.scan_state {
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
                ScanState::Finished(session) => {
                    let total = session.tree.root().map_or(0, |r| r.total_size);
                    format!(
                        "Scanned {} in {} · {} access denied · Read-only mode",
                        format_bytes(total),
                        format_duration(session.tree.elapsed),
                        format_count(session.tree.access_denied),
                    )
                }
            }
        };

        let status_color = if self.status_toast.is_some() {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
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
                    ui.label(RichText::new(status_text).size(11.5).color(status_color));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let hint = if self.has_scan() {
                            "Ctrl+P Search · Backspace Up · Ctrl+Shift+E Reveal"
                        } else {
                            "Phase 4 · Treemap"
                        };
                        ui.label(RichText::new(hint).size(11.5).color(theme::TEXT_DISABLED));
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
        let has_scan = self.has_scan();
        let active_view = self.active_view;
        let mut requested_view: Option<ActiveView> = None;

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
                    let views = [
                        (ActiveView::Search, "Search", "Ctrl+P"),
                        (ActiveView::LargestFiles, "Largest Files", "Top 200"),
                        (ActiveView::Treemap, "Treemap", ""),
                        (ActiveView::Explorer, "Explorer", ""),
                    ];
                    for (view, label, badge) in views {
                        if render_view_nav_item(ui, label, badge, active_view == view, has_scan) {
                            requested_view = Some(view);
                        }
                        ui.add_space(3.0);
                    }

                    ui.add_space(6.0);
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

        if let Some(view) = requested_view {
            let ctx = ui.ctx().clone();
            self.apply_action(&ctx, PendingAction::SwitchView(view));
        }
    }

    fn render_main_canvas(&mut self, ui: &mut Ui) {
        let mut action: Option<PendingAction> = None;

        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::BG_CANVAS)
                    .inner_margin(Margin::same(24)),
            )
            .show(ui, |ui| match &mut self.scan_state {
                ScanState::Idle => {
                    render_idle_card(ui, self.selected_drive_info(), None);
                }
                ScanState::Cancelled { root_path } => {
                    let note = format!("Scan cancelled for {}.", root_path.to_string_lossy());
                    render_idle_card(ui, self.selected_drive_info(), Some(&note));
                }
                ScanState::Scanning(active) => {
                    let elapsed = active.started_at.elapsed();
                    if render_scanning_state(ui, active, elapsed) {
                        active.handle.cancel();
                        active.cancelling = true;
                    }
                }
                ScanState::Finished(session) => {
                    render_summary_header(ui, &session.tree);
                    ui.add_space(14.0);

                    match self.active_view {
                        ActiveView::Explorer => {
                            action = render_explorer_view(ui, session);
                        }
                        ActiveView::Treemap => {
                            action = render_treemap_view(ui, session);
                        }
                        ActiveView::LargestFiles => {
                            action = render_largest_files_view(ui, session);
                        }
                        ActiveView::Search => {
                            session.ensure_search_cache(&self.search_query);
                            action = render_search_view(ui, session, &self.search_query);
                        }
                    }
                }
            });

        if let Some(act) = action {
            let ctx = ui.ctx().clone();
            self.apply_action(&ctx, act);
        }
    }
}

impl eframe::App for KivoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_scan_events(ui.ctx());
        self.handle_shortcuts(ui.ctx());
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

fn render_view_nav_item(
    ui: &mut Ui,
    label: &str,
    badge: &str,
    active: bool,
    enabled: bool,
) -> bool {
    let size = Vec2::new(ui.available_width(), 30.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);

    let is_active = active && enabled;
    let fill = if is_active || (enabled && resp.hovered()) {
        theme::BG_ELEVATED
    } else {
        Color32::TRANSPARENT
    };
    let border = if is_active {
        theme::hairline_stroke()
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

    if is_active {
        let indicator = egui::Rect::from_min_max(
            rect.left_top() + Vec2::new(0.0, 7.0),
            egui::pos2(rect.left() + 2.5, rect.bottom() - 7.0),
        );
        painter.rect_filled(indicator, theme::BAR_CORNER_RADIUS, theme::ACCENT);
    }

    let text_color = if !enabled {
        theme::TEXT_DISABLED
    } else if is_active {
        theme::TEXT_PRIMARY
    } else {
        theme::TEXT_SECONDARY
    };

    painter.text(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        text_color,
    );

    if !badge.is_empty() {
        painter.text(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            badge,
            FontId::monospace(10.0),
            theme::TEXT_DISABLED,
        );
    }

    enabled && resp.clicked()
}

fn render_idle_card(ui: &mut Ui, drive: Option<&DriveInfo>, notice: Option<&str>) {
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

                        if let Some(drive) = drive {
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
                            let (bar_rect, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 4.0),
                                Sense::hover(),
                            );
                            draw_capacity_bar(ui.painter(), bar_rect, drive.usage_ratio);
                            ui.add_space(16.0);

                            ui.columns(3, |cols| {
                                render_metric(
                                    &mut cols[0],
                                    "TOTAL",
                                    &format_bytes(drive.total_bytes),
                                );
                                render_metric(
                                    &mut cols[1],
                                    "USED",
                                    &format_bytes(drive.used_bytes),
                                );
                                render_metric(
                                    &mut cols[2],
                                    "FREE",
                                    &format_bytes(drive.free_bytes),
                                );
                            });

                            ui.add_space(18.0);
                            draw_horizontal_divider(ui);
                            ui.add_space(14.0);

                            let message = notice.unwrap_or(
                                "Click Scan to analyze this drive, or Open Folder… to pick any path.",
                            );
                            ui.label(
                                RichText::new(message)
                                    .size(13.0)
                                    .color(theme::TEXT_SECONDARY),
                            );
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
                            ui.label(RichText::new(msg).size(13.5).color(theme::TEXT_SECONDARY));
                        }
                    });
            },
        );
    });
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

fn render_summary_header(ui: &mut Ui, tree: &ScanTree) {
    let root = tree.root();
    let total_size = root.map_or(0, |r| r.total_size);
    let file_count = root.map_or(0, |r| r.file_count);
    let dir_count = root.map_or(0, |r| r.dir_count);

    Frame::new()
        .fill(theme::BG_SURFACE)
        .stroke(theme::hairline_stroke())
        .corner_radius(theme::CONTROL_CORNER_RADIUS)
        .inner_margin(Margin::symmetric(20, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(truncate_middle(&tree.root_path.to_string_lossy(), 72))
                        .font(FontId::monospace(14.5))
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

            ui.add_space(10.0);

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
}

fn render_breadcrumb_bar(ui: &mut Ui, session: &ScanSession) -> Option<PendingAction> {
    let mut action = None;
    let tree = &session.tree;
    let at_root = session.current_dir == tree.root_id;

    ui.horizontal(|ui| {
        let up_btn = egui::Button::new(RichText::new("↑ Up").size(11.5).color(if at_root {
            theme::TEXT_DISABLED
        } else {
            theme::TEXT_PRIMARY
        }))
        .fill(if at_root {
            theme::BG_SURFACE
        } else {
            theme::BG_ELEVATED
        })
        .stroke(theme::hairline_stroke())
        .corner_radius(theme::CONTROL_CORNER_RADIUS)
        .min_size(Vec2::new(50.0, 24.0));

        if ui.add_enabled(!at_root, up_btn).clicked() {
            action = Some(PendingAction::NavigateUp);
        }

        ui.add_space(4.0);

        let chain = tree.ancestors(session.current_dir);
        ScrollArea::horizontal()
            .id_salt("breadcrumb_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (idx, &ancestor_id) in chain.iter().enumerate() {
                        if idx > 0 {
                            ui.label(RichText::new("›").size(12.5).color(theme::TEXT_DISABLED));
                        }
                        let Some(node) = tree.node(ancestor_id) else {
                            continue;
                        };
                        let is_current = ancestor_id == session.current_dir;
                        let label = RichText::new(&node.name)
                            .font(FontId::monospace(12.0))
                            .color(if is_current {
                                theme::TEXT_PRIMARY
                            } else {
                                theme::TEXT_SECONDARY
                            });
                        let crumb = ui.add(
                            egui::Button::new(label)
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE)
                                .corner_radius(theme::CONTROL_CORNER_RADIUS),
                        );
                        if crumb.clicked() && !is_current {
                            action = Some(PendingAction::NavigateDir(ancestor_id));
                        }
                    }
                });
            });
    });

    action
}

fn render_treemap_view(ui: &mut Ui, session: &mut ScanSession) -> Option<PendingAction> {
    let mut action = render_breadcrumb_bar(ui, session);
    ui.add_space(8.0);

    let current_total = session
        .tree
        .node(session.current_dir)
        .map_or(0, |n| n.total_size);

    let footer_height = 28.0;
    let map_height = (ui.available_height() - footer_height - 8.0).max(160.0);
    let map_width = ui.available_width().max(160.0);
    let (map_rect, _) = ui.allocate_exact_size(Vec2::new(map_width, map_height), Sense::hover());

    // Subtle matte hairline border around treemap container
    let outer_rect = map_rect;
    let inner_rect = map_rect.shrink(4.0);

    let tiles = session.treemap_cache.ensure_layout(
        &session.tree,
        session.scan_generation,
        session.current_dir,
        inner_rect,
    );

    ui.painter().rect(
        outer_rect,
        theme::CONTROL_CORNER_RADIUS,
        theme::BG_CANVAS,
        theme::hairline_stroke(),
        egui::StrokeKind::Inside,
    );

    if tiles.is_empty() {
        ui.painter().text(
            inner_rect.center(),
            Align2::CENTER_CENTER,
            "No non-empty items in this folder.",
            FontId::proportional(13.0),
            theme::TEXT_DISABLED,
        );
    } else {
        let interaction = treemap::render_treemap(ui, inner_rect, tiles, session.selected_node);

        if interaction.response.secondary_clicked() {
            if let Some(idx) = interaction.hovered {
                if let Some(tile) = tiles.get(idx) {
                    session.treemap_context_node = tile.node_id;
                    if let Some(id) = tile.node_id {
                        session.selected_node = Some(id);
                    }
                }
            } else {
                session.treemap_context_node = None;
            }
        }

        if let Some(idx) = interaction.double_clicked {
            if let Some(tile) = tiles.get(idx) {
                if tile.is_dir {
                    if let Some(dir_id) = tile.node_id {
                        action = Some(PendingAction::NavigateDir(dir_id));
                    }
                }
            }
        } else if let Some(idx) = interaction.clicked {
            if let Some(tile) = tiles.get(idx) {
                if let Some(id) = tile.node_id {
                    action = Some(PendingAction::SelectNode(id));
                }
            }
        }

        if let Some(idx) = interaction.hovered {
            if let Some(tile) = tiles.get(idx) {
                let pct = if current_total > 0 {
                    (tile.size as f64 / current_total as f64) * 100.0
                } else {
                    0.0
                };
                let tip = if tile.is_other {
                    format!(
                        "{}\nSize: {}\nShare: {:.1}%",
                        tile.label,
                        format_bytes(tile.size),
                        pct
                    )
                } else if tile.is_dir {
                    format!(
                        "{}\nSize: {}\nShare: {:.1}%\nFiles: {}\n\nDouble-click to zoom · Right-click for actions",
                        tile.label,
                        format_bytes(tile.size),
                        pct,
                        format_count(tile.file_count)
                    )
                } else {
                    format!(
                        "{}\nSize: {}\nShare: {:.1}%\n\nRight-click for actions",
                        tile.label,
                        format_bytes(tile.size),
                        pct
                    )
                };
                interaction.response.clone().on_hover_text(tip);
            }
        }

        if let Some(ctx_id) = session.treemap_context_node {
            if let Some(node) = session.tree.node(ctx_id) {
                let is_dir = node.is_dir;
                let full_path = session.tree.full_path(ctx_id);
                interaction.response.context_menu(|ui| {
                    if is_dir && ui.button("Open Folder").clicked() {
                        action = Some(PendingAction::OpenFolder(full_path.clone()));
                        ui.close();
                    }
                    if ui.button("Show in Explorer View").clicked() {
                        action = Some(PendingAction::ShowInExplorer(ctx_id));
                        ui.close();
                    }
                    if ui.button("Reveal in Explorer").clicked() {
                        action = Some(PendingAction::RevealInExplorer(full_path.clone()));
                        ui.close();
                    }
                    if ui.button("Copy Path").clicked() {
                        action = Some(PendingAction::CopyPath(full_path));
                        ui.close();
                    }
                });
            }
        }
    }

    // Compact footer showing selected item summary
    ui.add_space(6.0);
    Frame::new()
        .fill(theme::BG_SURFACE)
        .stroke(theme::hairline_stroke())
        .corner_radius(theme::CONTROL_CORNER_RADIUS)
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if let Some(sel_id) = session.selected_node {
                    if let Some(node) = session.tree.node(sel_id) {
                        let share = if current_total > 0 {
                            (node.total_size as f64 / current_total as f64) * 100.0
                        } else {
                            0.0
                        };
                        ui.label(
                            RichText::new(if node.is_dir { "DIR" } else { "FILE" })
                                .font(FontId::monospace(10.0))
                                .color(if node.is_dir {
                                    theme::ACCENT
                                } else {
                                    theme::TEXT_DISABLED
                                }),
                        );
                        ui.label(
                            RichText::new(truncate_end(&node.name, 56))
                                .size(12.0)
                                .color(theme::TEXT_PRIMARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} · {:.1}% of folder",
                                    format_bytes(node.total_size),
                                    share
                                ))
                                .font(FontId::monospace(11.5))
                                .color(theme::TEXT_SECONDARY),
                            );
                        });
                        return;
                    }
                }
                ui.label(
                    RichText::new(
                        "Double-click a folder to zoom in · Right-click any tile for actions",
                    )
                    .size(11.5)
                    .color(theme::TEXT_DISABLED),
                );
            });
        });

    action
}

fn render_explorer_view(ui: &mut Ui, session: &ScanSession) -> Option<PendingAction> {
    let mut action: Option<PendingAction> = render_breadcrumb_bar(ui, session);
    let tree = &session.tree;
    let current_node = tree.node(session.current_dir);
    let parent_total = current_node.map_or(0, |n| n.total_size);

    ui.add_space(8.0);

    // Table surface
    Frame::new()
        .fill(theme::BG_SURFACE)
        .stroke(theme::hairline_stroke())
        .corner_radius(theme::CONTROL_CORNER_RADIUS)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            let header_size = Vec2::new(ui.available_width(), 32.0);
            let (hrect, _) = ui.allocate_exact_size(header_size, Sense::hover());
            let cols = TableCols::from_rect(hrect);

            if let Some(col) = render_sort_headers(ui, hrect, &cols, session) {
                action = Some(PendingAction::ToggleSort(col));
            }

            if session.cached_children.is_empty() {
                ui.add_space(28.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("This folder is empty.")
                            .size(13.0)
                            .color(theme::TEXT_DISABLED),
                    );
                });
                ui.add_space(28.0);
                return;
            }

            let max_height = ui.available_height().max(120.0);
            ScrollArea::vertical()
                .id_salt(("explorer_scroll", session.current_dir))
                .max_height(max_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let count = session.cached_children.len();
                    for (idx, &child_id) in session.cached_children.iter().enumerate() {
                        let Some(node) = tree.node(child_id) else {
                            continue;
                        };
                        let share = if parent_total > 0 {
                            (node.total_size as f64 / parent_total as f64).clamp(0.0, 1.0) as f32
                        } else {
                            0.0
                        };
                        let selected = session.selected_node == Some(child_id);
                        let row_act = render_explorer_row(
                            ui,
                            tree,
                            child_id,
                            node,
                            share,
                            selected,
                            idx + 1 < count,
                        );
                        if row_act.is_some() {
                            action = row_act;
                        }
                    }
                });
        });

    action
}

fn render_sort_headers(
    ui: &mut Ui,
    hrect: egui::Rect,
    cols: &TableCols,
    session: &ScanSession,
) -> Option<SortColumn> {
    let mut clicked_col = None;

    let name_rect = egui::Rect::from_min_max(
        egui::pos2(cols.name_x - 4.0, hrect.top()),
        egui::pos2(cols.items_right - 72.0, hrect.bottom()),
    );
    let files_rect = egui::Rect::from_min_max(
        egui::pos2(cols.items_right - 68.0, hrect.top()),
        egui::pos2(cols.items_right + 4.0, hrect.bottom()),
    );
    let size_rect = egui::Rect::from_min_max(
        egui::pos2(cols.size_right - 84.0, hrect.top()),
        egui::pos2(hrect.right() - 8.0, hrect.bottom()),
    );

    let name_resp = ui.interact(name_rect, Id::unique("sort_name"), Sense::click());
    let files_resp = ui.interact(files_rect, Id::unique("sort_files"), Sense::click());
    let size_resp = ui.interact(size_rect, Id::unique("sort_size"), Sense::click());

    if name_resp.clicked() {
        clicked_col = Some(SortColumn::Name);
    } else if files_resp.clicked() {
        clicked_col = Some(SortColumn::Files);
    } else if size_resp.clicked() {
        clicked_col = Some(SortColumn::Size);
    }

    let hp = ui.painter();

    let name_label = if session.sort_col == SortColumn::Name {
        format!("NAME {}", session.sort_dir.glyph())
    } else {
        "NAME".to_owned()
    };
    let files_label = if session.sort_col == SortColumn::Files {
        format!("FILES {}", session.sort_dir.glyph())
    } else {
        "FILES".to_owned()
    };
    let size_label = if session.sort_col == SortColumn::Size {
        format!("SIZE {}", session.sort_dir.glyph())
    } else {
        "SIZE".to_owned()
    };

    hp.text(
        egui::pos2(cols.name_x, hrect.center().y),
        Align2::LEFT_CENTER,
        name_label,
        FontId::proportional(10.5),
        if name_resp.hovered() || session.sort_col == SortColumn::Name {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        },
    );
    hp.text(
        egui::pos2(cols.items_right, hrect.center().y),
        Align2::RIGHT_CENTER,
        files_label,
        FontId::proportional(10.5),
        if files_resp.hovered() || session.sort_col == SortColumn::Files {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        },
    );
    hp.text(
        egui::pos2(cols.share_right, hrect.center().y),
        Align2::RIGHT_CENTER,
        "SHARE",
        FontId::proportional(10.5),
        theme::TEXT_SECONDARY,
    );
    hp.text(
        egui::pos2(cols.size_right, hrect.center().y),
        Align2::RIGHT_CENTER,
        size_label,
        FontId::proportional(10.5),
        if size_resp.hovered() || session.sort_col == SortColumn::Size {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        },
    );
    hp.line_segment(
        [hrect.left_bottom(), hrect.right_bottom()],
        theme::hairline_stroke(),
    );

    clicked_col
}

fn render_explorer_row(
    ui: &mut Ui,
    tree: &ScanTree,
    child_id: NodeId,
    node: &crate::model::Node,
    share: f32,
    selected: bool,
    draw_divider: bool,
) -> Option<PendingAction> {
    let mut action = None;
    let row_size = Vec2::new(ui.available_width(), 38.0);
    let (rrect, resp) = ui.allocate_exact_size(row_size, Sense::click());
    let painter = ui.painter();
    let cols = TableCols::from_rect(rrect);

    if selected || resp.hovered() {
        painter.rect_filled(rrect, egui::CornerRadius::ZERO, theme::BG_ELEVATED);
    }
    if selected {
        let bar = egui::Rect::from_min_max(
            rrect.left_top() + Vec2::new(0.0, 6.0),
            egui::pos2(rrect.left() + 2.5, rrect.bottom() - 6.0),
        );
        painter.rect_filled(bar, theme::BAR_CORNER_RADIUS, theme::ACCENT);
    }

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

    let max_name_chars = ((cols.items_right - cols.name_x - 80.0) / 7.2).max(12.0) as usize;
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

    if draw_divider {
        painter.line_segment(
            [rrect.left_bottom(), rrect.right_bottom()],
            theme::hairline_stroke(),
        );
    }

    if resp.double_clicked() && node.is_dir {
        action = Some(PendingAction::NavigateDir(child_id));
    } else if resp.clicked() {
        action = Some(PendingAction::SelectNode(child_id));
    }

    resp.context_menu(|ui| {
        let full_path = tree.full_path(child_id);
        if node.is_dir && ui.button("Open Folder").clicked() {
            action = Some(PendingAction::OpenFolder(full_path.clone()));
            ui.close();
        }
        if ui.button("Reveal in Explorer").clicked() {
            action = Some(PendingAction::RevealInExplorer(full_path.clone()));
            ui.close();
        }
        if ui.button("Copy Path").clicked() {
            action = Some(PendingAction::CopyPath(full_path));
            ui.close();
        }
    });

    if resp.hovered() {
        let full = tree.full_path(child_id);
        resp.on_hover_text(full.to_string_lossy().into_owned());
    }

    action
}

fn render_largest_files_view(ui: &mut Ui, session: &ScanSession) -> Option<PendingAction> {
    let count = session.largest_files.len();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("LARGEST FILES")
                .size(11.0)
                .strong()
                .color(theme::TEXT_SECONDARY),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("Top {} files by size", format_count(count as u64)))
                    .size(11.5)
                    .color(theme::TEXT_DISABLED),
            );
        });
    });
    ui.add_space(6.0);

    render_flat_results_table(
        ui,
        session,
        &session.largest_files,
        "No files found in this scan.",
        "largest_files_scroll",
    )
}

fn render_search_view(ui: &mut Ui, session: &ScanSession, query: &str) -> Option<PendingAction> {
    let trimmed = query.trim();
    let count = session.cached_search_results.len();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("SEARCH RESULTS")
                .size(11.0)
                .strong()
                .color(theme::TEXT_SECONDARY),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = if trimmed.is_empty() {
                "Type in the search box (Ctrl+P)".to_owned()
            } else if count >= SEARCH_RESULTS_LIMIT {
                format!("Showing top {SEARCH_RESULTS_LIMIT} matches")
            } else {
                format!(
                    "{} {}",
                    format_count(count as u64),
                    if count == 1 { "match" } else { "matches" }
                )
            };
            ui.label(RichText::new(label).size(11.5).color(theme::TEXT_DISABLED));
        });
    });
    ui.add_space(6.0);

    if trimmed.is_empty() {
        Frame::new()
            .fill(theme::BG_SURFACE)
            .stroke(theme::hairline_stroke())
            .corner_radius(theme::CONTROL_CORNER_RADIUS)
            .inner_margin(Margin::same(28))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(
                            "Type a file name, folder name, or extension (e.g. .iso, .exe) to search.",
                        )
                        .size(13.0)
                        .color(theme::TEXT_SECONDARY),
                    );
                });
            });
        return None;
    }

    render_flat_results_table(
        ui,
        session,
        &session.cached_search_results,
        "No items match your search.",
        "search_results_scroll",
    )
}

fn render_flat_results_table(
    ui: &mut Ui,
    session: &ScanSession,
    ids: &[NodeId],
    empty_message: &str,
    scroll_salt: &str,
) -> Option<PendingAction> {
    let mut action = None;
    let tree = &session.tree;
    let root_total = tree.root().map_or(0, |r| r.total_size);

    Frame::new()
        .fill(theme::BG_SURFACE)
        .stroke(theme::hairline_stroke())
        .corner_radius(theme::CONTROL_CORNER_RADIUS)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            let header_size = Vec2::new(ui.available_width(), 30.0);
            let (hrect, _) = ui.allocate_exact_size(header_size, Sense::hover());
            let hp = ui.painter();
            let size_right = hrect.right() - 16.0;
            let share_right = size_right - 104.0;

            hp.text(
                egui::pos2(hrect.left() + 58.0, hrect.center().y),
                Align2::LEFT_CENTER,
                "NAME / LOCATION",
                FontId::proportional(10.5),
                theme::TEXT_SECONDARY,
            );
            hp.text(
                egui::pos2(share_right, hrect.center().y),
                Align2::RIGHT_CENTER,
                "SHARE",
                FontId::proportional(10.5),
                theme::TEXT_SECONDARY,
            );
            hp.text(
                egui::pos2(size_right, hrect.center().y),
                Align2::RIGHT_CENTER,
                "SIZE",
                FontId::proportional(10.5),
                theme::TEXT_SECONDARY,
            );
            hp.line_segment(
                [hrect.left_bottom(), hrect.right_bottom()],
                theme::hairline_stroke(),
            );

            if ids.is_empty() {
                ui.add_space(28.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(empty_message)
                            .size(13.0)
                            .color(theme::TEXT_DISABLED),
                    );
                });
                ui.add_space(28.0);
                return;
            }

            let max_height = ui.available_height().max(120.0);
            ScrollArea::vertical()
                .id_salt(scroll_salt)
                .max_height(max_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let total_rows = ids.len();
                    for (idx, &node_id) in ids.iter().enumerate() {
                        let Some(node) = tree.node(node_id) else {
                            continue;
                        };
                        let share = if root_total > 0 {
                            (node.total_size as f64 / root_total as f64).clamp(0.0, 1.0) as f32
                        } else {
                            0.0
                        };
                        let selected = session.selected_node == Some(node_id);

                        let row_size = Vec2::new(ui.available_width(), 46.0);
                        let (rrect, resp) = ui.allocate_exact_size(row_size, Sense::click());
                        let painter = ui.painter();

                        let size_right = rrect.right() - 16.0;
                        let share_right = size_right - 104.0;
                        let bar_right = share_right - 50.0;
                        let bar_left = bar_right - 72.0;
                        let tag_x = rrect.left() + 16.0;
                        let name_x = tag_x + 42.0;

                        if selected || resp.hovered() {
                            painter.rect_filled(
                                rrect,
                                egui::CornerRadius::ZERO,
                                theme::BG_ELEVATED,
                            );
                        }
                        if selected {
                            let bar = egui::Rect::from_min_max(
                                rrect.left_top() + Vec2::new(0.0, 8.0),
                                egui::pos2(rrect.left() + 2.5, rrect.bottom() - 8.0),
                            );
                            painter.rect_filled(bar, theme::BAR_CORNER_RADIUS, theme::ACCENT);
                        }

                        let tag = if node.is_dir { "DIR" } else { "FILE" };
                        let tag_color = if node.is_dir {
                            theme::ACCENT
                        } else {
                            theme::TEXT_DISABLED
                        };
                        painter.text(
                            egui::pos2(tag_x, rrect.top() + 16.0),
                            Align2::LEFT_CENTER,
                            tag,
                            FontId::monospace(10.0),
                            tag_color,
                        );

                        let max_name_chars = ((bar_left - name_x - 20.0) / 7.2).max(16.0) as usize;
                        painter.text(
                            egui::pos2(name_x, rrect.top() + 15.0),
                            Align2::LEFT_CENTER,
                            truncate_end(&node.name, max_name_chars),
                            FontId::proportional(13.0),
                            theme::TEXT_PRIMARY,
                        );

                        let parent_label = node
                            .parent
                            .map(|p| tree.full_path(p).to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let max_path_chars = ((bar_left - name_x - 20.0) / 6.6).max(20.0) as usize;
                        painter.text(
                            egui::pos2(name_x, rrect.top() + 32.0),
                            Align2::LEFT_CENTER,
                            truncate_middle(&parent_label, max_path_chars),
                            FontId::monospace(10.5),
                            theme::TEXT_DISABLED,
                        );

                        let bar_rect = egui::Rect::from_min_max(
                            egui::pos2(bar_left, rrect.center().y - 1.5),
                            egui::pos2(bar_right, rrect.center().y + 1.5),
                        );
                        draw_capacity_bar(painter, bar_rect, share);

                        painter.text(
                            egui::pos2(share_right, rrect.center().y),
                            Align2::RIGHT_CENTER,
                            format!("{:.1}%", share * 100.0),
                            FontId::monospace(11.5),
                            theme::TEXT_SECONDARY,
                        );
                        painter.text(
                            egui::pos2(size_right, rrect.center().y),
                            Align2::RIGHT_CENTER,
                            format_bytes(node.total_size),
                            FontId::monospace(12.0),
                            theme::TEXT_PRIMARY,
                        );

                        if idx + 1 < total_rows {
                            painter.line_segment(
                                [rrect.left_bottom(), rrect.right_bottom()],
                                theme::hairline_stroke(),
                            );
                        }

                        if resp.double_clicked() {
                            if node.is_dir {
                                action = Some(PendingAction::NavigateDir(node_id));
                            } else {
                                action = Some(PendingAction::ShowInExplorer(node_id));
                            }
                        } else if resp.clicked() {
                            action = Some(PendingAction::SelectNode(node_id));
                        }

                        resp.context_menu(|ui| {
                            let full_path = tree.full_path(node_id);
                            if node.is_dir && ui.button("Open Folder").clicked() {
                                action = Some(PendingAction::OpenFolder(full_path.clone()));
                                ui.close();
                            }
                            if !node.is_dir && ui.button("Show in Explorer View").clicked() {
                                action = Some(PendingAction::ShowInExplorer(node_id));
                                ui.close();
                            }
                            if ui.button("Reveal in Explorer").clicked() {
                                action = Some(PendingAction::RevealInExplorer(full_path.clone()));
                                ui.close();
                            }
                            if ui.button("Copy Path").clicked() {
                                action = Some(PendingAction::CopyPath(full_path));
                                ui.close();
                            }
                        });

                        if resp.hovered() {
                            let full = tree.full_path(node_id);
                            resp.on_hover_text(full.to_string_lossy().into_owned());
                        }
                    }
                });
        });

    action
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
