use std::{
    cmp::Ordering,
    path::{Path, PathBuf},
    time::Duration,
};

pub type NodeId = u32;

#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub is_dir: bool,
    pub own_size: u64,
    pub total_size: u64,
    pub file_count: u64,
    pub dir_count: u64,
}

impl Node {
    pub fn new_dir(name: String, parent: Option<NodeId>) -> Self {
        Self {
            name,
            parent,
            children: Vec::new(),
            is_dir: true,
            own_size: 0,
            total_size: 0,
            file_count: 0,
            dir_count: 0,
        }
    }

    pub fn new_file(name: String, parent: Option<NodeId>, size: u64) -> Self {
        Self {
            name,
            parent,
            children: Vec::new(),
            is_dir: false,
            own_size: size,
            total_size: size,
            file_count: 1,
            dir_count: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScanTree {
    pub root_path: PathBuf,
    pub nodes: Vec<Node>,
    pub root_id: NodeId,
    pub access_denied: u64,
    pub other_errors: u64,
    pub reparse_skipped: u64,
    pub elapsed: Duration,
}

impl ScanTree {
    pub fn new(root_path: PathBuf) -> Self {
        let root_name = root_display_name(&root_path);
        let root_node = Node::new_dir(root_name, None);
        Self {
            root_path,
            nodes: vec![root_node],
            root_id: 0,
            access_denied: 0,
            other_errors: 0,
            reparse_skipped: 0,
            elapsed: Duration::ZERO,
        }
    }

    /// Adds a child node under `parent`, returning its `NodeId` or `None` if the arena
    /// reaches `u32::MAX` capacity or `parent` is out of bounds.
    pub fn add_child(&mut self, parent: NodeId, mut node: Node) -> Option<NodeId> {
        let parent_idx = parent as usize;
        if parent_idx >= self.nodes.len() {
            return None;
        }
        let id = u32::try_from(self.nodes.len()).ok()?;
        node.parent = Some(parent);
        self.nodes.push(node);
        self.nodes[parent_idx].children.push(id);
        Some(id)
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id as usize)
    }

    /// Iteratively computes `total_size`, `file_count`, and `dir_count` in post-order
    /// without recursion so deeply nested directory trees never overflow the call stack.
    pub fn compute_totals(&mut self) {
        if self.nodes.is_empty() || (self.root_id as usize) >= self.nodes.len() {
            return;
        }

        let mut stack: Vec<(NodeId, bool)> = vec![(self.root_id, false)];

        while let Some((id, visited)) = stack.pop() {
            let idx = id as usize;
            if idx >= self.nodes.len() {
                continue;
            }

            if !self.nodes[idx].is_dir {
                let own_size = self.nodes[idx].own_size;
                self.nodes[idx].total_size = own_size;
                self.nodes[idx].file_count = 1;
                self.nodes[idx].dir_count = 0;
                continue;
            }

            if !visited {
                stack.push((id, true));
                // Push children in order; post-order accumulation happens on pop with visited=true.
                for &child_id in &self.nodes[idx].children {
                    stack.push((child_id, false));
                }
            } else {
                let mut total_size: u64 = 0;
                let mut file_count: u64 = 0;
                let mut dir_count: u64 = 0;

                for &child_id in &self.nodes[idx].children {
                    if let Some(child) = self.nodes.get(child_id as usize) {
                        total_size = total_size.saturating_add(child.total_size);
                        file_count = file_count.saturating_add(child.file_count);
                        dir_count = dir_count.saturating_add(child.dir_count);
                        if child.is_dir {
                            dir_count = dir_count.saturating_add(1);
                        }
                    }
                }

                self.nodes[idx].total_size = total_size;
                self.nodes[idx].file_count = file_count;
                self.nodes[idx].dir_count = dir_count;
            }
        }
    }

    /// Returns child node IDs of `dir_id` sorted descending by `total_size`.
    /// Ties break with directories before files, then ascending case-insensitive name.
    pub fn children_sorted_by_size(&self, dir_id: NodeId) -> Vec<NodeId> {
        let Some(dir) = self.nodes.get(dir_id as usize) else {
            return Vec::new();
        };

        let mut children = dir.children.clone();
        children.sort_by(|&a, &b| {
            let (Some(na), Some(nb)) = (self.nodes.get(a as usize), self.nodes.get(b as usize))
            else {
                return Ordering::Equal;
            };

            nb.total_size
                .cmp(&na.total_size)
                .then_with(|| nb.is_dir.cmp(&na.is_dir))
                .then_with(|| {
                    na.name
                        .to_ascii_lowercase()
                        .cmp(&nb.name.to_ascii_lowercase())
                })
        });
        children
    }

    /// Reconstructs the full filesystem path for `id` by walking parent links iteratively.
    pub fn full_path(&self, id: NodeId) -> PathBuf {
        if id == self.root_id {
            return self.root_path.clone();
        }

        let mut segments: Vec<&str> = Vec::new();
        let mut cursor = Some(id);
        let mut guard = self.nodes.len();

        while let Some(current) = cursor {
            if current == self.root_id || guard == 0 {
                break;
            }
            guard -= 1;

            let Some(node) = self.nodes.get(current as usize) else {
                break;
            };
            segments.push(node.name.as_str());
            cursor = node.parent;
        }

        let mut path = self.root_path.clone();
        for seg in segments.into_iter().rev() {
            path.push(seg);
        }
        path
    }

    /// Returns the chain of ancestor node IDs from `root_id` down to `id` inclusive,
    /// suitable for clickable breadcrumbs.
    pub fn ancestors(&self, id: NodeId) -> Vec<NodeId> {
        if (id as usize) >= self.nodes.len() {
            return Vec::new();
        }

        let mut chain = Vec::new();
        let mut cursor = Some(id);
        let mut guard = self.nodes.len();

        while let Some(current) = cursor {
            if guard == 0 {
                break;
            }
            guard -= 1;

            let Some(node) = self.nodes.get(current as usize) else {
                break;
            };
            chain.push(current);
            if current == self.root_id {
                break;
            }
            cursor = node.parent;
        }

        chain.reverse();
        chain
    }

    /// Returns up to `limit` largest file nodes (`!is_dir`), sorted descending by `own_size`.
    /// Uses partial selection for O(N) top-K extraction on large scans.
    pub fn largest_files(&self, limit: usize) -> Vec<NodeId> {
        if limit == 0 {
            return Vec::new();
        }

        let mut files: Vec<NodeId> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(idx, node)| {
                if node.is_dir {
                    None
                } else {
                    u32::try_from(idx).ok()
                }
            })
            .collect();

        let cmp = |a: &NodeId, b: &NodeId| {
            let (Some(na), Some(nb)) = (self.nodes.get(*a as usize), self.nodes.get(*b as usize))
            else {
                return Ordering::Equal;
            };
            nb.own_size.cmp(&na.own_size).then_with(|| {
                na.name
                    .to_ascii_lowercase()
                    .cmp(&nb.name.to_ascii_lowercase())
            })
        };

        if files.len() > limit {
            files.select_nth_unstable_by(limit, cmp);
            files.truncate(limit);
        }
        files.sort_by(cmp);
        files
    }

    /// Case-insensitive substring search across node names (and full paths when `query`
    /// contains path separators), returning up to `limit` matches sorted descending by `total_size`.
    pub fn search(&self, query: &str, limit: usize) -> Vec<NodeId> {
        let trimmed = query.trim();
        if trimmed.is_empty() || limit == 0 {
            return Vec::new();
        }

        let needle = trimmed.to_ascii_lowercase();
        let match_full_path = needle.contains('\\') || needle.contains('/');

        let mut matches: Vec<NodeId> = Vec::new();
        for (idx, node) in self.nodes.iter().enumerate() {
            let Ok(id) = u32::try_from(idx) else {
                break;
            };
            if id == self.root_id {
                continue;
            }

            let matched = if match_full_path {
                self.full_path(id)
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains(&needle)
            } else {
                node.name.to_ascii_lowercase().contains(&needle)
            };

            if matched {
                matches.push(id);
            }
        }

        let cmp = |a: &NodeId, b: &NodeId| {
            let (Some(na), Some(nb)) = (self.nodes.get(*a as usize), self.nodes.get(*b as usize))
            else {
                return Ordering::Equal;
            };
            nb.total_size
                .cmp(&na.total_size)
                .then_with(|| nb.is_dir.cmp(&na.is_dir))
                .then_with(|| {
                    na.name
                        .to_ascii_lowercase()
                        .cmp(&nb.name.to_ascii_lowercase())
                })
        };

        if matches.len() > limit {
            matches.select_nth_unstable_by(limit, cmp);
            matches.truncate(limit);
        }
        matches.sort_by(cmp);
        matches
    }

    pub fn root(&self) -> Option<&Node> {
        self.node(self.root_id)
    }
}

fn root_display_name(path: &Path) -> String {
    if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
        if !name.is_empty() {
            return name.to_owned();
        }
    }
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_directory_totals_are_zero() {
        let mut tree = ScanTree::new(PathBuf::from(r"C:\Empty"));
        tree.compute_totals();

        let root = tree.root().expect("root exists");
        assert_eq!(root.total_size, 0);
        assert_eq!(root.file_count, 0);
        assert_eq!(root.dir_count, 0);
        assert!(tree.children_sorted_by_size(tree.root_id).is_empty());
        assert_eq!(tree.full_path(tree.root_id), PathBuf::from(r"C:\Empty"));
    }

    #[test]
    fn zero_byte_files_count_as_files_with_zero_size() {
        let mut tree = ScanTree::new(PathBuf::from(r"C:\Zero"));
        tree.add_child(tree.root_id, Node::new_file("a.txt".into(), None, 0));
        tree.add_child(tree.root_id, Node::new_file("b.txt".into(), None, 0));
        tree.compute_totals();

        let root = tree.root().expect("root exists");
        assert_eq!(root.total_size, 0);
        assert_eq!(root.file_count, 2);
        assert_eq!(root.dir_count, 0);
    }

    #[test]
    fn recursive_rollups_and_full_path() {
        let mut tree = ScanTree::new(PathBuf::from(r"C:\Root"));
        let docs = tree
            .add_child(tree.root_id, Node::new_dir("docs".into(), None))
            .expect("docs");
        let media = tree
            .add_child(tree.root_id, Node::new_dir("media".into(), None))
            .expect("media");
        let nested = tree
            .add_child(docs, Node::new_dir("nested".into(), None))
            .expect("nested");

        let readme = tree
            .add_child(docs, Node::new_file("readme.md".into(), None, 120))
            .expect("readme");
        let spec = tree
            .add_child(nested, Node::new_file("spec.pdf".into(), None, 880))
            .expect("spec");
        tree.add_child(media, Node::new_file("clip.mp4".into(), None, 5000));
        tree.add_child(tree.root_id, Node::new_file("top.bin".into(), None, 400));

        tree.compute_totals();
        // Ensure idempotency
        tree.compute_totals();

        let root = tree.root().expect("root");
        assert_eq!(root.total_size, 6400);
        assert_eq!(root.file_count, 4);
        assert_eq!(root.dir_count, 3);

        let docs_node = tree.node(docs).expect("docs");
        assert_eq!(docs_node.total_size, 1000);
        assert_eq!(docs_node.file_count, 2);
        assert_eq!(docs_node.dir_count, 1);

        assert_eq!(
            tree.full_path(spec),
            PathBuf::from(r"C:\Root\docs\nested\spec.pdf")
        );
        assert_eq!(
            tree.full_path(readme),
            PathBuf::from(r"C:\Root\docs\readme.md")
        );
    }

    #[test]
    fn children_sorted_descending_by_size_with_deterministic_ties() {
        let mut tree = ScanTree::new(PathBuf::from(r"C:\Sort"));
        let dir_b = tree
            .add_child(tree.root_id, Node::new_dir("beta".into(), None))
            .expect("beta");
        let file_small = tree
            .add_child(tree.root_id, Node::new_file("small.txt".into(), None, 100))
            .expect("small");
        let file_tie = tree
            .add_child(tree.root_id, Node::new_file("alpha.txt".into(), None, 500))
            .expect("alpha");
        let dir_a = tree
            .add_child(tree.root_id, Node::new_dir("alpha_dir".into(), None))
            .expect("alpha_dir");
        let file_big = tree
            .add_child(tree.root_id, Node::new_file("big.bin".into(), None, 2000))
            .expect("big");

        tree.add_child(dir_b, Node::new_file("inside_b".into(), None, 500));
        tree.add_child(dir_a, Node::new_file("inside_a".into(), None, 500));

        tree.compute_totals();

        let sorted = tree.children_sorted_by_size(tree.root_id);
        assert_eq!(sorted, vec![file_big, dir_a, dir_b, file_tie, file_small]);
    }

    #[test]
    fn deeply_nested_tree_does_not_overflow_stack() {
        const DEPTH: usize = 5_000;
        let mut tree = ScanTree::new(PathBuf::from(r"C:\Deep"));
        let mut parent = tree.root_id;
        for i in 0..DEPTH {
            parent = tree
                .add_child(parent, Node::new_dir(format!("d{i}"), None))
                .expect("dir");
        }
        tree.add_child(parent, Node::new_file("leaf.dat".into(), None, 42));

        tree.compute_totals();

        let root = tree.root().expect("root");
        assert_eq!(root.total_size, 42);
        assert_eq!(root.file_count, 1);
        assert_eq!(root.dir_count, DEPTH as u64);
    }

    #[test]
    fn ancestors_returns_root_to_node_chain() {
        let mut tree = ScanTree::new(PathBuf::from(r"D:\"));
        let games = tree
            .add_child(tree.root_id, Node::new_dir("Games".into(), None))
            .expect("games");
        let sub = tree
            .add_child(games, Node::new_dir("Indie".into(), None))
            .expect("sub");
        let exe = tree
            .add_child(sub, Node::new_file("play.exe".into(), None, 1024))
            .expect("exe");

        assert_eq!(tree.ancestors(tree.root_id), vec![tree.root_id]);
        assert_eq!(tree.ancestors(games), vec![tree.root_id, games]);
        assert_eq!(tree.ancestors(exe), vec![tree.root_id, games, sub, exe]);
        assert!(tree.ancestors(999).is_empty());
    }

    #[test]
    fn largest_files_excludes_dirs_and_respects_limit() {
        let mut tree = ScanTree::new(PathBuf::from(r"D:\"));
        let dir = tree
            .add_child(tree.root_id, Node::new_dir("BigDir".into(), None))
            .expect("dir");
        let f1 = tree
            .add_child(dir, Node::new_file("movie.mp4".into(), None, 9000))
            .expect("f1");
        let f2 = tree
            .add_child(tree.root_id, Node::new_file("iso.iso".into(), None, 4000))
            .expect("f2");
        let _f3 = tree
            .add_child(dir, Node::new_file("notes.txt".into(), None, 50))
            .expect("f3");
        tree.compute_totals();

        assert!(tree.largest_files(0).is_empty());
        assert_eq!(tree.largest_files(2), vec![f1, f2]);
        assert_eq!(tree.largest_files(10).len(), 3);
    }

    #[test]
    fn search_is_case_insensitive_supports_extensions_and_caps_results() {
        let mut tree = ScanTree::new(PathBuf::from(r"D:\"));
        let media = tree
            .add_child(tree.root_id, Node::new_dir("Media".into(), None))
            .expect("media");
        let iso = tree
            .add_child(media, Node::new_file("Ubuntu.ISO".into(), None, 5000))
            .expect("iso");
        let mp4_big = tree
            .add_child(media, Node::new_file("Trip.mp4".into(), None, 3000))
            .expect("mp4_big");
        let mp4_small = tree
            .add_child(tree.root_id, Node::new_file("Clip.MP4".into(), None, 1000))
            .expect("mp4_small");
        tree.add_child(tree.root_id, Node::new_file("readme.md".into(), None, 100));
        tree.compute_totals();

        assert!(tree.search("", 50).is_empty());
        assert!(tree.search("   ", 50).is_empty());
        assert_eq!(tree.search(".iso", 50), vec![iso]);
        assert_eq!(tree.search(".MP4", 50), vec![mp4_big, mp4_small]);
        assert_eq!(tree.search(".mp4", 1), vec![mp4_big]);
        assert_eq!(
            tree.search(r"Media\trip", 50),
            vec![mp4_big],
            "path separator triggers full-path match"
        );
    }
}
