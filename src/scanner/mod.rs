pub mod walk;

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
};

use crossbeam_channel::{bounded, Receiver};

use crate::model::ScanTree;

pub enum ScanEvent {
    Progress {
        files: u64,
        dirs: u64,
        bytes: u64,
        errors: u64,
        current_path: String,
    },
    Finished(ScanTree),
    Cancelled,
}

pub struct ScanHandle {
    cancel: Arc<AtomicBool>,
    rx: Receiver<ScanEvent>,
}

impl ScanHandle {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn receiver(&self) -> &Receiver<ScanEvent> {
        &self.rx
    }
}

/// Spawns a cancellable parallel read-only scan of `root_path` on a background thread.
pub fn start_scan(root_path: PathBuf) -> ScanHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = Arc::clone(&cancel);
    // Bounded channel keeps memory flat and guarantees the worker never blocks on progress.
    let (tx, rx) = bounded(64);

    thread::spawn(move || {
        walk::run_scan(root_path, cancel_worker, tx);
    });

    ScanHandle { cancel, rx }
}
