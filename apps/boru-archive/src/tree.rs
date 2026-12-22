//! Virtual archive folder tree with bottom-up size rollups and Turkish-insensitive search.

use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub name: String,
    pub size: u64,
    pub packed: u64,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_encrypted: bool,
    pub modified: String,
}

impl ArchiveEntry {
    pub fn display_basename(&self) -> &str {
        let trimmed = self.name.trim_end_matches('/');
        match trimmed.rfind('/') {
            Some(i) => &trimmed[i + 1..],
            None => trimmed,
        }
    }

    pub fn savings_percent(&self) -> Option<f64> {
        if self.is_dir || self.size == 0 || self.packed == 0 {
            return None;
        }
        let ratio = 1.0 - (self.packed as f64 / self.size as f64);
        Some((ratio * 100.0).clamp(-999.0, 99.9))
    }
}

#[derive(Clone, Debug)]
pub struct FolderNode {
    pub name: String,
    pub full_path: String,
    pub depth: usize,
    pub subfolders: Vec<String>,
    pub direct_file_indices: Vec<usize>,
    pub total_uncompressed: u64,
    pub total_packed: u64,
    pub total_files: usize,
}

#[derive(Clone, Debug)]
pub struct ArchiveTree {
    pub nodes: HashMap<String, FolderNode>,
    pub tree_order: Vec<String>,
}

impl ArchiveTree {
    pub fn build(entries: &[ArchiveEntry]) -> Self {
        let mut nodes: HashMap<String, FolderNode> = HashMap::new();
        let mut children_map: HashMap<String, BTreeSet<String>> = HashMap::new();

        nodes.insert(
            String::new(),
            FolderNode {
                name: "Kök".into(),
                full_path: String::new(),
                depth: 0,
                subfolders: Vec::new(),
                direct_file_indices: Vec::new(),
                total_uncompressed: 0,
                total_packed: 0,
                total_files: 0,
            },
        );

        let ensure_folder = |path: &str,
                             nodes: &mut HashMap<String, FolderNode>,
                             children_map: &mut HashMap<String, BTreeSet<String>>| {
            let clean = normalize_rel_path(path);
            if clean.is_empty() {
                return;
            }
            let mut cur = String::new();
            let mut parent = String::new();
            for (i, seg) in clean.split('/').enumerate() {
                if seg.is_empty() {
                    continue;
                }
                if i > 0 && !cur.is_empty() {
                    parent = cur.clone();
                    cur.push('/');
                } else {
                    parent.clear();
                }
                cur.push_str(seg);
                let depth = cur.matches('/').count() + 1;
                nodes.entry(cur.clone()).or_insert_with(|| FolderNode {
                    name: seg.to_string(),
                    full_path: cur.clone(),
                    depth,
                    subfolders: Vec::new(),
                    direct_file_indices: Vec::new(),
                    total_uncompressed: 0,
                    total_packed: 0,
                    total_files: 0,
                });
                children_map
                    .entry(parent.clone())
                    .or_default()
                    .insert(cur.clone());
            }
        };

        for (idx, entry) in entries.iter().enumerate() {
            let clean = normalize_rel_path(&entry.name);
            if clean.is_empty() {
                continue;
            }
            if entry.is_dir {
                ensure_folder(&clean, &mut nodes, &mut children_map);
            } else {
                let parent = match clean.rfind('/') {
                    Some(pos) => &clean[..pos],
                    None => "",
                };
                if !parent.is_empty() {
                    ensure_folder(parent, &mut nodes, &mut children_map);
                }
                if let Some(node) = nodes.get_mut(parent) {
                    node.direct_file_indices.push(idx);
                    node.total_uncompressed = node.total_uncompressed.saturating_add(entry.size);
                    node.total_packed = node.total_packed.saturating_add(entry.packed);
                    node.total_files += 1;
                }
            }
        }

        for (parent, kids) in children_map {
            if let Some(node) = nodes.get_mut(&parent) {
                node.subfolders = kids.into_iter().collect();
            }
        }

        // Bottom-up rollup from deepest folders to root
        let mut keys_by_depth: Vec<String> = nodes.keys().cloned().collect();
        keys_by_depth.sort_by(|a, b| {
            let da = nodes[a].depth;
            let db = nodes[b].depth;
            db.cmp(&da).then_with(|| a.cmp(b))
        });

        for key in keys_by_depth {
            if key.is_empty() {
                continue;
            }
            let (sz, pk, fc) = {
                let n = &nodes[&key];
                (n.total_uncompressed, n.total_packed, n.total_files)
            };
            let parent_key = match key.rfind('/') {
                Some(pos) => &key[..pos],
                None => "",
            };
            if let Some(parent) = nodes.get_mut(parent_key) {
                parent.total_uncompressed = parent.total_uncompressed.saturating_add(sz);
                parent.total_packed = parent.total_packed.saturating_add(pk);
                parent.total_files += fc;
            }
        }

        // Preorder flattened tree order
        let mut tree_order = Vec::with_capacity(nodes.len());
        fn dfs(cur: &str, nodes: &HashMap<String, FolderNode>, out: &mut Vec<String>) {
            out.push(cur.to_string());
            if let Some(n) = nodes.get(cur) {
                for sub in &n.subfolders {
                    dfs(sub, nodes, out);
                }
            }
        }
        dfs("", &nodes, &mut tree_order);

        Self { nodes, tree_order }
    }

    pub fn node(&self, path: &str) -> Option<&FolderNode> {
        self.nodes.get(&normalize_rel_path(path))
    }

    pub fn dir_count(&self) -> usize {
        self.nodes.len().saturating_sub(1)
    }
}

pub fn normalize_rel_path(raw: &str) -> String {
    let mut s = raw.replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    s = s.trim_start_matches('/').trim_end_matches('/').to_string();
    s
}

/// Turkish-insensitive case folding: İ/I/ı/i -> i, Ğ/ğ -> g, Ü/ü -> u, Ş/ş -> s, Ö/ö -> o, Ç/ç -> c.
pub fn fold_turkish(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped = match ch {
            'İ' | 'I' | 'ı' | 'i' => 'i',
            'Ğ' | 'ğ' | 'G' | 'g' => 'g',
            'Ü' | 'ü' | 'U' | 'u' => 'u',
            'Ş' | 'ş' | 'S' | 's' => 's',
            'Ö' | 'ö' | 'O' | 'o' => 'o',
            'Ç' | 'ç' | 'C' | 'c' => 'c',
            c => c.to_ascii_lowercase(),
        };
        out.push(mapped);
    }
    out
}

pub fn turkish_contains(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    fold_turkish(haystack).contains(&fold_turkish(needle))
}
