use std::{
    cmp::Ordering,
    path::PathBuf,
    time::{Duration, Instant},
};

use eframe::CreationContext;
use egui::{
    pos2, vec2, Align, Align2, CentralPanel, Color32, CornerRadius, CursorIcon, FontId, Frame, Id,
    Key, Layout, Margin, Modifiers, Panel, Rect, ResizeDirection, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, TextEdit, Ui, UiBuilder, ViewportCommand,
};

use crate::{
    drives::{self, format_bytes, DriveInfo},
    icons,
    model::{NodeId, ScanTree},
    scanner::{self, ScanEvent, ScanHandle},
    shell, theme,
    treemap::{self, TreemapCache},
    window_fx::{self, BackdropKind},
};

const SCAN_REPAINT_INTERVAL: Duration = Duration::from_millis(50);
const TOAST_DURATION: Duration = Duration::from_secs(4);
const LARGEST_FILES_LIMIT: usize = 200;
const SEARCH_RESULTS_LIMIT: usize = 200;
const RESIZE_MARGIN: f32 = 5.0;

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
    SelectDrive(String),
    StartScan(PathBuf),
    NavigateDir(NodeId),
    NavigateUp,
    ToggleSort(SortColumn),
    SelectNode(NodeId),
    ShowInExplorer(NodeId),
    OpenFolder(PathBuf),
    RevealInExplorer(PathBuf),
    CopyPath(PathBuf),
    SwitchView(ActiveView),
    RefreshDrives,
}

pub struct KivoApp {
    drives: Vec<DriveInfo>,
    selected_drive: Option<String>,
    scan_state: ScanState,
    scan_generation: u64,
    active_view: ActiveView,
    sidebar_collapsed: bool,
    search_query: String,
    search_focus_requested: bool,
    status_toast: Option<(String, Instant)>,
    window_effects_applied: bool,
    backdrop: BackdropKind,
    font_report: theme::FontReport,
}

impl KivoApp {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        let font_report = theme::apply_theme(&cc.egui_ctx);

        let mut app = Self {
            drives: Vec::new(),
            selected_drive: None,
            scan_state: ScanState::Idle,
            scan_generation: 0,
            active_view: ActiveView::Explorer,
            sidebar_collapsed: false,
            search_query: String::new(),
            search_focus_requested: false,
            status_toast: None,
            window_effects_applied: false,
            backdrop: BackdropKind::Solid,
            font_report,
        };
        app.refresh_drives();
        app
    }

    pub fn refresh_drives(&mut self) {
        let previous = self.selected_drive.clone();
        self.drives = drives::list_drives();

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

        if let Some((_, created_at)) = &self.status_toast {
            let elapsed = created_at.elapsed();
            if elapsed >= TOAST_DURATION {
                self.status_toast = None;
            } else if !self.is_scanning() {
                ctx.request_repaint_after(TOAST_DURATION - elapsed);
            }
        }

        if self.is_scanning() {
            ctx.request_repaint_after(SCAN_REPAINT_INTERVAL);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::B)) {
            self.sidebar_collapsed = !self.sidebar_collapsed;
            return;
        }

        if !self.has_scan() {
            return;
        }

        let search_id = Self::search_widget_id();
        let search_has_focus = ctx.memory(|m| m.has_focus(search_id));

        if ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::P) || i.consume_key(Modifiers::COMMAND, Key::F)
        }) {
            self.active_view = ActiveView::Search;
            self.search_focus_requested = true;
            return;
        }

        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            && (search_has_focus || self.active_view == ActiveView::Search)
        {
            self.search_query.clear();
            self.active_view = ActiveView::Explorer;
            ctx.memory_mut(|m| m.surrender_focus(search_id));
            return;
        }

        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::E)) {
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

        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::C)) {
            let target_path = match &self.scan_state {
                ScanState::Finished(session) => {
                    session.selected_node.map(|id| session.tree.full_path(id))
                }
                _ => None,
            };
            if let Some(path) = target_path {
                self.apply_action(ctx, PendingAction::CopyPath(path));
            }
            return;
        }

        if matches!(
            self.active_view,
            ActiveView::Explorer | ActiveView::LargestFiles | ActiveView::Search
        ) {
            let step = if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
                1isize
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
                -1isize
            } else {
                0isize
            };

            if step != 0 {
                if let ScanState::Finished(session) = &mut self.scan_state {
                    let list = match self.active_view {
                        ActiveView::Explorer => &session.cached_children,
                        ActiveView::LargestFiles => &session.largest_files,
                        ActiveView::Search => {
                            session.ensure_search_cache(&self.search_query);
                            &session.cached_search_results
                        }
                        ActiveView::Treemap => &session.cached_children,
                    };
                    if !list.is_empty() {
                        let next_idx = match session
                            .selected_node
                            .and_then(|sel| list.iter().position(|&id| id == sel))
                        {
                            Some(cur) => {
                                (cur as isize + step).clamp(0, list.len() as isize - 1) as usize
                            }
                            None => {
                                if step > 0 {
                                    0
                                } else {
                                    list.len() - 1
                                }
                            }
                        };
                        session.selected_node = Some(list[next_idx]);
                    }
                }
                return;
            }
        }

        if matches!(self.active_view, ActiveView::Explorer | ActiveView::Treemap)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace))
        {
            self.apply_action(ctx, PendingAction::NavigateUp);
            return;
        }

        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            let enter_action = match &self.scan_state {
                ScanState::Finished(session) => session.selected_node.and_then(|id| {
                    let node = session.tree.node(id)?;
                    if node.is_dir {
                        Some(PendingAction::NavigateDir(id))
                    } else if matches!(
                        self.active_view,
                        ActiveView::LargestFiles | ActiveView::Search
                    ) {
                        Some(PendingAction::ShowInExplorer(id))
                    } else {
                        None
                    }
                }),
                _ => None,
            };
            if let Some(act) = enter_action {
                self.apply_action(ctx, act);
            }
        }
    }

    fn apply_action(&mut self, ctx: &egui::Context, action: PendingAction) {
        match action {
            PendingAction::SelectDrive(root) => {
                self.selected_drive = Some(root);
            }
            PendingAction::StartScan(path) => {
                let root_str = path.to_string_lossy().into_owned();
                if self.drives.iter().any(|d| d.root == root_str) {
                    self.selected_drive = Some(root_str);
                }
                self.start_scan(path);
            }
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
            PendingAction::RefreshDrives => {
                self.refresh_drives();
                self.set_toast("Drives refreshed");
            }
        }
    }

    fn render_top_bar(&mut self, ui: &mut Ui) {
        let translucent = self.backdrop.is_translucent();
        let scanning = self.is_scanning();
        let has_scan = self.has_scan();
        let can_scan = !scanning && self.selected_drive.is_some();
        let is_maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        let mut pending: Option<PendingAction> = None;

        let resp = Panel::top("top_bar")
            .exact_size(theme::TOP_BAR_HEIGHT)
            .frame(Frame::new().fill(theme::bar_fill(translucent)))
            .show(ui, |ui| {
                let bar_rect = ui.max_rect();

                // Background drag / double-click maximize sensor placed underneath controls.
                let drag_resp = ui.interact(
                    bar_rect,
                    Id::unique("titlebar_drag"),
                    Sense::click_and_drag(),
                );
                if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if drag_resp.double_clicked() {
                    ui.ctx()
                        .send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                }

                // Right-side native window caption buttons (40x38 each).
                let cap_w = 40.0;
                let cap_total_w = cap_w * 3.0;
                let cap_rect = Rect::from_min_max(
                    pos2(bar_rect.right() - cap_total_w, bar_rect.top()),
                    bar_rect.right_bottom(),
                );
                render_caption_buttons(ui, cap_rect, is_maximized);

                // Left-side sidebar toggle + KIVO mark + wordmark.
                let mut left_x = bar_rect.left() + 8.0;
                let toggle_rect = Rect::from_center_size(
                    pos2(left_x + 13.0, bar_rect.center().y),
                    vec2(26.0, 26.0),
                );
                let toggle_resp =
                    ui.interact(toggle_rect, Id::unique("sidebar_toggle"), Sense::click());
                if toggle_resp.hovered() {
                    ui.painter().rect_filled(
                        toggle_rect,
                        theme::CONTROL_CORNER_RADIUS,
                        theme::BG_HOVER,
                    );
                }
                icons::draw_sidebar_toggle(
                    ui.painter(),
                    toggle_rect.center(),
                    13.5,
                    if self.sidebar_collapsed {
                        theme::ACCENT_TEXT
                    } else {
                        theme::TEXT_SECONDARY
                    },
                );
                if toggle_resp.clicked() {
                    self.sidebar_collapsed = !self.sidebar_collapsed;
                }
                toggle_resp.on_hover_text(if self.sidebar_collapsed {
                    "Expand sidebar (Ctrl+B)"
                } else {
                    "Collapse sidebar (Ctrl+B)"
                });
                left_x += 34.0;

                icons::draw_kivo_mark(
                    ui.painter(),
                    pos2(left_x + 7.0, bar_rect.center().y),
                    13.0,
                    theme::ACCENT,
                );
                left_x += 20.0;
                ui.painter().text(
                    pos2(left_x, bar_rect.center().y),
                    Align2::LEFT_CENTER,
                    "KIVO",
                    FontId::proportional(12.5),
                    theme::TEXT_PRIMARY,
                );
                left_x += 44.0;

                // Right action cluster (left of caption buttons).
                let mut right_x = cap_rect.left() - 10.0;
                // Subtle hairline divider before caption buttons.
                ui.painter().line_segment(
                    [
                        pos2(cap_rect.left() - 1.0, bar_rect.center().y - 8.0),
                        pos2(cap_rect.left() - 1.0, bar_rect.center().y + 8.0),
                    ],
                    theme::hairline_stroke(),
                );

                // Folder picker button.
                let folder_w = 68.0;
                let folder_rect = Rect::from_min_max(
                    pos2(right_x - folder_w, bar_rect.center().y - 12.0),
                    pos2(right_x, bar_rect.center().y + 12.0),
                );
                if render_toolbar_button(
                    ui,
                    folder_rect,
                    Id::unique("tb_folder"),
                    "Folder",
                    !scanning,
                    false,
                    |p, c, col| icons::draw_folder(p, c, 12.0, col),
                ) {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        pending = Some(PendingAction::StartScan(folder));
                    }
                }
                right_x = folder_rect.left() - 6.0;

                // Scan button.
                let scan_w = 58.0;
                let scan_rect = Rect::from_min_max(
                    pos2(right_x - scan_w, bar_rect.center().y - 12.0),
                    pos2(right_x, bar_rect.center().y + 12.0),
                );
                if render_toolbar_button(
                    ui,
                    scan_rect,
                    Id::unique("tb_scan"),
                    "Scan",
                    can_scan,
                    can_scan,
                    |p, c, col| icons::draw_scan_play(p, c, 11.5, col),
                ) {
                    if let Some(root) = self.selected_drive.clone() {
                        pending = Some(PendingAction::StartScan(PathBuf::from(root)));
                    }
                }
                right_x = scan_rect.left() - 8.0;

                // Compact recessed search pill.
                let search_w = 176.0_f32.min((right_x - left_x - 160.0).max(110.0));
                let search_rect = Rect::from_min_max(
                    pos2(right_x - search_w, bar_rect.center().y - 12.0),
                    pos2(right_x, bar_rect.center().y + 12.0),
                );
                self.render_search_pill(ui, search_rect, has_scan);
                right_x = search_rect.left() - 8.0;

                // Compact Up arrow button + recessed address/breadcrumb capsule.
                let can_up = matches!(
                    &self.scan_state,
                    ScanState::Finished(s) if s.current_dir != s.tree.root_id
                );
                let up_rect = Rect::from_min_max(
                    pos2(left_x, bar_rect.center().y - 12.0),
                    pos2(left_x + 24.0, bar_rect.center().y + 12.0),
                );
                let up_resp = ui.interact(
                    up_rect,
                    Id::unique("tb_up"),
                    if can_up {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                if can_up && up_resp.hovered() {
                    ui.painter().rect_filled(
                        up_rect,
                        theme::CONTROL_CORNER_RADIUS,
                        theme::BG_HOVER,
                    );
                }
                icons::draw_up_arrow(
                    ui.painter(),
                    up_rect.center(),
                    11.5,
                    if can_up {
                        theme::TEXT_PRIMARY
                    } else {
                        theme::TEXT_DISABLED
                    },
                );
                if can_up && up_resp.clicked() {
                    pending = Some(PendingAction::NavigateUp);
                }
                left_x = up_rect.right() + 6.0;

                if right_x > left_x + 80.0 {
                    let addr_rect = Rect::from_min_max(
                        pos2(left_x, bar_rect.center().y - 12.0),
                        pos2(right_x, bar_rect.center().y + 12.0),
                    );
                    if let Some(act) = self.render_address_bar(ui, addr_rect) {
                        pending = Some(act);
                    }
                }
            });

        let rect = resp.response.rect;
        ui.painter().line_segment(
            [
                pos2(rect.left(), rect.bottom() - 0.5),
                pos2(rect.right(), rect.bottom() - 0.5),
            ],
            theme::hairline_stroke(),
        );

        if let Some(act) = pending {
            let ctx = ui.ctx().clone();
            self.apply_action(&ctx, act);
        }
    }

    fn render_search_pill(&mut self, ui: &mut Ui, rect: Rect, has_scan: bool) {
        let painter = ui.painter();
        painter.rect(
            rect,
            theme::CONTROL_CORNER_RADIUS,
            theme::BG_RECESSED,
            theme::recessed_stroke(),
            StrokeKind::Inside,
        );
        icons::draw_search(
            painter,
            pos2(rect.left() + 13.0, rect.center().y),
            11.5,
            theme::TEXT_DISABLED,
        );

        if !has_scan {
            painter.text(
                pos2(rect.left() + 25.0, rect.center().y),
                Align2::LEFT_CENTER,
                "Search",
                FontId::proportional(12.0),
                theme::TEXT_DISABLED,
            );
            painter.text(
                pos2(rect.right() - 8.0, rect.center().y),
                Align2::RIGHT_CENTER,
                "Ctrl+P",
                FontId::monospace(10.5),
                theme::TEXT_DISABLED,
            );
            return;
        }

        let inner = Rect::from_min_max(
            pos2(rect.left() + 23.0, rect.top() + 2.0),
            pos2(rect.right() - 6.0, rect.bottom() - 2.0),
        );
        let search_id = Self::search_widget_id();
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                let edit_w = if self.search_query.is_empty() {
                    inner.width()
                } else {
                    (inner.width() - 18.0).max(32.0)
                };
                let edit = TextEdit::singleline(&mut self.search_query)
                    .id(search_id)
                    .frame(Frame::NONE)
                    .desired_width(edit_w)
                    .align(Align2::LEFT_CENTER)
                    .hint_text(RichText::new("Search… (Ctrl+P)").color(theme::TEXT_DISABLED))
                    .text_color(theme::TEXT_PRIMARY)
                    .font(FontId::proportional(12.0));

                let resp = ui.add(edit);
                if self.search_focus_requested {
                    resp.request_focus();
                    self.search_focus_requested = false;
                }
                if resp.changed() && !self.search_query.trim().is_empty() {
                    self.active_view = ActiveView::Search;
                }
                if !self.search_query.is_empty() {
                    let clr = ui.add(
                        egui::Button::new(
                            RichText::new("×").size(12.5).color(theme::TEXT_SECONDARY),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .min_size(vec2(16.0, 16.0)),
                    );
                    if clr.clicked() {
                        self.search_query.clear();
                        if self.active_view == ActiveView::Search {
                            self.active_view = ActiveView::Explorer;
                        }
                    }
                }
            },
        );
    }

    fn render_address_bar(&self, ui: &mut Ui, rect: Rect) -> Option<PendingAction> {
        let mut action = None;
        let painter = ui.painter();
        painter.rect(
            rect,
            theme::CONTROL_CORNER_RADIUS,
            theme::BG_RECESSED,
            theme::recessed_stroke(),
            StrokeKind::Inside,
        );

        let inner = rect.shrink2(vec2(8.0, 0.0));
        match &self.scan_state {
            ScanState::Idle | ScanState::Cancelled { .. } => {
                icons::draw_drive(
                    painter,
                    pos2(inner.left() + 7.0, inner.center().y),
                    12.0,
                    theme::TEXT_SECONDARY,
                );
                painter.text(
                    pos2(inner.left() + 20.0, inner.center().y),
                    Align2::LEFT_CENTER,
                    "This PC",
                    FontId::proportional(12.0),
                    theme::TEXT_SECONDARY,
                );
            }
            ScanState::Scanning(active) => {
                let text = format!(
                    "Scanning {}",
                    truncate_middle(&active.root_path.to_string_lossy(), 48)
                );
                painter.text(
                    pos2(inner.left() + 2.0, inner.center().y),
                    Align2::LEFT_CENTER,
                    text,
                    FontId::monospace(11.5),
                    theme::ACCENT_TEXT,
                );
            }
            ScanState::Finished(session) => {
                let chain = session.tree.ancestors(session.current_dir);
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(inner)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ScrollArea::horizontal()
                            .id_salt("addr_breadcrumbs")
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    for (idx, &ancestor_id) in chain.iter().enumerate() {
                                        if idx > 0 {
                                            ui.label(
                                                RichText::new("›")
                                                    .size(12.0)
                                                    .color(theme::TEXT_DISABLED),
                                            );
                                        }
                                        let Some(node) = session.tree.node(ancestor_id) else {
                                            continue;
                                        };
                                        let is_current = ancestor_id == session.current_dir;
                                        let btn = ui.add(
                                            egui::Button::new(
                                                RichText::new(&node.name)
                                                    .font(FontId::monospace(11.5))
                                                    .color(if is_current {
                                                        theme::TEXT_PRIMARY
                                                    } else {
                                                        theme::TEXT_SECONDARY
                                                    }),
                                            )
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(theme::CONTROL_CORNER_RADIUS),
                                        );
                                        if btn.clicked() && !is_current {
                                            action = Some(PendingAction::NavigateDir(ancestor_id));
                                        }
                                    }
                                });
                            });
                    },
                );
            }
        }

        action
    }

    fn render_status_bar(&self, ui: &mut Ui) {
        let translucent = self.backdrop.is_translucent();
        let left_text = if let Some((toast, _)) = &self.status_toast {
            toast.clone()
        } else {
            match &self.scan_state {
                ScanState::Idle => {
                    let count = self.drives.len();
                    format!(
                        "{count} {} · Read-only",
                        if count == 1 { "drive" } else { "drives" }
                    )
                }
                ScanState::Scanning(active) => {
                    if active.cancelling {
                        "Cancelling scan…".to_owned()
                    } else {
                        format!(
                            "Scanning · {} files · {}",
                            format_count(active.files),
                            format_bytes(active.bytes)
                        )
                    }
                }
                ScanState::Cancelled { .. } => "Scan cancelled".to_owned(),
                ScanState::Finished(session) => {
                    let total = session.tree.root().map_or(0, |r| r.total_size);
                    format!(
                        "{} · {} files · {} · {} denied",
                        format_bytes(total),
                        format_count(session.tree.root().map_or(0, |r| r.file_count)),
                        format_duration(session.tree.elapsed),
                        format_count(session.tree.access_denied),
                    )
                }
            }
        };

        let left_color = if self.status_toast.is_some() {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        };

        let resp = Panel::bottom("status_bar")
            .exact_size(theme::STATUS_BAR_HEIGHT)
            .frame(
                Frame::new()
                    .fill(theme::bar_fill(translucent))
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new(left_text).size(11.0).color(left_color));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let right = if self.has_scan() {
                            "Ctrl+B Sidebar · Ctrl+P Search · Backspace Up"
                        } else {
                            "Ctrl+B Sidebar · Read-only"
                        };
                        let hint_resp =
                            ui.label(RichText::new(right).size(11.0).color(theme::TEXT_DISABLED));
                        hint_resp.on_hover_text(format!(
                            "UI font: {}\nMono font: {}\nBackdrop: {}",
                            self.font_report.proportional,
                            self.font_report.monospace,
                            self.backdrop.label()
                        ));
                    });
                });
            });

        let rect = resp.response.rect;
        ui.painter().line_segment(
            [
                pos2(rect.left(), rect.top() + 0.5),
                pos2(rect.right(), rect.top() + 0.5),
            ],
            theme::hairline_stroke(),
        );
    }

    fn render_sidebar(&mut self, ui: &mut Ui) {
        let translucent = self.backdrop.is_translucent();
        let collapsed = self.sidebar_collapsed;
        let width = if collapsed {
            theme::SIDEBAR_COLLAPSED_WIDTH
        } else {
            theme::SIDEBAR_EXPANDED_WIDTH
        };
        let has_scan = self.has_scan();
        let active_view = self.active_view;
        let mut pending: Option<PendingAction> = None;

        let resp = Panel::left("sidebar")
            .exact_size(width)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(theme::sidebar_fill(translucent))
                    .inner_margin(Margin::symmetric(if collapsed { 6 } else { 8 }, 10)),
            )
            .show(ui, |ui| {
                if !collapsed {
                    ui.label(
                        RichText::new("  VIEWS")
                            .size(10.5)
                            .strong()
                            .color(theme::TEXT_DISABLED),
                    );
                    ui.add_space(2.0);
                }

                for (view, label) in [
                    (ActiveView::Explorer, "Explorer"),
                    (ActiveView::Treemap, "Treemap"),
                    (ActiveView::LargestFiles, "Largest Files"),
                ] {
                    if render_sidebar_view_item(
                        ui,
                        view,
                        label,
                        active_view == view,
                        has_scan,
                        collapsed,
                    ) {
                        pending = Some(PendingAction::SwitchView(view));
                    }
                }

                ui.add_space(10.0);
                let div_y = ui.cursor().top();
                ui.painter().line_segment(
                    [
                        pos2(ui.max_rect().left() + 4.0, div_y),
                        pos2(ui.max_rect().right() - 4.0, div_y),
                    ],
                    theme::hairline_stroke(),
                );
                ui.add_space(10.0);

                if !collapsed {
                    ui.label(
                        RichText::new("  DRIVES")
                            .size(10.5)
                            .strong()
                            .color(theme::TEXT_DISABLED),
                    );
                    ui.add_space(2.0);
                }

                ScrollArea::vertical()
                    .id_salt("drives_rail")
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for drive in &self.drives {
                            let is_selected =
                                self.selected_drive.as_deref() == Some(drive.root.as_str());
                            let (clicked, dbl_clicked) =
                                render_sidebar_drive_item(ui, drive, is_selected, collapsed);
                            if dbl_clicked && !self.is_scanning() {
                                pending =
                                    Some(PendingAction::StartScan(PathBuf::from(&drive.root)));
                            } else if clicked {
                                self.selected_drive = Some(drive.root.clone());
                            }
                        }
                    });

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    let row_size = vec2(ui.available_width(), 28.0);
                    let (rrect, rresp) = ui.allocate_exact_size(row_size, Sense::click());
                    if rresp.hovered() {
                        ui.painter().rect_filled(
                            rrect,
                            theme::CONTROL_CORNER_RADIUS,
                            theme::BG_HOVER,
                        );
                    }
                    let icon_center = if collapsed {
                        rrect.center()
                    } else {
                        pos2(rrect.left() + 15.0, rrect.center().y)
                    };
                    icons::draw_refresh(
                        ui.painter(),
                        icon_center,
                        12.5,
                        if rresp.hovered() {
                            theme::TEXT_PRIMARY
                        } else {
                            theme::TEXT_SECONDARY
                        },
                    );
                    if !collapsed {
                        ui.painter().text(
                            pos2(rrect.left() + 30.0, rrect.center().y),
                            Align2::LEFT_CENTER,
                            "Refresh Drives",
                            FontId::proportional(12.0),
                            if rresp.hovered() {
                                theme::TEXT_PRIMARY
                            } else {
                                theme::TEXT_SECONDARY
                            },
                        );
                    } else {
                        rresp.clone().on_hover_text("Refresh Drives");
                    }
                    if rresp.clicked() {
                        pending = Some(PendingAction::RefreshDrives);
                    }
                });
            });

        let rect = resp.response.rect;
        ui.painter().line_segment(
            [
                pos2(rect.right() - 0.5, rect.top()),
                pos2(rect.right() - 0.5, rect.bottom()),
            ],
            theme::hairline_stroke(),
        );

        if let Some(act) = pending {
            let ctx = ui.ctx().clone();
            self.apply_action(&ctx, act);
        }
    }

    fn render_main_canvas(&mut self, ui: &mut Ui) {
        let translucent = self.backdrop.is_translucent();
        let mut pending: Option<PendingAction> = None;

        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::window_fill(translucent))
                    .inner_margin(Margin::symmetric(14, 12)),
            )
            .show(ui, |ui| match &mut self.scan_state {
                ScanState::Idle => {
                    pending =
                        render_this_pc_view(ui, &self.drives, self.selected_drive.as_deref(), None);
                }
                ScanState::Cancelled { root_path } => {
                    let note = format!("Scan cancelled for {}", root_path.to_string_lossy());
                    pending = render_this_pc_view(
                        ui,
                        &self.drives,
                        self.selected_drive.as_deref(),
                        Some(&note),
                    );
                }
                ScanState::Scanning(active) => {
                    let elapsed = active.started_at.elapsed();
                    if render_scanning_view(ui, active, elapsed) {
                        active.handle.cancel();
                        active.cancelling = true;
                    }
                }
                ScanState::Finished(session) => match self.active_view {
                    ActiveView::Explorer => {
                        pending = render_explorer_view(ui, session);
                    }
                    ActiveView::Treemap => {
                        pending = render_treemap_view(ui, session);
                    }
                    ActiveView::LargestFiles => {
                        pending = render_largest_files_view(ui, session);
                    }
                    ActiveView::Search => {
                        session.ensure_search_cache(&self.search_query);
                        pending = render_search_view(ui, session, &self.search_query);
                    }
                },
            });

        if let Some(act) = pending {
            let ctx = ui.ctx().clone();
            self.apply_action(&ctx, act);
        }
    }

    fn handle_frameless_resize(&self, ctx: &egui::Context) {
        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if is_maximized {
            return;
        }
        let rect = ctx.content_rect();
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
            return;
        };

        let left = (pos.x - rect.left()) <= RESIZE_MARGIN;
        let right = (rect.right() - pos.x) <= RESIZE_MARGIN;
        let top = (pos.y - rect.top()) <= RESIZE_MARGIN;
        let bottom = (rect.bottom() - pos.y) <= RESIZE_MARGIN;

        let dir = match (left, right, top, bottom) {
            (true, false, true, false) => {
                Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe))
            }
            (false, true, true, false) => {
                Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw))
            }
            (true, false, false, true) => {
                Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw))
            }
            (false, true, false, true) => {
                Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe))
            }
            (true, false, false, false) => {
                Some((ResizeDirection::West, CursorIcon::ResizeHorizontal))
            }
            (false, true, false, false) => {
                Some((ResizeDirection::East, CursorIcon::ResizeHorizontal))
            }
            (false, false, true, false) => {
                Some((ResizeDirection::North, CursorIcon::ResizeVertical))
            }
            (false, false, false, true) => {
                Some((ResizeDirection::South, CursorIcon::ResizeVertical))
            }
            _ => None,
        };

        if let Some((resize_dir, cursor)) = dir {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(resize_dir));
            }
        }
    }
}

impl eframe::App for KivoApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.backdrop.is_translucent() {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            let c = theme::BG_WINDOW_SOLID;
            [
                c.r() as f32 / 255.0,
                c.g() as f32 / 255.0,
                c.b() as f32 / 255.0,
                1.0,
            ]
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.window_effects_applied {
            let report = window_fx::apply_native_window_effects();
            if report.hwnd_found {
                self.window_effects_applied = true;
                self.backdrop = report.backdrop;
            }
        }

        self.handle_frameless_resize(ui.ctx());
        self.poll_scan_events(ui.ctx());
        self.handle_shortcuts(ui.ctx());
        self.render_top_bar(ui);
        self.render_status_bar(ui);
        self.render_sidebar(ui);
        self.render_main_canvas(ui);
    }
}

fn render_caption_buttons(ui: &mut Ui, cap_rect: Rect, is_maximized: bool) {
    let w = cap_rect.width() / 3.0;
    let min_rect = Rect::from_min_size(cap_rect.left_top(), vec2(w, cap_rect.height()));
    let max_rect = Rect::from_min_size(
        pos2(cap_rect.left() + w, cap_rect.top()),
        vec2(w, cap_rect.height()),
    );
    let close_rect = Rect::from_min_size(
        pos2(cap_rect.left() + w * 2.0, cap_rect.top()),
        vec2(w, cap_rect.height()),
    );

    let min_resp = ui.interact(min_rect, Id::unique("cap_min"), Sense::click());
    let max_resp = ui.interact(max_rect, Id::unique("cap_max"), Sense::click());
    let close_resp = ui.interact(close_rect, Id::unique("cap_close"), Sense::click());

    let p = ui.painter();
    if min_resp.hovered() {
        p.rect_filled(min_rect, CornerRadius::ZERO, theme::BG_HOVER);
    }
    if max_resp.hovered() {
        p.rect_filled(max_rect, CornerRadius::ZERO, theme::BG_HOVER);
    }
    if close_resp.hovered() {
        p.rect_filled(close_rect, CornerRadius::ZERO, theme::WIN_CLOSE_HOVER);
    }

    icons::draw_win_min(p, min_rect.center(), theme::TEXT_SECONDARY);
    if is_maximized {
        icons::draw_win_restore(p, max_rect.center(), theme::TEXT_SECONDARY);
    } else {
        icons::draw_win_max(p, max_rect.center(), theme::TEXT_SECONDARY);
    }
    icons::draw_win_close(
        p,
        close_rect.center(),
        if close_resp.hovered() {
            Color32::WHITE
        } else {
            theme::TEXT_SECONDARY
        },
    );

    if min_resp.clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
    }
    if max_resp.clicked() {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
    }
    if close_resp.clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
    }
}

fn render_toolbar_button(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    label: &str,
    enabled: bool,
    accent: bool,
    draw_icon: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> bool {
    let resp = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if accent && enabled {
        if resp.hovered() {
            Color32::from_rgb(0x5B, 0xA4, 0xFF)
        } else {
            theme::ACCENT
        }
    } else if enabled && resp.hovered() {
        theme::BG_HOVER
    } else {
        theme::BG_RECESSED
    };
    let stroke = if accent && enabled {
        Stroke::new(1.0, theme::ACCENT)
    } else {
        theme::recessed_stroke()
    };
    let fg = if !enabled {
        theme::TEXT_DISABLED
    } else if accent {
        Color32::WHITE
    } else {
        theme::TEXT_PRIMARY
    };

    let p = ui.painter();
    p.rect(
        rect,
        theme::CONTROL_CORNER_RADIUS,
        fill,
        stroke,
        StrokeKind::Inside,
    );
    draw_icon(p, pos2(rect.left() + 13.0, rect.center().y), fg);
    p.text(
        pos2(rect.left() + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        fg,
    );
    enabled && resp.clicked()
}

fn render_sidebar_view_item(
    ui: &mut Ui,
    view: ActiveView,
    label: &str,
    active: bool,
    enabled: bool,
    collapsed: bool,
) -> bool {
    let size = vec2(ui.available_width(), 28.0);
    let (rect, resp) = ui.allocate_exact_size(
        size,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let is_active = active && enabled;
    let p = ui.painter();

    if is_active {
        p.rect_filled(rect, theme::CONTROL_CORNER_RADIUS, theme::BG_SELECTED);
        let bar = Rect::from_min_max(
            pos2(rect.left(), rect.top() + 6.0),
            pos2(rect.left() + 2.0, rect.bottom() - 6.0),
        );
        p.rect_filled(bar, theme::BAR_CORNER_RADIUS, theme::ACCENT);
    } else if enabled && resp.hovered() {
        p.rect_filled(rect, theme::CONTROL_CORNER_RADIUS, theme::BG_HOVER);
    }

    let icon_color = if !enabled {
        theme::TEXT_DISABLED
    } else if is_active {
        theme::ACCENT_TEXT
    } else {
        theme::TEXT_SECONDARY
    };
    let text_color = if !enabled {
        theme::TEXT_DISABLED
    } else if is_active {
        theme::TEXT_PRIMARY
    } else {
        theme::TEXT_SECONDARY
    };

    let icon_center = if collapsed {
        rect.center()
    } else {
        pos2(rect.left() + 15.0, rect.center().y)
    };
    match view {
        ActiveView::Explorer => icons::draw_explorer(p, icon_center, 12.5, icon_color),
        ActiveView::Treemap => icons::draw_treemap(p, icon_center, 12.5, icon_color),
        ActiveView::LargestFiles => icons::draw_largest(p, icon_center, 12.5, icon_color),
        ActiveView::Search => icons::draw_search(p, icon_center, 12.5, icon_color),
    }

    if collapsed {
        resp.clone().on_hover_text(label);
    } else {
        p.text(
            pos2(rect.left() + 30.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.5),
            text_color,
        );
    }

    enabled && resp.clicked()
}

fn render_sidebar_drive_item(
    ui: &mut Ui,
    drive: &DriveInfo,
    selected: bool,
    collapsed: bool,
) -> (bool, bool) {
    let height = if collapsed { 32.0 } else { 40.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let p = ui.painter();

    if selected {
        p.rect_filled(rect, theme::CONTROL_CORNER_RADIUS, theme::BG_SELECTED);
        let bar = Rect::from_min_max(
            pos2(rect.left(), rect.top() + 7.0),
            pos2(rect.left() + 2.0, rect.bottom() - 7.0),
        );
        p.rect_filled(bar, theme::BAR_CORNER_RADIUS, theme::ACCENT);
    } else if resp.hovered() {
        p.rect_filled(rect, theme::CONTROL_CORNER_RADIUS, theme::BG_HOVER);
    }

    let pct = (drive.usage_ratio * 100.0).round() as u32;
    let icon_color = if selected {
        theme::ACCENT_TEXT
    } else {
        theme::TEXT_SECONDARY
    };

    if collapsed {
        icons::draw_drive(p, rect.center(), 13.0, icon_color);
        resp.clone().on_hover_text(format!(
            "{}  ({pct}% used · {} free)",
            drive.root,
            format_bytes(drive.free_bytes)
        ));
    } else {
        icons::draw_drive(
            p,
            pos2(rect.left() + 15.0, rect.top() + 14.0),
            12.5,
            icon_color,
        );
        p.text(
            pos2(rect.left() + 30.0, rect.top() + 14.0),
            Align2::LEFT_CENTER,
            &drive.root,
            FontId::monospace(12.0),
            theme::TEXT_PRIMARY,
        );
        p.text(
            pos2(rect.right() - 10.0, rect.top() + 14.0),
            Align2::RIGHT_CENTER,
            format!("{pct}%"),
            FontId::monospace(11.0),
            theme::TEXT_SECONDARY,
        );

        let bar_rect = Rect::from_min_max(
            pos2(rect.left() + 30.0, rect.top() + 28.0),
            pos2(rect.right() - 10.0, rect.top() + 30.0),
        );
        draw_capacity_bar(p, bar_rect, drive.usage_ratio);
    }

    (resp.clicked(), resp.double_clicked())
}

/// Clean Arke / Windows Explorer "This PC" launch state — compact drive grid, zero giant cards.
fn render_this_pc_view(
    ui: &mut Ui,
    drives: &[DriveInfo],
    selected_drive: Option<&str>,
    notice: Option<&str>,
) -> Option<PendingAction> {
    let mut action = None;

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("DEVICES AND DRIVES")
                .size(10.5)
                .strong()
                .color(theme::TEXT_DISABLED),
        );
        if let Some(msg) = notice {
            ui.add_space(10.0);
            ui.label(RichText::new(msg).size(11.5).color(theme::TEXT_SECONDARY));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let ref_resp = ui.add(
                egui::Button::new(
                    RichText::new("Refresh")
                        .size(11.5)
                        .color(theme::TEXT_SECONDARY),
                )
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::NONE)
                .corner_radius(theme::CONTROL_CORNER_RADIUS),
            );
            if ref_resp.clicked() {
                action = Some(PendingAction::RefreshDrives);
            }
        });
    });

    ui.add_space(8.0);

    if drives.is_empty() {
        ui.label(
            RichText::new("No accessible drives detected.")
                .size(12.5)
                .color(theme::TEXT_DISABLED),
        );
        return action;
    }

    let avail_w = ui.available_width();
    let cols = if avail_w >= 820.0 {
        3
    } else if avail_w >= 520.0 {
        2
    } else {
        1
    };
    let gap = 10.0;
    let tile_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(200.0);
    let tile_h = 74.0;

    for row in drives.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for drive in row {
                let is_selected = selected_drive == Some(drive.root.as_str());
                let (rect, resp) = ui.allocate_exact_size(vec2(tile_w, tile_h), Sense::click());
                let hovered = resp.hovered();
                let p = ui.painter();

                let fill = if is_selected {
                    theme::BG_SELECTED
                } else if hovered {
                    theme::BG_HOVER
                } else {
                    theme::BG_RECESSED
                };
                p.rect(
                    rect,
                    theme::CONTROL_CORNER_RADIUS,
                    fill,
                    theme::hairline_stroke(),
                    StrokeKind::Inside,
                );
                if is_selected {
                    let bar = Rect::from_min_max(
                        pos2(rect.left(), rect.top() + 10.0),
                        pos2(rect.left() + 2.0, rect.bottom() - 10.0),
                    );
                    p.rect_filled(bar, theme::BAR_CORNER_RADIUS, theme::ACCENT);
                }

                icons::draw_drive(
                    p,
                    pos2(rect.left() + 22.0, rect.top() + 24.0),
                    15.5,
                    if is_selected {
                        theme::ACCENT_TEXT
                    } else {
                        theme::TEXT_SECONDARY
                    },
                );
                p.text(
                    pos2(rect.left() + 38.0, rect.top() + 23.0),
                    Align2::LEFT_CENTER,
                    &drive.root,
                    FontId::monospace(13.0),
                    theme::TEXT_PRIMARY,
                );

                let pct = drive.usage_ratio * 100.0;
                p.text(
                    pos2(rect.right() - 14.0, rect.top() + 23.0),
                    Align2::RIGHT_CENTER,
                    format!("{pct:.1}%"),
                    FontId::monospace(11.5),
                    if hovered || is_selected {
                        theme::ACCENT_TEXT
                    } else {
                        theme::TEXT_SECONDARY
                    },
                );

                let bar_rect = Rect::from_min_max(
                    pos2(rect.left() + 38.0, rect.top() + 40.0),
                    pos2(rect.right() - 14.0, rect.top() + 42.0),
                );
                draw_capacity_bar(p, bar_rect, drive.usage_ratio);

                p.text(
                    pos2(rect.left() + 38.0, rect.top() + 56.0),
                    Align2::LEFT_CENTER,
                    format!(
                        "{} / {}",
                        format_bytes(drive.used_bytes),
                        format_bytes(drive.total_bytes)
                    ),
                    FontId::monospace(11.0),
                    theme::TEXT_SECONDARY,
                );
                p.text(
                    pos2(rect.right() - 14.0, rect.top() + 56.0),
                    Align2::RIGHT_CENTER,
                    format!("{} free", format_bytes(drive.free_bytes)),
                    FontId::monospace(11.0),
                    theme::TEXT_DISABLED,
                );

                if resp.double_clicked() {
                    action = Some(PendingAction::StartScan(PathBuf::from(&drive.root)));
                } else if resp.clicked() {
                    action = Some(PendingAction::SelectDrive(drive.root.clone()));
                }
            }
        });
        ui.add_space(gap);
    }

    action
}

fn render_scanning_view(ui: &mut Ui, active: &ActiveScan, elapsed: Duration) -> bool {
    let mut cancel_clicked = false;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(if active.cancelling {
                "CANCELLING"
            } else {
                "SCANNING"
            })
            .size(10.5)
            .strong()
            .color(theme::TEXT_DISABLED),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new(truncate_middle(&active.root_path.to_string_lossy(), 48))
                .font(FontId::monospace(12.0))
                .color(theme::ACCENT_TEXT),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let btn = ui.add_enabled(
                !active.cancelling,
                egui::Button::new(RichText::new("Cancel").size(11.5))
                    .fill(theme::BG_RECESSED)
                    .stroke(theme::recessed_stroke())
                    .corner_radius(theme::CONTROL_CORNER_RADIUS)
                    .min_size(vec2(58.0, 22.0)),
            );
            if btn.clicked() {
                cancel_clicked = true;
            }
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!(
                    "{} files · {} dirs · {} · {}",
                    format_count(active.files),
                    format_count(active.dirs),
                    format_bytes(active.bytes),
                    format_duration(elapsed),
                ))
                .font(FontId::monospace(11.5))
                .color(theme::TEXT_SECONDARY),
            );
        });
    });

    ui.add_space(6.0);
    let (bar_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(bar_rect, theme::BAR_CORNER_RADIUS, theme::BAR_TRACK);
    let t = (elapsed.as_secs_f32() * 0.72).fract();
    let seg_w = bar_rect.width() * 0.24;
    let start_x = bar_rect.left() + (bar_rect.width() + seg_w) * t - seg_w;
    let sl = start_x.max(bar_rect.left());
    let sr = (start_x + seg_w).min(bar_rect.right());
    if sr > sl {
        p.rect_filled(
            Rect::from_min_max(pos2(sl, bar_rect.top()), pos2(sr, bar_rect.bottom())),
            theme::BAR_CORNER_RADIUS,
            theme::ACCENT,
        );
    }

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(truncate_middle(&active.current_path, 92))
                .font(FontId::monospace(11.0))
                .color(theme::TEXT_DISABLED),
        );
        if active.errors > 0 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} errors", format_count(active.errors)))
                        .font(FontId::monospace(11.0))
                        .color(theme::TEXT_DISABLED),
                );
            });
        }
    });
    cancel_clicked
}

fn render_explorer_view(ui: &mut Ui, session: &ScanSession) -> Option<PendingAction> {
    let mut action = None;
    let tree = &session.tree;
    let parent_total = tree.node(session.current_dir).map_or(0, |n| n.total_size);
    let root_node = tree.root();

    // Subtle inline summary line (no bulky banner box)
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "{}  ·  {} files  ·  {} dirs  ·  {}",
                format_bytes(root_node.map_or(0, |r| r.total_size)),
                format_count(root_node.map_or(0, |r| r.file_count)),
                format_count(root_node.map_or(0, |r| r.dir_count)),
                format_duration(tree.elapsed),
            ))
            .font(FontId::monospace(11.0))
            .color(theme::TEXT_DISABLED),
        );
        if tree.access_denied > 0 {
            ui.add_space(4.0);
            Frame::new()
                .fill(theme::BG_RECESSED)
                .stroke(theme::hairline_stroke())
                .corner_radius(theme::CONTROL_CORNER_RADIUS)
                .inner_margin(Margin::symmetric(6, 1))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("{} denied", format_count(tree.access_denied)))
                            .font(FontId::monospace(10.5))
                            .color(theme::TEXT_SECONDARY),
                    );
                });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let count = session.cached_children.len();
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    format_count(count as u64),
                    if count == 1 { "item" } else { "items" }
                ))
                .font(FontId::monospace(11.0))
                .color(theme::TEXT_DISABLED),
            );
        });
    });
    ui.add_space(4.0);

    let header_size = vec2(ui.available_width(), 26.0);
    let (hrect, _) = ui.allocate_exact_size(header_size, Sense::hover());
    let cols = TableCols::from_rect(hrect);
    if let Some(col) = render_sort_headers(ui, hrect, &cols, session) {
        action = Some(PendingAction::ToggleSort(col));
    }

    if session.cached_children.is_empty() {
        ui.add_space(24.0);
        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::draw_folder(ui.painter(), ir.center(), 13.0, theme::TEXT_DISABLED);
            ui.label(
                RichText::new("This folder is empty.")
                    .size(12.5)
                    .color(theme::TEXT_DISABLED),
            );
        });
        return action;
    }

    let max_h = ui.available_height().max(120.0);
    ScrollArea::vertical()
        .id_salt(("explorer_scroll", session.current_dir))
        .max_height(max_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for &child_id in &session.cached_children {
                let Some(node) = tree.node(child_id) else {
                    continue;
                };
                let share = if parent_total > 0 {
                    (node.total_size as f64 / parent_total as f64).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                let selected = session.selected_node == Some(child_id);
                let (rrect, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::click());
                let p = ui.painter();
                let rcols = TableCols::from_rect(rrect);

                if selected {
                    p.rect_filled(rrect, theme::CONTROL_CORNER_RADIUS, theme::BG_SELECTED);
                    p.rect_filled(
                        Rect::from_min_max(
                            pos2(rrect.left(), rrect.top() + 6.0),
                            pos2(rrect.left() + 2.0, rrect.bottom() - 6.0),
                        ),
                        theme::BAR_CORNER_RADIUS,
                        theme::ACCENT,
                    );
                } else if resp.is_pointer_button_down_on() {
                    p.rect_filled(rrect, theme::CONTROL_CORNER_RADIUS, theme::BG_PRESSED);
                } else if resp.hovered() {
                    p.rect_filled(rrect, theme::CONTROL_CORNER_RADIUS, theme::BG_HOVER);
                }

                let ic = pos2(rcols.icon_x, rrect.center().y);
                if node.is_dir {
                    icons::draw_folder(p, ic, 13.0, theme::ACCENT_SOFT);
                } else {
                    icons::draw_file(p, ic, 12.5, theme::TEXT_SECONDARY);
                }

                let max_name = ((rcols.items_right - rcols.name_x - 68.0) / 6.8).max(12.0) as usize;
                p.text(
                    pos2(rcols.name_x, rrect.center().y),
                    Align2::LEFT_CENTER,
                    truncate_end(&node.name, max_name),
                    FontId::proportional(12.5),
                    theme::TEXT_PRIMARY,
                );
                p.text(
                    pos2(rcols.items_right, rrect.center().y),
                    Align2::RIGHT_CENTER,
                    if node.is_dir {
                        format_count(node.file_count)
                    } else {
                        "—".to_owned()
                    },
                    FontId::monospace(11.5),
                    theme::TEXT_SECONDARY,
                );
                draw_capacity_bar(
                    p,
                    Rect::from_min_max(
                        pos2(rcols.bar_left, rrect.center().y - 1.5),
                        pos2(rcols.bar_right, rrect.center().y + 1.5),
                    ),
                    share,
                );
                p.text(
                    pos2(rcols.share_right, rrect.center().y),
                    Align2::RIGHT_CENTER,
                    format!("{:.1}%", share * 100.0),
                    FontId::monospace(11.5),
                    theme::TEXT_SECONDARY,
                );
                p.text(
                    pos2(rcols.size_right, rrect.center().y),
                    Align2::RIGHT_CENTER,
                    format_bytes(node.total_size),
                    FontId::monospace(12.0),
                    theme::TEXT_PRIMARY,
                );

                if resp.double_clicked() && node.is_dir {
                    action = Some(PendingAction::NavigateDir(child_id));
                } else if resp.clicked() || resp.secondary_clicked() {
                    action = Some(PendingAction::SelectNode(child_id));
                }

                let full_path = tree.full_path(child_id);
                resp.context_menu(|ui| {
                    if let Some(menu_act) =
                        render_arke_context_menu(ui, child_id, node.is_dir, &full_path, false)
                    {
                        action = Some(menu_act);
                    }
                });
            }
        });

    action
}

fn render_sort_headers(
    ui: &mut Ui,
    hrect: Rect,
    cols: &TableCols,
    session: &ScanSession,
) -> Option<SortColumn> {
    let mut clicked = None;
    let name_resp = ui.interact(
        Rect::from_min_max(
            pos2(cols.name_x - 4.0, hrect.top()),
            pos2(cols.items_right - 72.0, hrect.bottom()),
        ),
        Id::unique("sort_name"),
        Sense::click(),
    );
    let files_resp = ui.interact(
        Rect::from_min_max(
            pos2(cols.items_right - 64.0, hrect.top()),
            pos2(cols.items_right + 4.0, hrect.bottom()),
        ),
        Id::unique("sort_files"),
        Sense::click(),
    );
    let size_resp = ui.interact(
        Rect::from_min_max(
            pos2(cols.size_right - 76.0, hrect.top()),
            pos2(hrect.right(), hrect.bottom()),
        ),
        Id::unique("sort_size"),
        Sense::click(),
    );

    if name_resp.clicked() {
        clicked = Some(SortColumn::Name);
    } else if files_resp.clicked() {
        clicked = Some(SortColumn::Files);
    } else if size_resp.clicked() {
        clicked = Some(SortColumn::Size);
    }

    let p = ui.painter();
    let label_for = |col: SortColumn, base: &str| {
        if session.sort_col == col {
            format!("{base} {}", session.sort_dir.glyph())
        } else {
            base.to_owned()
        }
    };

    p.text(
        pos2(cols.name_x, hrect.center().y),
        Align2::LEFT_CENTER,
        label_for(SortColumn::Name, "NAME"),
        FontId::proportional(10.5),
        if name_resp.hovered() || session.sort_col == SortColumn::Name {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_DISABLED
        },
    );
    p.text(
        pos2(cols.items_right, hrect.center().y),
        Align2::RIGHT_CENTER,
        label_for(SortColumn::Files, "FILES"),
        FontId::proportional(10.5),
        if files_resp.hovered() || session.sort_col == SortColumn::Files {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_DISABLED
        },
    );
    p.text(
        pos2(cols.share_right, hrect.center().y),
        Align2::RIGHT_CENTER,
        "SHARE",
        FontId::proportional(10.5),
        theme::TEXT_DISABLED,
    );
    p.text(
        pos2(cols.size_right, hrect.center().y),
        Align2::RIGHT_CENTER,
        label_for(SortColumn::Size, "SIZE"),
        FontId::proportional(10.5),
        if size_resp.hovered() || session.sort_col == SortColumn::Size {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_DISABLED
        },
    );
    p.line_segment(
        [hrect.left_bottom(), hrect.right_bottom()],
        theme::hairline_stroke(),
    );
    clicked
}

fn render_treemap_view(ui: &mut Ui, session: &mut ScanSession) -> Option<PendingAction> {
    let mut action = None;
    let current_total = session
        .tree
        .node(session.current_dir)
        .map_or(0, |n| n.total_size);

    let footer_h = 26.0;
    let map_h = (ui.available_height() - footer_h - 6.0).max(160.0);
    let (map_rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width().max(160.0), map_h), Sense::hover());

    let tiles = session.treemap_cache.ensure_layout(
        &session.tree,
        session.scan_generation,
        session.current_dir,
        map_rect,
    );

    if tiles.is_empty() {
        ui.painter().text(
            map_rect.center(),
            Align2::CENTER_CENTER,
            "No non-empty items in this folder.",
            FontId::proportional(12.5),
            theme::TEXT_DISABLED,
        );
    } else {
        let interaction = treemap::render_treemap(ui, map_rect, tiles, session.selected_node);

        if interaction.response.secondary_clicked() {
            session.treemap_context_node = interaction
                .hovered
                .and_then(|i| tiles.get(i).and_then(|t| t.node_id));
            if let Some(id) = session.treemap_context_node {
                session.selected_node = Some(id);
            }
        }
        if let Some(idx) = interaction.double_clicked {
            if let Some(tile) = tiles.get(idx) {
                if tile.is_dir {
                    if let Some(id) = tile.node_id {
                        action = Some(PendingAction::NavigateDir(id));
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
                interaction.response.clone().on_hover_ui(|ui| {
                    ui.label(
                        RichText::new(&tile.label)
                            .strong()
                            .size(12.5)
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format_bytes(tile.size))
                                .font(FontId::monospace(11.5))
                                .color(theme::ACCENT_TEXT),
                        );
                        ui.label(
                            RichText::new(format!("·  {pct:.1}%"))
                                .font(FontId::monospace(11.5))
                                .color(theme::TEXT_SECONDARY),
                        );
                    });
                    if tile.is_dir {
                        ui.label(
                            RichText::new(format!("{} files", format_count(tile.file_count)))
                                .font(FontId::monospace(11.0))
                                .color(theme::TEXT_DISABLED),
                        );
                    }
                });
            }
        }

        if let Some(ctx_id) = session.treemap_context_node {
            if let Some(node) = session.tree.node(ctx_id) {
                let is_dir = node.is_dir;
                let full_path = session.tree.full_path(ctx_id);
                interaction.response.context_menu(|ui| {
                    if let Some(menu_act) =
                        render_arke_context_menu(ui, ctx_id, is_dir, &full_path, true)
                    {
                        action = Some(menu_act);
                    }
                });
            }
        }
    }

    ui.add_space(6.0);
    let (foot_rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), footer_h), Sense::hover());
    ui.painter().rect(
        foot_rect,
        theme::CONTROL_CORNER_RADIUS,
        theme::BG_RECESSED,
        theme::hairline_stroke(),
        StrokeKind::Inside,
    );
    if let Some(sel_id) = session.selected_node {
        if let Some(node) = session.tree.node(sel_id) {
            let share = if current_total > 0 {
                (node.total_size as f64 / current_total as f64) * 100.0
            } else {
                0.0
            };
            let ic = pos2(foot_rect.left() + 16.0, foot_rect.center().y);
            if node.is_dir {
                icons::draw_folder(ui.painter(), ic, 12.0, theme::ACCENT_SOFT);
            } else {
                icons::draw_file(ui.painter(), ic, 12.0, theme::TEXT_SECONDARY);
            }
            ui.painter().text(
                pos2(foot_rect.left() + 30.0, foot_rect.center().y),
                Align2::LEFT_CENTER,
                truncate_end(&node.name, 56),
                FontId::proportional(12.0),
                theme::TEXT_PRIMARY,
            );
            ui.painter().text(
                pos2(foot_rect.right() - 12.0, foot_rect.center().y),
                Align2::RIGHT_CENTER,
                format!("{} · {share:.1}%", format_bytes(node.total_size)),
                FontId::monospace(11.5),
                theme::TEXT_SECONDARY,
            );
            return action;
        }
    }
    ui.painter().text(
        pos2(foot_rect.left() + 12.0, foot_rect.center().y),
        Align2::LEFT_CENTER,
        "Double-click folder to zoom · Right-click tile for actions",
        FontId::proportional(11.5),
        theme::TEXT_DISABLED,
    );
    action
}

fn render_largest_files_view(ui: &mut Ui, session: &ScanSession) -> Option<PendingAction> {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("LARGEST FILES")
                .size(10.5)
                .strong()
                .color(theme::TEXT_DISABLED),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("Top {}", session.largest_files.len()))
                    .size(11.0)
                    .color(theme::TEXT_DISABLED),
            );
        });
    });
    ui.add_space(4.0);
    render_flat_results(
        ui,
        session,
        &session.largest_files,
        "No files found.",
        "largest_scroll",
    )
}

fn render_search_view(ui: &mut Ui, session: &ScanSession, query: &str) -> Option<PendingAction> {
    let trimmed = query.trim();
    let count = session.cached_search_results.len();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("SEARCH RESULTS")
                .size(10.5)
                .strong()
                .color(theme::TEXT_DISABLED),
        );
        if !trimmed.is_empty() {
            ui.add_space(6.0);
            let badge_text = if count >= SEARCH_RESULTS_LIMIT {
                format!("Top {SEARCH_RESULTS_LIMIT} for \"{trimmed}\"")
            } else {
                format!(
                    "{count} {} for \"{trimmed}\"",
                    if count == 1 { "match" } else { "matches" }
                )
            };
            Frame::new()
                .fill(theme::BG_RECESSED)
                .stroke(theme::hairline_stroke())
                .corner_radius(theme::CONTROL_CORNER_RADIUS)
                .inner_margin(Margin::symmetric(6, 1))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(badge_text)
                            .font(FontId::monospace(10.5))
                            .color(theme::TEXT_SECONDARY),
                    );
                });
        }
    });
    ui.add_space(4.0);
    if trimmed.is_empty() {
        ui.add_space(20.0);
        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::draw_search(ui.painter(), ir.center(), 13.0, theme::TEXT_DISABLED);
            ui.label(
                RichText::new("Type a filename, folder name, or extension (e.g. .iso, .exe).")
                    .size(12.5)
                    .color(theme::TEXT_DISABLED),
            );
        });
        return None;
    }
    render_flat_results(
        ui,
        session,
        &session.cached_search_results,
        "No matching items.",
        "search_scroll",
    )
}

fn render_flat_results(
    ui: &mut Ui,
    session: &ScanSession,
    ids: &[NodeId],
    empty_msg: &str,
    salt: &str,
) -> Option<PendingAction> {
    let mut action = None;
    let tree = &session.tree;
    let root_total = tree.root().map_or(0, |r| r.total_size);

    let (hrect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let hp = ui.painter();
    let size_right = hrect.right() - 10.0;
    let share_right = size_right - 92.0;
    let path_x = hrect.left() + (hrect.width() * 0.36).clamp(200.0, 340.0);

    hp.text(
        pos2(hrect.left() + 34.0, hrect.center().y),
        Align2::LEFT_CENTER,
        "NAME",
        FontId::proportional(10.5),
        theme::TEXT_DISABLED,
    );
    hp.text(
        pos2(path_x, hrect.center().y),
        Align2::LEFT_CENTER,
        "LOCATION",
        FontId::proportional(10.5),
        theme::TEXT_DISABLED,
    );
    hp.text(
        pos2(share_right, hrect.center().y),
        Align2::RIGHT_CENTER,
        "SHARE",
        FontId::proportional(10.5),
        theme::TEXT_DISABLED,
    );
    hp.text(
        pos2(size_right, hrect.center().y),
        Align2::RIGHT_CENTER,
        "SIZE",
        FontId::proportional(10.5),
        theme::TEXT_DISABLED,
    );
    hp.line_segment(
        [hrect.left_bottom(), hrect.right_bottom()],
        theme::hairline_stroke(),
    );

    if ids.is_empty() {
        ui.add_space(20.0);
        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::draw_file(ui.painter(), ir.center(), 13.0, theme::TEXT_DISABLED);
            ui.label(
                RichText::new(empty_msg)
                    .size(12.5)
                    .color(theme::TEXT_DISABLED),
            );
        });
        return None;
    }

    let max_h = ui.available_height().max(120.0);
    ScrollArea::vertical()
        .id_salt(salt)
        .max_height(max_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for &id in ids {
                let Some(node) = tree.node(id) else {
                    continue;
                };
                let share = if root_total > 0 {
                    (node.total_size as f64 / root_total as f64).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                let selected = session.selected_node == Some(id);
                let (rrect, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::click());
                let p = ui.painter();

                if selected {
                    p.rect_filled(rrect, theme::CONTROL_CORNER_RADIUS, theme::BG_SELECTED);
                    p.rect_filled(
                        Rect::from_min_max(
                            pos2(rrect.left(), rrect.top() + 6.0),
                            pos2(rrect.left() + 2.0, rrect.bottom() - 6.0),
                        ),
                        theme::BAR_CORNER_RADIUS,
                        theme::ACCENT,
                    );
                } else if resp.is_pointer_button_down_on() {
                    p.rect_filled(rrect, theme::CONTROL_CORNER_RADIUS, theme::BG_PRESSED);
                } else if resp.hovered() {
                    p.rect_filled(rrect, theme::CONTROL_CORNER_RADIUS, theme::BG_HOVER);
                }

                let ic = pos2(rrect.left() + 16.0, rrect.center().y);
                if node.is_dir {
                    icons::draw_folder(p, ic, 12.5, theme::ACCENT_SOFT);
                } else {
                    icons::draw_file(p, ic, 12.5, theme::TEXT_SECONDARY);
                }

                let size_right = rrect.right() - 10.0;
                let share_right = size_right - 92.0;
                let bar_right = share_right - 46.0;
                let bar_left = bar_right - 56.0;
                let name_x = rrect.left() + 34.0;
                let path_col_x = rrect.left() + (rrect.width() * 0.36).clamp(200.0, 340.0);

                let name_chars = ((path_col_x - name_x - 14.0) / 6.8).max(12.0) as usize;
                p.text(
                    pos2(name_x, rrect.center().y),
                    Align2::LEFT_CENTER,
                    truncate_end(&node.name, name_chars),
                    FontId::proportional(12.5),
                    theme::TEXT_PRIMARY,
                );

                let parent_path = node
                    .parent
                    .map(|pid| tree.full_path(pid).to_string_lossy().into_owned())
                    .unwrap_or_default();
                let path_chars = ((bar_left - path_col_x - 14.0) / 6.4).max(14.0) as usize;
                p.text(
                    pos2(path_col_x, rrect.center().y),
                    Align2::LEFT_CENTER,
                    truncate_middle(&parent_path, path_chars),
                    FontId::monospace(11.0),
                    theme::TEXT_DISABLED,
                );
                draw_capacity_bar(
                    p,
                    Rect::from_min_max(
                        pos2(bar_left, rrect.center().y - 1.5),
                        pos2(bar_right, rrect.center().y + 1.5),
                    ),
                    share,
                );
                p.text(
                    pos2(share_right, rrect.center().y),
                    Align2::RIGHT_CENTER,
                    format!("{:.1}%", share * 100.0),
                    FontId::monospace(11.5),
                    theme::TEXT_SECONDARY,
                );
                p.text(
                    pos2(size_right, rrect.center().y),
                    Align2::RIGHT_CENTER,
                    format_bytes(node.total_size),
                    FontId::monospace(12.0),
                    theme::TEXT_PRIMARY,
                );

                if resp.double_clicked() {
                    action = Some(if node.is_dir {
                        PendingAction::NavigateDir(id)
                    } else {
                        PendingAction::ShowInExplorer(id)
                    });
                } else if resp.clicked() || resp.secondary_clicked() {
                    action = Some(PendingAction::SelectNode(id));
                }

                let full_path = tree.full_path(id);
                let tip_path = full_path.to_string_lossy().into_owned();
                resp.clone().on_hover_text(tip_path);
                resp.context_menu(|ui| {
                    if let Some(menu_act) =
                        render_arke_context_menu(ui, id, node.is_dir, &full_path, !node.is_dir)
                    {
                        action = Some(menu_act);
                    }
                });
            }
        });

    action
}

/// Shared Arke-style right-click context menu:
/// - Top compact quick-action icon strip (Open / Reveal / Copy Path)
/// - Crisp hairline divider
/// - Clean icon + label + muted shortcut hint rows
fn render_arke_context_menu(
    ui: &mut Ui,
    node_id: NodeId,
    is_dir: bool,
    full_path: &std::path::Path,
    show_in_explorer: bool,
) -> Option<PendingAction> {
    let mut action = None;
    ui.set_min_width(214.0);
    ui.spacing_mut().item_spacing = vec2(2.0, 2.0);

    // Top compact quick-action icon strip
    ui.horizontal(|ui| {
        if is_dir
            && render_ctx_quick_icon(
                ui,
                Id::unique(("ctx_q_open", node_id)),
                "Open Folder",
                |p, c, col| icons::draw_folder(p, c, 13.0, col),
            )
        {
            action = Some(PendingAction::OpenFolder(full_path.to_path_buf()));
            ui.close();
        }
        if render_ctx_quick_icon(
            ui,
            Id::unique(("ctx_q_rev", node_id)),
            "Reveal in Explorer (Ctrl+Shift+E)",
            |p, c, col| icons::draw_reveal(p, c, 13.0, col),
        ) {
            action = Some(PendingAction::RevealInExplorer(full_path.to_path_buf()));
            ui.close();
        }
        if render_ctx_quick_icon(
            ui,
            Id::unique(("ctx_q_copy", node_id)),
            "Copy Path (Ctrl+C)",
            |p, c, col| icons::draw_copy(p, c, 13.0, col),
        ) {
            action = Some(PendingAction::CopyPath(full_path.to_path_buf()));
            ui.close();
        }
    });

    // Subtle hairline separator
    let (div_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 7.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(div_rect.left() + 4.0, div_rect.center().y),
            pos2(div_rect.right() - 4.0, div_rect.center().y),
        ],
        theme::hairline_stroke(),
    );

    if is_dir
        && render_ctx_menu_row(
            ui,
            Id::unique(("ctx_open", node_id)),
            "Open Folder",
            "Enter",
            |p, c, col| icons::draw_folder(p, c, 12.5, col),
        )
    {
        action = Some(PendingAction::OpenFolder(full_path.to_path_buf()));
        ui.close();
    }

    if show_in_explorer
        && render_ctx_menu_row(
            ui,
            Id::unique(("ctx_show", node_id)),
            "Show in Explorer View",
            "",
            |p, c, col| icons::draw_enter(p, c, 12.0, col),
        )
    {
        action = Some(PendingAction::ShowInExplorer(node_id));
        ui.close();
    }

    if render_ctx_menu_row(
        ui,
        Id::unique(("ctx_reveal", node_id)),
        "Reveal in Explorer",
        "Ctrl+Shift+E",
        |p, c, col| icons::draw_reveal(p, c, 12.5, col),
    ) {
        action = Some(PendingAction::RevealInExplorer(full_path.to_path_buf()));
        ui.close();
    }

    if render_ctx_menu_row(
        ui,
        Id::unique(("ctx_copy", node_id)),
        "Copy Path",
        "Ctrl+C",
        |p, c, col| icons::draw_copy(p, c, 12.5, col),
    ) {
        action = Some(PendingAction::CopyPath(full_path.to_path_buf()));
        ui.close();
    }

    action
}

fn render_ctx_quick_icon(
    ui: &mut Ui,
    _id: Id,
    tooltip: &str,
    draw: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
    let p = ui.painter();
    if resp.is_pointer_button_down_on() {
        p.rect_filled(rect, theme::CONTROL_CORNER_RADIUS, theme::BG_PRESSED);
    } else if resp.hovered() {
        p.rect_filled(rect, theme::CONTROL_CORNER_RADIUS, theme::BG_HOVER);
    }
    draw(
        p,
        rect.center(),
        if resp.hovered() {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        },
    );
    resp.clone().on_hover_text(tooltip);
    resp.clicked()
}

fn render_ctx_menu_row(
    ui: &mut Ui,
    id: Id,
    label: &str,
    shortcut: &str,
    draw: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let _ = id;
    let p = ui.painter();
    if resp.is_pointer_button_down_on() {
        p.rect_filled(rect, theme::CONTROL_CORNER_RADIUS, theme::BG_PRESSED);
    } else if resp.hovered() {
        p.rect_filled(rect, theme::CONTROL_CORNER_RADIUS, theme::BG_HOVER);
    }
    draw(
        p,
        pos2(rect.left() + 14.0, rect.center().y),
        if resp.hovered() {
            theme::ACCENT_TEXT
        } else {
            theme::TEXT_SECONDARY
        },
    );
    p.text(
        pos2(rect.left() + 30.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        theme::TEXT_PRIMARY,
    );
    if !shortcut.is_empty() {
        p.text(
            pos2(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            shortcut,
            FontId::monospace(10.0),
            theme::TEXT_DISABLED,
        );
    }
    resp.clicked()
}

struct TableCols {
    icon_x: f32,
    name_x: f32,
    items_right: f32,
    bar_left: f32,
    bar_right: f32,
    share_right: f32,
    size_right: f32,
}

impl TableCols {
    fn from_rect(rect: Rect) -> Self {
        let size_right = rect.right() - 10.0;
        let share_right = size_right - 98.0;
        let bar_right = share_right - 46.0;
        let bar_left = bar_right - 64.0;
        let items_right = bar_left - 22.0;
        let icon_x = rect.left() + 16.0;
        let name_x = rect.left() + 34.0;
        Self {
            icon_x,
            name_x,
            items_right,
            bar_left,
            bar_right,
            share_right,
            size_right,
        }
    }
}

fn draw_capacity_bar(painter: &egui::Painter, rect: Rect, ratio: f32) {
    painter.rect_filled(rect, theme::BAR_CORNER_RADIUS, theme::BAR_TRACK);
    let clamped = ratio.clamp(0.0, 1.0);
    if clamped > 0.0 {
        let fill_w = (rect.width() * clamped).max(2.0).min(rect.width());
        painter.rect_filled(
            Rect::from_min_max(rect.min, pos2(rect.left() + fill_w, rect.bottom())),
            theme::BAR_CORNER_RADIUS,
            theme::ACCENT,
        );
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
        format!("{}m {:02}s", total / 60, total % 60)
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
