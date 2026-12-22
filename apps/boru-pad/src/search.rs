//! Turkish-character-insensitive search & replace engine with exact UTF-8 char/byte spans.
//! Handles `ı/i/İ/I`, `ğ/g`, `ü/u`, `ş/s`, `ö/o`, `ç/c` and combining dot above (`U+0307`).

use regex::RegexBuilder;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchOptions {
    pub tr_insensitive: bool,
    pub case_sensitive: bool,
    pub use_regex: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            tr_insensitive: true,
            case_sensitive: false,
            use_regex: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    pub char_start: usize,
    pub char_end: usize,
    pub byte_start: usize,
    pub byte_end: usize,
}

#[derive(Debug)]
struct FoldedMap {
    text: String,
    /// For each byte offset in `text` (plus sentinel at `text.len()`), store original `(char_idx, byte_idx)`.
    char_at_byte: Vec<usize>,
    byte_at_byte: Vec<usize>,
}

fn fold_char(ch: char, tr_insensitive: bool, case_sensitive: bool) -> char {
    if tr_insensitive {
        if case_sensitive {
            match ch {
                'İ' | 'I' => 'I',
                'ı' | 'i' => 'i',
                'Ğ' => 'G',
                'ğ' => 'g',
                'Ü' => 'U',
                'ü' => 'u',
                'Ş' => 'S',
                'ş' => 's',
                'Ö' => 'O',
                'ö' => 'o',
                'Ç' => 'C',
                'ç' => 'c',
                other => other,
            }
        } else {
            match ch {
                'İ' | 'I' | 'ı' | 'i' => 'i',
                'Ğ' | 'ğ' | 'G' | 'g' => 'g',
                'Ü' | 'ü' | 'U' | 'u' => 'u',
                'Ş' | 'ş' | 'S' | 's' => 's',
                'Ö' | 'ö' | 'O' | 'o' => 'o',
                'Ç' | 'ç' | 'C' | 'c' => 'c',
                other => other.to_lowercase().next().unwrap_or(other),
            }
        }
    } else if case_sensitive {
        ch
    } else {
        // Turkish dotted/dotless distinction preserved when TR mode is OFF
        match ch {
            'İ' | 'i' => 'i',
            'I' | 'ı' => 'ı',
            other => other.to_lowercase().next().unwrap_or(other),
        }
    }
}

fn build_folded_map(input: &str, tr_insensitive: bool, case_sensitive: bool) -> FoldedMap {
    let mut text = String::with_capacity(input.len());
    let mut char_at_byte = Vec::with_capacity(input.len() + 1);
    let mut byte_at_byte = Vec::with_capacity(input.len() + 1);

    let mut char_idx = 0usize;
    let mut iter = input.char_indices().peekable();
    while let Some((b_idx, ch)) = iter.next() {
        // Swallow stray combining dot above (U+0307) after 'i' or 'I' when folding so
        // `i\u{0307}` maps cleanly back to the full span of the visual dotted letter.
        let mut consumed_chars = 1usize;
        if (tr_insensitive || !case_sensitive) && (ch == 'i' || ch == 'I') {
            if let Some(&(_, '\u{0307}')) = iter.peek() {
                iter.next();
                consumed_chars += 1;
            }
        }

        let mapped = if !tr_insensitive && !case_sensitive {
            if consumed_chars == 2 && ch == 'I' {
                'i'
            } else {
                fold_char(ch, false, false)
            }
        } else {
            fold_char(ch, tr_insensitive, case_sensitive)
        };

        let mut buf = [0u8; 4];
        let enc = mapped.encode_utf8(&mut buf);
        for _ in 0..enc.len() {
            char_at_byte.push(char_idx);
            byte_at_byte.push(b_idx);
        }
        text.push_str(enc);
        char_idx += consumed_chars;
    }
    char_at_byte.push(char_idx);
    byte_at_byte.push(input.len());

    FoldedMap {
        text,
        char_at_byte,
        byte_at_byte,
    }
}

fn fold_plain_query(query: &str, tr_insensitive: bool, case_sensitive: bool) -> String {
    build_folded_map(query, tr_insensitive, case_sensitive).text
}

/// Folds Turkish letters inside a regex pattern without disturbing ASCII regex syntax.
fn fold_regex_pattern(pattern: &str, tr_insensitive: bool, case_sensitive: bool) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut iter = pattern.chars().peekable();
    while let Some(ch) = iter.next() {
        if ch == '\\' {
            out.push(ch);
            if let Some(next) = iter.next() {
                if !next.is_ascii() {
                    out.push(fold_char(next, tr_insensitive, case_sensitive));
                } else {
                    out.push(next);
                }
            }
            continue;
        }
        if ch == '\u{0307}' {
            continue;
        }
        if !ch.is_ascii() || (tr_insensitive && !case_sensitive) {
            out.push(fold_char(ch, tr_insensitive, case_sensitive));
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn find_all_matches(
    haystack: &str,
    query: &str,
    opts: SearchOptions,
) -> Result<Vec<SearchMatch>, String> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let hay = build_folded_map(haystack, opts.tr_insensitive, opts.case_sensitive);
    let mut matches = Vec::new();

    if opts.use_regex {
        let pat = fold_regex_pattern(query, opts.tr_insensitive, opts.case_sensitive);
        let re = RegexBuilder::new(&pat)
            .case_insensitive(!opts.case_sensitive)
            .build()
            .map_err(|e| format!("Geçersiz regex: {e}"))?;
        for m in re.find_iter(&hay.text) {
            if m.start() == m.end() {
                continue;
            }
            let cs = *hay.char_at_byte.get(m.start()).unwrap_or(&0);
            let ce = *hay.char_at_byte.get(m.end()).unwrap_or(&cs);
            let bs = *hay.byte_at_byte.get(m.start()).unwrap_or(&0);
            let be = *hay.byte_at_byte.get(m.end()).unwrap_or(&bs);
            if ce > cs {
                matches.push(SearchMatch {
                    char_start: cs,
                    char_end: ce,
                    byte_start: bs,
                    byte_end: be,
                });
            }
        }
        return Ok(matches);
    }

    let needle = fold_plain_query(query, opts.tr_insensitive, opts.case_sensitive);
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let mut offset = 0usize;
    while let Some(rel) = hay.text[offset..].find(&needle) {
        let start = offset + rel;
        let end = start + needle.len();
        let cs = *hay.char_at_byte.get(start).unwrap_or(&0);
        let ce = *hay.char_at_byte.get(end).unwrap_or(&cs);
        let bs = *hay.byte_at_byte.get(start).unwrap_or(&0);
        let be = *hay.byte_at_byte.get(end).unwrap_or(&bs);
        matches.push(SearchMatch {
            char_start: cs,
            char_end: ce,
            byte_start: bs,
            byte_end: be,
        });
        offset = end;
    }
    Ok(matches)
}

pub fn replace_all(
    haystack: &str,
    query: &str,
    replacement: &str,
    opts: SearchOptions,
) -> Result<(String, usize), String> {
    let matches = find_all_matches(haystack, query, opts)?;
    if matches.is_empty() {
        return Ok((haystack.to_string(), 0));
    }
    let mut out = String::with_capacity(haystack.len());
    let mut cursor = 0usize;
    for m in &matches {
        if m.byte_start >= cursor && m.byte_end <= haystack.len() {
            out.push_str(&haystack[cursor..m.byte_start]);
            out.push_str(replacement);
            cursor = m.byte_end;
        }
    }
    out.push_str(&haystack[cursor..]);
    Ok((out, matches.len()))
}

pub fn contains_tr_query(haystack: &str, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let h = fold_plain_query(haystack, true, false);
    let n = fold_plain_query(q, true, false);
    h.contains(&n)
}
