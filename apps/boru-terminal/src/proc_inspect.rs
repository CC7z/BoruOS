//! Pure-Rust /proc inspector, OSC-7 URI decoder, shell quoting, and Turkish PCRE2 regex builder.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

/// Decode an OSC-7 `file://host/path` URI with UTF-8 percent-decoding.
pub fn decode_osc7_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.trim().strip_prefix("file://")?;
    let slash_idx = rest.find('/')?;
    let encoded_path = &rest[slash_idx..];
    let bytes = percent_decode_bytes(encoded_path);
    let path_str = String::from_utf8(bytes).ok()?;
    if path_str.is_empty() {
        return None;
    }
    Some(PathBuf::from(path_str))
}

fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let src = input.as_bytes();
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        if src[i] == b'%' && i + 2 < src.len() {
            if let (Some(hi), Some(lo)) = (hex_val(src[i + 1]), hex_val(src[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(src[i]);
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Return direct child PIDs of `pid` by reading `/proc/<pid>/task/*/children`.
pub fn read_proc_children(pid: i32) -> Vec<i32> {
    if pid <= 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let task_dir = format!("/proc/{pid}/task");
    if let Ok(entries) = fs::read_dir(&task_dir) {
        for entry in entries.flatten() {
            let children_path = entry.path().join("children");
            if let Ok(content) = fs::read_to_string(children_path) {
                for tok in content.split_whitespace() {
                    if let Ok(child) = tok.parse::<i32>() {
                        if child > 0 && !out.contains(&child) {
                            out.push(child);
                        }
                    }
                }
            }
        }
    }
    if !out.is_empty() {
        return out;
    }

    // Fallback: scan /proc/<p>/stat for matching PPID when kernel lacks CONFIG_PROC_CHILDREN
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Ok(cand) = name.to_string_lossy().parse::<i32>() else {
                continue;
            };
            if cand <= 0 || cand == pid {
                continue;
            }
            if let Ok(stat) = fs::read_to_string(entry.path().join("stat")) {
                if let Some(close_paren) = stat.rfind(')') {
                    let fields: Vec<&str> = stat[close_paren + 1..].split_whitespace().collect();
                    if let Some(ppid_str) = fields.get(1) {
                        if ppid_str.parse::<i32>().ok() == Some(pid) {
                            out.push(cand);
                        }
                    }
                }
            }
        }
    }
    out
}

/// Collect descendant PIDs in BFS order (capped to stay cheap on polling timer).
pub fn collect_descendants(root_pid: i32) -> Vec<i32> {
    if root_pid <= 0 {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    visited.insert(root_pid);
    queue.push_back((root_pid, 0u8));

    while let Some((cur, depth)) = queue.pop_front() {
        if depth >= 8 || result.len() >= 64 {
            break;
        }
        for child in read_proc_children(cur) {
            if visited.insert(child) {
                result.push(child);
                queue.push_back((child, depth + 1));
                if result.len() >= 64 {
                    break;
                }
            }
        }
    }
    result
}

/// Read the active working directory of `root_pid`, preferring deepest descendant when readable.
pub fn read_cwd_for_pid(root_pid: i32) -> Option<PathBuf> {
    if root_pid <= 0 {
        return None;
    }
    let desc = collect_descendants(root_pid);
    for pid in desc.iter().rev() {
        if let Ok(p) = fs::read_link(format!("/proc/{pid}/cwd")) {
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    fs::read_link(format!("/proc/{root_pid}/cwd"))
        .ok()
        .filter(|p| p.is_dir())
}

/// Parse (real_uid, effective_uid) from `/proc/<pid>/status`.
pub fn read_pid_uids(pid: i32) -> Option<(u32, u32)> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            let mut it = rest.split_whitespace();
            let real = it.next()?.parse::<u32>().ok()?;
            let eff = it.next()?.parse::<u32>().ok()?;
            return Some((real, eff));
        }
    }
    None
}

/// Returns true when the pane root shell or any descendant is running fully as root (ruid=0 && euid=0).
pub fn is_pid_tree_root(root_pid: i32) -> bool {
    if root_pid <= 0 {
        return false;
    }
    if let Some((ruid, euid)) = read_pid_uids(root_pid) {
        if ruid == 0 && euid == 0 {
            return true;
        }
    }
    for pid in collect_descendants(root_pid) {
        if let Some((ruid, euid)) = read_pid_uids(pid) {
            if ruid == 0 && euid == 0 {
                return true;
            }
        }
    }
    false
}

/// Safely single-quote a filesystem path for POSIX shell insertion (Drag & Drop).
pub fn shell_quote_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Build a PCRE2 search pattern supporting Turkish-character-insensitive matching.
pub fn build_tr_pcre2_pattern(
    query: &str,
    tr_insensitive: bool,
    case_sensitive: bool,
    use_regex: bool,
) -> String {
    if query.is_empty() {
        return String::new();
    }
    if use_regex {
        return query.to_string();
    }
    let mut out = String::with_capacity(query.len() * 3);
    for ch in query.chars() {
        if tr_insensitive {
            let class = match ch {
                'i' | 'I' | 'ı' | 'İ' => {
                    if case_sensitive {
                        match ch {
                            'i' | 'ı' => Some("[iı]"),
                            'I' | 'İ' => Some("[Iİ]"),
                            _ => None,
                        }
                    } else {
                        Some("[iIıİ]")
                    }
                }
                'g' | 'G' | 'ğ' | 'Ğ' => {
                    if case_sensitive {
                        match ch {
                            'g' | 'ğ' => Some("[gğ]"),
                            'G' | 'Ğ' => Some("[GĞ]"),
                            _ => None,
                        }
                    } else {
                        Some("[gGğĞ]")
                    }
                }
                'u' | 'U' | 'ü' | 'Ü' => {
                    if case_sensitive {
                        match ch {
                            'u' | 'ü' => Some("[uü]"),
                            'U' | 'Ü' => Some("[UÜ]"),
                            _ => None,
                        }
                    } else {
                        Some("[uUüÜ]")
                    }
                }
                's' | 'S' | 'ş' | 'Ş' => {
                    if case_sensitive {
                        match ch {
                            's' | 'ş' => Some("[sş]"),
                            'S' | 'Ş' => Some("[SŞ]"),
                            _ => None,
                        }
                    } else {
                        Some("[sSşŞ]")
                    }
                }
                'o' | 'O' | 'ö' | 'Ö' => {
                    if case_sensitive {
                        match ch {
                            'o' | 'ö' => Some("[oö]"),
                            'O' | 'Ö' => Some("[OÖ]"),
                            _ => None,
                        }
                    } else {
                        Some("[oOöÖ]")
                    }
                }
                'c' | 'C' | 'ç' | 'Ç' => {
                    if case_sensitive {
                        match ch {
                            'c' | 'ç' => Some("[cç]"),
                            'C' | 'Ç' => Some("[CÇ]"),
                            _ => None,
                        }
                    } else {
                        Some("[cCçÇ]")
                    }
                }
                _ => None,
            };
            if let Some(cls) = class {
                out.push_str(cls);
                continue;
            }
        }
        if is_pcre2_meta(ch) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn is_pcre2_meta(ch: char) -> bool {
    matches!(
        ch,
        '\\' | '.' | '^' | '$' | '|' | '?' | '*' | '+' | '(' | ')' | '[' | ']' | '{' | '}'
    )
}
