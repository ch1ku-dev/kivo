use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use crossbeam_channel::Sender;
use rayon::prelude::*;

use crate::{
    model::{Node, NodeId, ScanTree},
    scanner::ScanEvent,
};

#[cfg(windows)]
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
#[cfg(windows)]
const ERROR_ACCESS_DENIED: i32 = 5;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(75);
const PARALLEL_MAX_DEPTH: usize = 24;

struct SharedState {
    cancel: Arc<AtomicBool>,
    tx: Sender<ScanEvent>,
    files: AtomicU64,
    dirs: AtomicU64,
    bytes: AtomicU64,
    access_denied: AtomicU64,
    other_errors: AtomicU64,
    reparse_skipped: AtomicU64,
    last_progress: Mutex<Instant>,
}

impl SharedState {
    fn new(cancel: Arc<AtomicBool>, tx: Sender<ScanEvent>) -> Self {
        let initial = Instant::now()
            .checked_sub(PROGRESS_INTERVAL)
            .unwrap_or_else(Instant::now);
        Self {
            cancel,
            tx,
            files: AtomicU64::new(0),
            dirs: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            access_denied: AtomicU64::new(0),
            other_errors: AtomicU64::new(0),
            reparse_skipped: AtomicU64::new(0),
            last_progress: Mutex::new(initial),
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn record_error(&self, err: &std::io::Error) {
        if is_access_denied(err) {
            self.access_denied.fetch_add(1, Ordering::Relaxed);
        } else {
            self.other_errors.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn maybe_emit_progress(&self, path: &Path) {
        // Non-blocking lock so rayon workers never stall on progress reporting.
        let Ok(mut last) = self.last_progress.try_lock() else {
            return;
        };
        let now = Instant::now();
        if now.duration_since(*last) < PROGRESS_INTERVAL {
            return;
        }
        *last = now;
        drop(last);

        let access_denied = self.access_denied.load(Ordering::Relaxed);
        let other_errors = self.other_errors.load(Ordering::Relaxed);
        let _ = self.tx.try_send(ScanEvent::Progress {
            files: self.files.load(Ordering::Relaxed),
            dirs: self.dirs.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            errors: access_denied.saturating_add(other_errors),
            current_path: path.to_string_lossy().into_owned(),
        });
    }
}

/// A compact, lock-free local subtree collected by a worker thread.
/// Indices inside `nodes` are local (root is `0`).
struct FlatNode {
    name: String,
    parent: Option<u32>,
    is_dir: bool,
    own_size: u64,
}

struct FlatSubtree {
    nodes: Vec<FlatNode>,
}

impl FlatSubtree {
    fn new(name: String) -> Self {
        Self {
            nodes: vec![FlatNode {
                name,
                parent: None,
                is_dir: true,
                own_size: 0,
            }],
        }
    }

    fn add_file(&mut self, parent: u32, name: String, size: u64) {
        self.nodes.push(FlatNode {
            name,
            parent: Some(parent),
            is_dir: false,
            own_size: size,
        });
    }

    fn add_dir(&mut self, parent: u32, name: String) -> Option<u32> {
        let id = u32::try_from(self.nodes.len()).ok()?;
        self.nodes.push(FlatNode {
            name,
            parent: Some(parent),
            is_dir: true,
            own_size: 0,
        });
        Some(id)
    }

    fn append_subtree(&mut self, parent: u32, child: FlatSubtree) {
        let Ok(offset) = u32::try_from(self.nodes.len()) else {
            return;
        };
        if self
            .nodes
            .len()
            .checked_add(child.nodes.len())
            .and_then(|n| u32::try_from(n).ok())
            .is_none()
        {
            return;
        }

        self.nodes.reserve(child.nodes.len());
        for mut node in child.nodes {
            node.parent = match node.parent {
                None => Some(parent),
                Some(rel) => Some(rel + offset),
            };
            self.nodes.push(node);
        }
    }
}

pub fn run_scan(root_path: PathBuf, cancel: Arc<AtomicBool>, tx: Sender<ScanEvent>) {
    let start = Instant::now();
    let state = SharedState::new(cancel, tx.clone());

    if state.is_cancelled() {
        let _ = tx.send(ScanEvent::Cancelled);
        return;
    }

    let root_name = root_path
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| root_path.to_string_lossy().into_owned());

    let Some(subtree) = scan_dir_parallel(root_name, &root_path, 0, &state) else {
        let _ = tx.send(ScanEvent::Cancelled);
        return;
    };

    if state.is_cancelled() {
        let _ = tx.send(ScanEvent::Cancelled);
        return;
    }

    let mut tree = flatten_into_tree(root_path, subtree);
    tree.access_denied = state.access_denied.load(Ordering::Relaxed);
    tree.other_errors = state.other_errors.load(Ordering::Relaxed);
    tree.reparse_skipped = state.reparse_skipped.load(Ordering::Relaxed);
    tree.compute_totals();
    tree.elapsed = start.elapsed();

    let _ = tx.send(ScanEvent::Finished(tree));
}

/// Scans `path` synchronously into a `FlatSubtree` and fans out immediate child
/// directories in parallel using `rayon` up to `PARALLEL_MAX_DEPTH`. Beyond that
/// depth, switches to a strictly iterative stack to prevent stack overflow.
fn scan_dir_parallel(
    dir_name: String,
    path: &Path,
    depth: usize,
    state: &SharedState,
) -> Option<FlatSubtree> {
    if state.is_cancelled() {
        return None;
    }

    let mut subtree = FlatSubtree::new(dir_name);
    let mut subdirs: Vec<(String, PathBuf)> = Vec::new();
    let mut seen_entries: u64 = 0;

    state.maybe_emit_progress(path);

    let read_dir = match fs::read_dir(path) {
        Ok(rd) => rd,
        Err(err) => {
            state.record_error(&err);
            return Some(subtree);
        }
    };

    for entry_result in read_dir {
        seen_entries += 1;
        if seen_entries.is_multiple_of(64) && state.is_cancelled() {
            return None;
        }

        let entry = match entry_result {
            Ok(e) => e,
            Err(err) => {
                state.record_error(&err);
                continue;
            }
        };

        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(err) => {
                state.record_error(&err);
                continue;
            }
        };

        match classify_entry(&meta) {
            EntryKind::ReparsePoint => {
                state.reparse_skipped.fetch_add(1, Ordering::Relaxed);
            }
            EntryKind::Directory => {
                let name = entry.file_name().to_string_lossy().into_owned();
                state.dirs.fetch_add(1, Ordering::Relaxed);
                subdirs.push((name, entry.path()));
            }
            EntryKind::File => {
                let size = meta.len();
                let name = entry.file_name().to_string_lossy().into_owned();
                state.files.fetch_add(1, Ordering::Relaxed);
                state.bytes.fetch_add(size, Ordering::Relaxed);
                subtree.add_file(0, name, size);
            }
        }
    }

    if state.is_cancelled() {
        return None;
    }

    if subdirs.is_empty() {
        return Some(subtree);
    }

    if depth < PARALLEL_MAX_DEPTH && subdirs.len() > 1 {
        let child_results: Vec<Option<FlatSubtree>> = subdirs
            .into_par_iter()
            .map(|(name, child_path)| scan_dir_parallel(name, &child_path, depth + 1, state))
            .collect();

        for child in child_results {
            let child_tree = child?;
            subtree.append_subtree(0, child_tree);
        }
    } else if depth < PARALLEL_MAX_DEPTH {
        for (name, child_path) in subdirs {
            let child_tree = scan_dir_parallel(name, &child_path, depth + 1, state)?;
            subtree.append_subtree(0, child_tree);
        }
    } else {
        for (name, child_path) in subdirs {
            if !scan_dir_iterative(&mut subtree, 0, name, child_path, state) {
                return None;
            }
        }
    }

    Some(subtree)
}

/// Strictly iterative traversal fallback for very deeply nested directory branches.
fn scan_dir_iterative(
    subtree: &mut FlatSubtree,
    root_parent: u32,
    first_name: String,
    first_path: PathBuf,
    state: &SharedState,
) -> bool {
    let Some(first_id) = subtree.add_dir(root_parent, first_name) else {
        return true;
    };
    let mut stack: Vec<(u32, PathBuf)> = vec![(first_id, first_path)];

    while let Some((dir_id, dir_path)) = stack.pop() {
        if state.is_cancelled() {
            return false;
        }
        state.maybe_emit_progress(&dir_path);

        let read_dir = match fs::read_dir(&dir_path) {
            Ok(rd) => rd,
            Err(err) => {
                state.record_error(&err);
                continue;
            }
        };

        let mut seen_entries: u64 = 0;
        for entry_result in read_dir {
            seen_entries += 1;
            if seen_entries.is_multiple_of(64) && state.is_cancelled() {
                return false;
            }

            let entry = match entry_result {
                Ok(e) => e,
                Err(err) => {
                    state.record_error(&err);
                    continue;
                }
            };

            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(err) => {
                    state.record_error(&err);
                    continue;
                }
            };

            match classify_entry(&meta) {
                EntryKind::ReparsePoint => {
                    state.reparse_skipped.fetch_add(1, Ordering::Relaxed);
                }
                EntryKind::Directory => {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    state.dirs.fetch_add(1, Ordering::Relaxed);
                    if let Some(child_id) = subtree.add_dir(dir_id, name) {
                        stack.push((child_id, entry.path()));
                    }
                }
                EntryKind::File => {
                    let size = meta.len();
                    let name = entry.file_name().to_string_lossy().into_owned();
                    state.files.fetch_add(1, Ordering::Relaxed);
                    state.bytes.fetch_add(size, Ordering::Relaxed);
                    subtree.add_file(dir_id, name, size);
                }
            }
        }
    }

    true
}

fn flatten_into_tree(root_path: PathBuf, subtree: FlatSubtree) -> ScanTree {
    let mut tree = ScanTree::new(root_path);
    let mut id_map: Vec<NodeId> = Vec::with_capacity(subtree.nodes.len());
    id_map.push(tree.root_id);

    // Every child node appears strictly after its parent in `FlatSubtree::nodes`.
    for flat in subtree.nodes.into_iter().skip(1) {
        let Some(local_parent) = flat.parent else {
            continue;
        };
        let Some(&arena_parent) = id_map.get(local_parent as usize) else {
            continue;
        };
        let node = if flat.is_dir {
            Node::new_dir(flat.name, Some(arena_parent))
        } else {
            Node::new_file(flat.name, Some(arena_parent), flat.own_size)
        };
        if let Some(new_id) = tree.add_child(arena_parent, node) {
            id_map.push(new_id);
        } else {
            // Stop adding once u32::MAX arena limit is reached.
            break;
        }
    }

    tree
}

enum EntryKind {
    ReparsePoint,
    Directory,
    File,
}

#[cfg(windows)]
fn classify_entry(meta: &fs::Metadata) -> EntryKind {
    use std::os::windows::fs::MetadataExt;

    let attrs = meta.file_attributes();
    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        EntryKind::ReparsePoint
    } else if (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 {
        EntryKind::Directory
    } else {
        EntryKind::File
    }
}

#[cfg(not(windows))]
fn classify_entry(meta: &fs::Metadata) -> EntryKind {
    let ft = meta.file_type();
    if ft.is_symlink() {
        EntryKind::ReparsePoint
    } else if ft.is_dir() {
        EntryKind::Directory
    } else {
        EntryKind::File
    }
}

fn is_access_denied(err: &std::io::Error) -> bool {
    if err.kind() == ErrorKind::PermissionDenied {
        return true;
    }
    #[cfg(windows)]
    {
        err.raw_os_error() == Some(ERROR_ACCESS_DENIED)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::bounded;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let pid = std::process::id();
            let path = std::env::temp_dir().join(format!("kivo_test_{label}_{pid}_{stamp}"));
            fs::create_dir_all(&path).expect("create temp test dir");
            Self { path }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn scan_rolls_up_nested_files_and_dirs_accurately() {
        let temp = TempDirGuard::new("rollup");
        let sub_a = temp.path.join("alpha");
        let sub_b = temp.path.join("beta");
        let nested = sub_a.join("nested");
        fs::create_dir_all(&nested).expect("create nested");
        fs::create_dir_all(&sub_b).expect("create beta");

        fs::write(temp.path.join("root.bin"), vec![0u8; 100]).expect("write root.bin");
        fs::write(sub_a.join("a.txt"), vec![0u8; 250]).expect("write a.txt");
        fs::write(nested.join("deep.dat"), vec![0u8; 650]).expect("write deep.dat");
        fs::write(sub_b.join("empty.txt"), []).expect("write empty.txt");

        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = bounded(64);
        run_scan(temp.path.clone(), cancel, tx);

        let mut finished: Option<ScanTree> = None;
        while let Ok(event) = rx.try_recv() {
            if let ScanEvent::Finished(tree) = event {
                finished = Some(tree);
            }
        }

        let tree = finished.expect("scan should finish");
        let root = tree.root().expect("root node");
        assert_eq!(root.total_size, 1000);
        assert_eq!(root.file_count, 4);
        assert_eq!(root.dir_count, 3);
        assert_eq!(tree.access_denied, 0);
        assert_eq!(tree.other_errors, 0);

        let sorted = tree.children_sorted_by_size(tree.root_id);
        assert_eq!(sorted.len(), 3);
        assert_eq!(tree.node(sorted[0]).expect("first").name, "alpha");
        assert_eq!(tree.node(sorted[0]).expect("first").total_size, 900);
        assert_eq!(tree.node(sorted[1]).expect("second").name, "root.bin");
        assert_eq!(tree.node(sorted[1]).expect("second").total_size, 100);
        assert_eq!(tree.node(sorted[2]).expect("third").name, "beta");
        assert_eq!(tree.node(sorted[2]).expect("third").total_size, 0);
    }

    #[test]
    fn scan_respects_pre_set_cancellation_flag() {
        let temp = TempDirGuard::new("cancel");
        fs::write(temp.path.join("file.bin"), vec![1u8; 512]).expect("write file");

        let cancel = Arc::new(AtomicBool::new(true));
        let (tx, rx) = bounded(64);
        run_scan(temp.path.clone(), cancel, tx);

        let event = rx.recv().expect("should emit cancelled event");
        assert!(matches!(event, ScanEvent::Cancelled));
    }
}
