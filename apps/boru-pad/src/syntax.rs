//! Pure-Rust multi-language syntax tokenizer for BörüPad (Markdown, Rust, Python, JS/TS,
//! JSON, YAML, TOML, Bash, HTML/XML, CSS, C/C++, SQL, INI/Conf).

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Plain,
    Markdown,
    Rust,
    Python,
    JavaScript,
    Json,
    Yaml,
    Toml,
    Bash,
    Html,
    Css,
    CCpp,
    Sql,
    Conf,
}

impl Language {
    pub fn label(self) -> &'static str {
        match self {
            Language::Plain => "Düz Metin",
            Language::Markdown => "Markdown",
            Language::Rust => "Rust",
            Language::Python => "Python",
            Language::JavaScript => "JS / TS",
            Language::Json => "JSON",
            Language::Yaml => "YAML",
            Language::Toml => "TOML",
            Language::Bash => "Bash",
            Language::Html => "HTML / XML",
            Language::Css => "CSS",
            Language::CCpp => "C / C++",
            Language::Sql => "SQL",
            Language::Conf => "INI / Conf",
        }
    }

    pub fn is_markdown(self) -> bool {
        matches!(self, Language::Markdown)
    }
}

pub fn detect_language(path: Option<&Path>, title: &str, content: &str) -> Language {
    let ext = path
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .or_else(|| title.rsplit_once('.').map(|(_, e)| e))
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "md" | "markdown" | "mkd" | "mdx" => return Language::Markdown,
        "rs" => return Language::Rust,
        "py" | "pyw" | "pyi" => return Language::Python,
        "js" | "ts" | "jsx" | "tsx" | "mjs" | "cjs" => return Language::JavaScript,
        "json" | "jsonc" => return Language::Json,
        "yml" | "yaml" => return Language::Yaml,
        "toml" => return Language::Toml,
        "sh" | "bash" | "zsh" | "fish" => return Language::Bash,
        "html" | "htm" | "xml" | "svg" => return Language::Html,
        "css" | "scss" | "qss" => return Language::Css,
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hxx" => return Language::CCpp,
        "sql" => return Language::Sql,
        "ini" | "conf" | "cfg" | "desktop" | "service" | "env" => return Language::Conf,
        "txt" | "log" => return Language::Plain,
        _ => {}
    }

    let first_line = content.lines().next().unwrap_or("");
    if first_line.starts_with("#!") {
        if first_line.contains("python") {
            return Language::Python;
        }
        if first_line.contains("sh") || first_line.contains("bash") || first_line.contains("zsh") {
            return Language::Bash;
        }
        if first_line.contains("node") {
            return Language::JavaScript;
        }
    }

    // Untitled drafts default to Markdown so formatting & preview feel natural immediately.
    if path.is_none() {
        Language::Markdown
    } else {
        Language::Plain
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Keyword,
    StringLit,
    Comment,
    Number,
    Heading,
    Bold,
    Italic,
    Code,
    Link,
    Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    pub char_start: usize,
    pub char_end: usize,
    pub kind: TokenKind,
}

pub fn palette_color_for_token(kind: TokenKind, dark: bool) -> &'static str {
    if dark {
        match kind {
            TokenKind::Keyword => "#D9A76A",
            TokenKind::StringLit => "#7FB39E",
            TokenKind::Comment => "#8A847C",
            TokenKind::Number => "#88AEC7",
            TokenKind::Heading => "#F2E6D8",
            TokenKind::Bold => "#F2E6D8",
            TokenKind::Italic => "#BDB3A7",
            TokenKind::Code => "#7FB39E",
            TokenKind::Link => "#88AEC7",
            TokenKind::Key => "#D9A76A",
        }
    } else {
        match kind {
            TokenKind::Keyword => "#8C5A2B",
            TokenKind::StringLit => "#2E5E4E",
            TokenKind::Comment => "#7C7E80",
            TokenKind::Number => "#35536B",
            TokenKind::Heading => "#2B3033",
            TokenKind::Bold => "#2B3033",
            TokenKind::Italic => "#575E63",
            TokenKind::Code => "#2E5E4E",
            TokenKind::Link => "#35536B",
            TokenKind::Key => "#8F342E",
        }
    }
}

const MAX_HIGHLIGHT_BYTES: usize = 512 * 1024;

pub fn tokenize(text: &str, lang: Language) -> Vec<HighlightSpan> {
    if lang == Language::Plain || text.is_empty() || text.len() > MAX_HIGHLIGHT_BYTES {
        return Vec::new();
    }
    match lang {
        Language::Markdown => tokenize_markdown(text),
        Language::Json => tokenize_json(text),
        Language::Yaml | Language::Toml | Language::Conf => tokenize_kv(text, lang),
        Language::Html => tokenize_html(text),
        _ => tokenize_code(text, lang),
    }
}

fn tokenize_markdown(text: &str) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    let mut line_char_offset = 0usize;
    let mut in_fence = false;

    for raw_line in text.split('\n') {
        let line_len = raw_line.chars().count();
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("```") {
            spans.push(HighlightSpan {
                char_start: line_char_offset,
                char_end: line_char_offset + line_len,
                kind: TokenKind::Code,
            });
            in_fence = !in_fence;
            line_char_offset += line_len + 1;
            continue;
        }
        if in_fence {
            spans.push(HighlightSpan {
                char_start: line_char_offset,
                char_end: line_char_offset + line_len,
                kind: TokenKind::Code,
            });
            line_char_offset += line_len + 1;
            continue;
        }
        if trimmed.starts_with('#') {
            spans.push(HighlightSpan {
                char_start: line_char_offset,
                char_end: line_char_offset + line_len,
                kind: TokenKind::Heading,
            });
        } else if trimmed.starts_with("> ") {
            spans.push(HighlightSpan {
                char_start: line_char_offset,
                char_end: line_char_offset + line_len,
                kind: TokenKind::Comment,
            });
        } else {
            // Scan inline code, bold, italic, links
            let chars: Vec<char> = raw_line.chars().collect();
            let mut i = 0usize;
            while i < chars.len() {
                if chars[i] == '`' {
                    if let Some(rel) = chars[i + 1..].iter().position(|&c| c == '`') {
                        let end = i + 1 + rel + 1;
                        spans.push(HighlightSpan {
                            char_start: line_char_offset + i,
                            char_end: line_char_offset + end,
                            kind: TokenKind::Code,
                        });
                        i = end;
                        continue;
                    }
                }
                if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
                    if let Some(rel) = find_double(&chars[i + 2..], '*') {
                        let end = i + 2 + rel + 2;
                        spans.push(HighlightSpan {
                            char_start: line_char_offset + i,
                            char_end: line_char_offset + end,
                            kind: TokenKind::Bold,
                        });
                        i = end;
                        continue;
                    }
                }
                if chars[i] == '*' {
                    if let Some(rel) = chars[i + 1..].iter().position(|&c| c == '*') {
                        if rel > 0 {
                            let end = i + 1 + rel + 1;
                            spans.push(HighlightSpan {
                                char_start: line_char_offset + i,
                                char_end: line_char_offset + end,
                                kind: TokenKind::Italic,
                            });
                            i = end;
                            continue;
                        }
                    }
                }
                if chars[i] == '[' {
                    if let Some(cb) = chars[i + 1..].iter().position(|&c| c == ']') {
                        let after = i + 1 + cb + 1;
                        if after < chars.len() && chars[after] == '(' {
                            if let Some(cp) = chars[after + 1..].iter().position(|&c| c == ')') {
                                let end = after + 1 + cp + 1;
                                spans.push(HighlightSpan {
                                    char_start: line_char_offset + i,
                                    char_end: line_char_offset + end,
                                    kind: TokenKind::Link,
                                });
                                i = end;
                                continue;
                            }
                        }
                    }
                }
                i += 1;
            }
        }
        line_char_offset += line_len + 1;
    }
    spans
}

fn find_double(slice: &[char], target: char) -> Option<usize> {
    let mut i = 0usize;
    while i + 1 < slice.len() {
        if slice[i] == target && slice[i + 1] == target {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn tokenize_json(text: &str) -> Vec<HighlightSpan> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '"' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' {
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let mut j = i;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let kind = if j < chars.len() && chars[j] == ':' {
                TokenKind::Key
            } else {
                TokenKind::StringLit
            };
            spans.push(HighlightSpan {
                char_start: start,
                char_end: i.min(chars.len()),
                kind,
            });
            continue;
        }
        if chars[i].is_ascii_digit() || (chars[i] == '-' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit()) {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_ascii_digit() || matches!(chars[i], '.' | 'e' | 'E' | '+' | '-')) {
                i += 1;
            }
            spans.push(HighlightSpan {
                char_start: start,
                char_end: i,
                kind: TokenKind::Number,
            });
            continue;
        }
        if chars[i].is_ascii_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            if matches!(word.as_str(), "true" | "false" | "null") {
                spans.push(HighlightSpan {
                    char_start: start,
                    char_end: i,
                    kind: TokenKind::Keyword,
                });
            }
            continue;
        }
        i += 1;
    }
    spans
}

fn tokenize_kv(text: &str, lang: Language) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    let mut offset = 0usize;
    for line in text.split('\n') {
        let len = line.chars().count();
        let trimmed = line.trim_start();
        let lead = len - trimmed.chars().count();
        if trimmed.starts_with('#') || (lang == Language::Conf && trimmed.starts_with(';')) {
            spans.push(HighlightSpan {
                char_start: offset + lead,
                char_end: offset + len,
                kind: TokenKind::Comment,
            });
        } else if trimmed.starts_with('[') && trimmed.trim_end().ends_with(']') {
            spans.push(HighlightSpan {
                char_start: offset + lead,
                char_end: offset + len,
                kind: TokenKind::Heading,
            });
        } else {
            let sep = if lang == Language::Yaml { ':' } else { '=' };
            if let Some(pos) = line.find(sep) {
                let key_chars = line[..pos].chars().count();
                if key_chars > lead {
                    spans.push(HighlightSpan {
                        char_start: offset + lead,
                        char_end: offset + key_chars,
                        kind: TokenKind::Key,
                    });
                }
                let val_part = &line[pos + 1..];
                let val_trim = val_part.trim();
                let val_start = offset + line[..pos + 1].chars().count()
                    + (val_part.chars().count() - val_part.trim_start().chars().count());
                if val_trim.starts_with('"') || val_trim.starts_with('\'') {
                    spans.push(HighlightSpan {
                        char_start: val_start,
                        char_end: offset + len,
                        kind: TokenKind::StringLit,
                    });
                } else if matches!(val_trim, "true" | "false" | "yes" | "no" | "null") {
                    spans.push(HighlightSpan {
                        char_start: val_start,
                        char_end: val_start + val_trim.chars().count(),
                        kind: TokenKind::Keyword,
                    });
                } else if !val_trim.is_empty() && val_trim.chars().all(|c| c.is_ascii_digit() || c == '.') {
                    spans.push(HighlightSpan {
                        char_start: val_start,
                        char_end: val_start + val_trim.chars().count(),
                        kind: TokenKind::Number,
                    });
                }
            }
        }
        offset += len + 1;
    }
    spans
}

fn tokenize_html(text: &str) -> Vec<HighlightSpan> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if i + 3 < chars.len() && chars[i..i + 4] == ['<', '!', '-', '-'] {
            let start = i;
            i += 4;
            while i + 2 < chars.len() && chars[i..i + 3] != ['-', '-', '>'] {
                i += 1;
            }
            i = (i + 3).min(chars.len());
            spans.push(HighlightSpan {
                char_start: start,
                char_end: i,
                kind: TokenKind::Comment,
            });
            continue;
        }
        if chars[i] == '<' {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i] != '>' {
                if chars[i] == '"' || chars[i] == '\'' {
                    let q = chars[i];
                    let s = i;
                    i += 1;
                    while i < chars.len() && chars[i] != q {
                        i += 1;
                    }
                    i = (i + 1).min(chars.len());
                    spans.push(HighlightSpan {
                        char_start: s,
                        char_end: i,
                        kind: TokenKind::StringLit,
                    });
                } else {
                    i += 1;
                }
            }
            if start + 1 < chars.len() {
                let mut te = start + 1;
                if chars[te] == '/' {
                    te += 1;
                }
                while te < chars.len() && (chars[te].is_ascii_alphanumeric() || chars[te] == '-' || chars[te] == ':') {
                    te += 1;
                }
                if te > start {
                    spans.push(HighlightSpan {
                        char_start: start,
                        char_end: te,
                        kind: TokenKind::Keyword,
                    });
                }
            }
            i = (i + 1).min(chars.len());
            continue;
        }
        i += 1;
    }
    spans
}

fn keywords_for(lang: Language) -> &'static [&'static str] {
    match lang {
        Language::Rust => &[
            "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "for", "while", "loop",
            "if", "else", "match", "return", "use", "mod", "crate", "const", "static", "type",
            "where", "async", "await", "move", "ref", "true", "false", "Some", "None", "Ok", "Err",
            "self", "Self", "in", "as", "break", "continue",
        ],
        Language::Python => &[
            "def", "class", "import", "from", "return", "if", "elif", "else", "for", "while",
            "try", "except", "finally", "with", "as", "pass", "break", "continue", "and", "or",
            "not", "in", "is", "lambda", "yield", "async", "await", "True", "False", "None",
        ],
        Language::JavaScript => &[
            "function", "const", "let", "var", "return", "if", "else", "for", "while", "switch",
            "case", "break", "continue", "import", "export", "from", "default", "class", "new",
            "try", "catch", "finally", "async", "await", "true", "false", "null", "undefined",
            "interface", "type",
        ],
        Language::Bash => &[
            "if", "then", "elif", "else", "fi", "for", "while", "do", "done", "case", "esac",
            "function", "return", "local", "export", "exit", "in", "echo", "set", "true", "false",
        ],
        Language::CCpp => &[
            "int", "char", "void", "float", "double", "long", "short", "unsigned", "const",
            "static", "struct", "enum", "typedef", "return", "if", "else", "for", "while",
            "switch", "case", "break", "continue", "class", "public", "private", "namespace",
            "auto", "bool", "true", "false", "nullptr",
        ],
        Language::Sql => &[
            "SELECT", "FROM", "WHERE", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE",
            "CREATE", "TABLE", "DROP", "JOIN", "LEFT", "RIGHT", "INNER", "ON", "AND", "OR",
            "NOT", "NULL", "ORDER", "BY", "GROUP", "LIMIT", "AS", "select", "from", "where",
            "insert", "into", "values", "update", "set", "delete", "create", "table", "join",
        ],
        Language::Css => &[
            "color", "background", "background-color", "border", "border-radius", "padding",
            "margin", "font-family", "font-size", "font-weight", "min-height", "min-width",
            "transition", "display", "opacity", "none", "transparent", "sans-serif", "monospace",
        ],
        _ => &[],
    }
}

fn tokenize_code(text: &str, lang: Language) -> Vec<HighlightSpan> {
    let chars: Vec<char> = text.chars().collect();
    let kws = keywords_for(lang);
    let hash_comments = matches!(lang, Language::Python | Language::Bash);
    let slash_comments = matches!(
        lang,
        Language::Rust | Language::JavaScript | Language::CCpp | Language::Css
    );
    let dash_comments = matches!(lang, Language::Sql);
    let mut spans = Vec::new();
    let mut i = 0usize;

    while i < chars.len() {
        let ch = chars[i];
        // Line comments
        if (hash_comments && ch == '#')
            || (slash_comments && ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/')
            || (dash_comments && ch == '-' && i + 1 < chars.len() && chars[i + 1] == '-')
        {
            let start = i;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            spans.push(HighlightSpan {
                char_start: start,
                char_end: i,
                kind: TokenKind::Comment,
            });
            continue;
        }
        // Block comments /* ... */
        if slash_comments && ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            let start = i;
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            spans.push(HighlightSpan {
                char_start: start,
                char_end: i,
                kind: TokenKind::Comment,
            });
            continue;
        }
        // Strings
        if ch == '"' || ch == '\'' || (lang == Language::JavaScript && ch == '`') {
            // Avoid mistaking Rust lifetimes ('a) for strings
            if lang == Language::Rust
                && ch == '\''
                && i + 2 < chars.len()
                && chars[i + 2] != '\''
                && chars[i + 1] != '\\'
            {
                i += 1;
                continue;
            }
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' {
                    i += 2;
                    continue;
                }
                if chars[i] == ch {
                    i += 1;
                    break;
                }
                if chars[i] == '\n' && ch != '`' {
                    break;
                }
                i += 1;
            }
            spans.push(HighlightSpan {
                char_start: start,
                char_end: i.min(chars.len()),
                kind: TokenKind::StringLit,
            });
            continue;
        }
        // Numbers
        if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_') {
                i += 1;
            }
            spans.push(HighlightSpan {
                char_start: start,
                char_end: i,
                kind: TokenKind::Number,
            });
            continue;
        }
        // Identifiers / Keywords
        if ch.is_ascii_alphabetic() || ch == '_' || (lang == Language::Css && ch == '-') {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric()
                    || chars[i] == '_'
                    || (lang == Language::Css && chars[i] == '-'))
            {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            if kws.contains(&word.as_str()) {
                spans.push(HighlightSpan {
                    char_start: start,
                    char_end: i,
                    kind: TokenKind::Keyword,
                });
            }
            continue;
        }
        i += 1;
    }
    spans
}
