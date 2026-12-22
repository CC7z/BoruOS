//! Crash-safe autosave, draft deduplication, recent files, and external disk change tracking.
//! Backward-compatible with legacy Python `~/.local/share/boru-pad/session.json` (v1.0).

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use chrono::Utc;
use serde_json::{json, Value};

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct Document {
    pub id: String,
    pub title: String,
    pub file_path: Option<PathBuf>,
    pub content: String,
    pub dirty: bool,
    pub pinned: bool,
    pub language_override: Option<String>,
    pub updated_at: String,
    pub disk_mtime_nanos: Option<u128>,
    pub disk_size: Option<u64>,
    pub external_changed: bool,
}

impl Document {
    pub fn new_draft(title: String, content: String) -> Self {
        Self {
            id: gen_doc_id(),
            title,
            file_path: None,
            content,
            dirty: false,
            pinned: false,
            language_override: None,
            updated_at: Utc::now().to_rfc3339(),
            disk_mtime_nanos: None,
            disk_size: None,
            external_changed: false,
        }
    }

    pub fn from_file(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| format!("Dosya okunamadı: {e}"))?;
        let content = String::from_utf8_lossy(&bytes).into_owned();
        let fp = read_file_fingerprint(path);
        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Dosya".into());
        Ok(Self {
            id: gen_doc_id(),
            title,
            file_path: Some(path.to_path_buf()),
            content,
            dirty: false,
            pinned: false,
            language_override: None,
            updated_at: Utc::now().to_rfc3339(),
            disk_mtime_nanos: fp.map(|(m, _)| m),
            disk_size: fp.map(|(_, s)| s),
            external_changed: false,
        })
    }

    pub fn is_draft(&self) -> bool {
        self.file_path.is_none()
    }
}

pub fn gen_doc_id() -> String {
    let seq = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let mixed = nanos ^ (pid << 16) ^ ((seq as u128).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    format!("{:012x}", mixed & 0xFFFF_FFFF_FFFF)
}

pub fn default_data_dir() -> PathBuf {
    if let Ok(env_dir) = env::var("BORU_PAD_DATA_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Some(xdg) = env::var_os("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("boru-pad");
        }
    }
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/home/boru"));
    home.join(".local").join("share").join("boru-pad")
}

pub fn read_file_fingerprint(path: &Path) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((mtime, meta.len()))
}

pub fn save_document_to_disk(path: &Path, content: &str) -> Result<(u128, u64), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("Klasör oluşturulamadı: {e}"))?;
        }
    }
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("dosya");
    let tmp = path.with_file_name(format!(".{fname}.boru-tmp-{}", std::process::id()));
    let write_res = fs::write(&tmp, content.as_bytes());
    if write_res.is_ok() && fs::rename(&tmp, path).is_ok() {
        return read_file_fingerprint(path)
            .ok_or_else(|| "Kaydedilen dosya bilgisi okunamadı.".into());
    }
    let _ = fs::remove_file(&tmp);
    // Fallback direct write (e.g. restrictive parent dir / bind mount)
    fs::write(path, content.as_bytes()).map_err(|e| format!("Kaydedilemedi: {e}"))?;
    read_file_fingerprint(path).ok_or_else(|| "Kaydedilen dosya bilgisi okunamadı.".into())
}

#[derive(Clone, Debug)]
pub struct LoadedSession {
    pub docs: Vec<Document>,
    pub active_index: usize,
    pub recent_files: Vec<PathBuf>,
    pub font_size: f64,
    pub word_wrap: bool,
    pub show_line_numbers: bool,
}

impl Default for LoadedSession {
    fn default() -> Self {
        Self {
            docs: Vec::new(),
            active_index: 0,
            recent_files: Vec::new(),
            font_size: 13.0,
            word_wrap: true,
            show_line_numbers: true,
        }
    }
}

pub struct SavePrefs {
    pub font_size: f64,
    pub word_wrap: bool,
    pub show_line_numbers: bool,
}

pub struct PadSessionStore {
    pub root: PathBuf,
    pub drafts_dir: PathBuf,
    pub session_file: PathBuf,
    written_hashes: HashMap<String, u64>,
}

impl PadSessionStore {
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        let root = data_dir.unwrap_or_else(default_data_dir);
        let drafts_dir = root.join("drafts");
        let session_file = root.join("session.json");
        Self {
            root,
            drafts_dir,
            session_file,
            written_hashes: HashMap::new(),
        }
    }

    pub fn ensure_dirs(&self) -> Result<(), String> {
        fs::create_dir_all(&self.drafts_dir).map_err(|e| e.to_string())
    }

    pub fn save_session(
        &mut self,
        docs: &[Document],
        active_idx: usize,
        recent_files: &[PathBuf],
        prefs: &SavePrefs,
    ) -> Result<(), String> {
        self.ensure_dirs()?;
        let mut active_ids: HashSet<String> = HashSet::new();
        let mut meta_docs: Vec<Value> = Vec::with_capacity(docs.len());

        for doc in docs {
            active_ids.insert(doc.id.clone());
            let hash = fnv1a64(doc.content.as_bytes());
            let draft_path = self.drafts_dir.join(format!("{}.txt", doc.id));
            // Only rewrite draft file when content hash actually changed (zero needless disk writes).
            let needs_write =
                self.written_hashes.get(&doc.id).copied() != Some(hash) || !draft_path.is_file();
            if needs_write {
                let tmp_draft = self
                    .drafts_dir
                    .join(format!("{}.txt.tmp.{}", doc.id, std::process::id()));
                fs::write(&tmp_draft, doc.content.as_bytes()).map_err(|e| e.to_string())?;
                fs::rename(&tmp_draft, &draft_path).map_err(|e| e.to_string())?;
                self.written_hashes.insert(doc.id.clone(), hash);
            }

            meta_docs.push(json!({
                "id": doc.id,
                "title": if doc.title.is_empty() { "Adsız Not" } else { &doc.title },
                "file_path": doc.file_path.as_ref().map(|p| p.display().to_string()),
                "dirty": doc.dirty,
                "pinned": doc.pinned,
                "language_override": doc.language_override,
                "updated_at": doc.updated_at,
            }));
        }

        // Remove orphan draft files & stale hash entries
        self.written_hashes.retain(|k, _| active_ids.contains(k));
        if let Ok(rd) = fs::read_dir(&self.drafts_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("txt") {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        if !active_ids.contains(stem) {
                            let _ = fs::remove_file(&p);
                        }
                    }
                }
            }
        }

        let recent_json: Vec<String> = recent_files
            .iter()
            .take(20)
            .map(|p| p.display().to_string())
            .collect();

        let clamped_active = if meta_docs.is_empty() {
            0
        } else {
            active_idx.min(meta_docs.len() - 1)
        };
        let payload = json!({
            "schema_version": "2.0",
            "active_index": clamped_active,
            "documents": meta_docs,
            "recent_files": recent_json,
            "prefs": {
                "font_size": prefs.font_size.clamp(10.0, 28.0),
                "word_wrap": prefs.word_wrap,
                "show_line_numbers": prefs.show_line_numbers,
            }
        });

        let tmp_sess = self
            .root
            .join(format!("session.json.tmp.{}", std::process::id()));
        let serialized = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        fs::write(&tmp_sess, format!("{serialized}\n")).map_err(|e| e.to_string())?;
        fs::rename(&tmp_sess, &self.session_file).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn load_session(&mut self) -> LoadedSession {
        let mut loaded = LoadedSession::default();
        let Ok(raw) = fs::read_to_string(&self.session_file) else {
            return loaded;
        };
        let Ok(payload) = serde_json::from_str::<Value>(&raw) else {
            return loaded;
        };

        if let Some(docs_arr) = payload.get("documents").and_then(|v| v.as_array()) {
            for entry in docs_arr {
                let id = entry
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if id.is_empty() {
                    continue;
                }
                let title = entry
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Adsız Not")
                    .to_string();
                let file_path = entry
                    .get("file_path")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from);
                let dirty = entry
                    .get("dirty")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let pinned = entry
                    .get("pinned")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let language_override = entry
                    .get("language_override")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                let updated_at = entry
                    .get("updated_at")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .unwrap_or_else(|| Utc::now().to_rfc3339());

                let draft_path = self.drafts_dir.join(format!("{id}.txt"));
                let content = if draft_path.is_file() {
                    fs::read_to_string(&draft_path).unwrap_or_default()
                } else if let Some(fp) = &file_path {
                    fs::read(fp)
                        .map(|b| String::from_utf8_lossy(&b).into_owned())
                        .unwrap_or_default()
                } else {
                    String::new()
                };

                self.written_hashes
                    .insert(id.clone(), fnv1a64(content.as_bytes()));
                let fp = file_path.as_deref().and_then(read_file_fingerprint);
                loaded.docs.push(Document {
                    id,
                    title,
                    file_path,
                    content,
                    dirty,
                    pinned,
                    language_override,
                    updated_at,
                    disk_mtime_nanos: fp.map(|(m, _)| m),
                    disk_size: fp.map(|(_, s)| s),
                    external_changed: false,
                });
            }
        }

        if let Some(idx) = payload.get("active_index").and_then(|v| v.as_u64()) {
            loaded.active_index = (idx as usize).min(loaded.docs.len().saturating_sub(1));
        }

        if let Some(rec) = payload.get("recent_files").and_then(|v| v.as_array()) {
            for v in rec {
                if let Some(s) = v.as_str() {
                    if !s.is_empty() {
                        loaded.recent_files.push(PathBuf::from(s));
                    }
                }
            }
        }

        if let Some(prefs) = payload.get("prefs") {
            if let Some(fsz) = prefs.get("font_size").and_then(|v| v.as_f64()) {
                loaded.font_size = fsz.clamp(10.0, 28.0);
            }
            if let Some(ww) = prefs.get("word_wrap").and_then(|v| v.as_bool()) {
                loaded.word_wrap = ww;
            }
            if let Some(ln) = prefs.get("show_line_numbers").and_then(|v| v.as_bool()) {
                loaded.show_line_numbers = ln;
            }
        }

        loaded
    }
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
