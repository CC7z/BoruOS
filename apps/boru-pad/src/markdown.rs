//! Full Markdown AST parser (headings, tables, task lists, nested/ordered lists,
//! strikethrough, links, code blocks), Pango markup emitter, task toggle, and HTML export.

use boru_ui_rs::tokens::load_palette;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdSpan {
    Text(String),
    Code(String),
    Bold(String),
    Italic(String),
    BoldItalic(String),
    Strike(String),
    Link { label: String, url: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdBlock {
    Heading {
        level: u8,
        spans: Vec<MdSpan>,
    },
    Paragraph {
        spans: Vec<MdSpan>,
    },
    CodeBlock {
        lang: String,
        code: String,
    },
    BlockQuote {
        spans: Vec<MdSpan>,
    },
    ListItem {
        ordered: bool,
        number: usize,
        indent: usize,
        task: Option<bool>,
        line_idx: usize,
        spans: Vec<MdSpan>,
    },
    Table {
        headers: Vec<Vec<MdSpan>>,
        rows: Vec<Vec<Vec<MdSpan>>>,
    },
    Hr,
}

fn push_text(out: &mut Vec<MdSpan>, s: &str) {
    if s.is_empty() {
        return;
    }
    if let Some(MdSpan::Text(last)) = out.last_mut() {
        last.push_str(s);
    } else {
        out.push(MdSpan::Text(s.to_string()));
    }
}

/// Single-pass inline Markdown parser respecting backtick code before formatting delimiters.
pub fn parse_inline_spans(text: &str) -> Vec<MdSpan> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut i = 0usize;

    while i < chars.len() {
        // Inline code first: prevents `*`, `_`, `~` inside code from misparsing
        if chars[i] == '`' {
            if let Some(rel) = chars[i + 1..].iter().position(|&c| c == '`') {
                push_text(&mut out, &buf);
                buf.clear();
                let code: String = chars[i + 1..i + 1 + rel].iter().collect();
                out.push(MdSpan::Code(code));
                i = i + 1 + rel + 1;
                continue;
            }
        }
        // Bold italic ***...***
        if i + 2 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' && chars[i + 2] == '*' {
            if let Some(rel) = find_seq(&chars[i + 3..], &['*', '*', '*']) {
                push_text(&mut out, &buf);
                buf.clear();
                let inner: String = chars[i + 3..i + 3 + rel].iter().collect();
                out.push(MdSpan::BoldItalic(inner));
                i = i + 3 + rel + 3;
                continue;
            }
        }
        // Bold **...**
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            if let Some(rel) = find_seq(&chars[i + 2..], &['*', '*']) {
                push_text(&mut out, &buf);
                buf.clear();
                let inner: String = chars[i + 2..i + 2 + rel].iter().collect();
                out.push(MdSpan::Bold(inner));
                i = i + 2 + rel + 2;
                continue;
            }
        }
        // Strikethrough ~~...~~
        if i + 1 < chars.len() && chars[i] == '~' && chars[i + 1] == '~' {
            if let Some(rel) = find_seq(&chars[i + 2..], &['~', '~']) {
                push_text(&mut out, &buf);
                buf.clear();
                let inner: String = chars[i + 2..i + 2 + rel].iter().collect();
                out.push(MdSpan::Strike(inner));
                i = i + 2 + rel + 2;
                continue;
            }
        }
        // Italic *...*
        if chars[i] == '*' {
            if let Some(rel) = chars[i + 1..].iter().position(|&c| c == '*') {
                if rel > 0 && chars[i + 1] != ' ' {
                    push_text(&mut out, &buf);
                    buf.clear();
                    let inner: String = chars[i + 1..i + 1 + rel].iter().collect();
                    out.push(MdSpan::Italic(inner));
                    i = i + 1 + rel + 1;
                    continue;
                }
            }
        }
        // Link [label](url)
        if chars[i] == '[' {
            if let Some(cb) = chars[i + 1..].iter().position(|&c| c == ']') {
                let after = i + 1 + cb + 1;
                if after < chars.len() && chars[after] == '(' {
                    if let Some(cp) = chars[after + 1..].iter().position(|&c| c == ')') {
                        push_text(&mut out, &buf);
                        buf.clear();
                        let label: String = chars[i + 1..i + 1 + cb].iter().collect();
                        let url: String = chars[after + 1..after + 1 + cp].iter().collect();
                        out.push(MdSpan::Link { label, url });
                        i = after + 1 + cp + 1;
                        continue;
                    }
                }
            }
        }
        buf.push(chars[i]);
        i += 1;
    }
    push_text(&mut out, &buf);
    out
}

fn find_seq(slice: &[char], pat: &[char]) -> Option<usize> {
    if pat.is_empty() || slice.len() < pat.len() {
        return None;
    }
    (0..=slice.len() - pat.len()).find(|&idx| &slice[idx..idx + pat.len()] == pat)
}

fn split_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    inner.split('|').map(|c| c.trim().to_string()).collect()
}

fn is_table_separator(line: &str) -> bool {
    let cells = split_table_row(line);
    if cells.is_empty() || !line.contains('-') {
        return false;
    }
    cells.iter().all(|c| {
        let t = c.trim();
        !t.is_empty() && t.chars().all(|ch| matches!(ch, '-' | ':' | ' '))
    })
}

fn parse_list_line(line: &str) -> Option<(bool, usize, usize, Option<bool>, String)> {
    let leading_spaces = line.chars().take_while(|&c| c == ' ' || c == '\t').count();
    let indent = leading_spaces / 2;
    let rest = line.trim_start();

    // Unordered list / task item
    for prefix in ["- ", "* ", "+ "] {
        if let Some(body) = rest.strip_prefix(prefix) {
            if let Some(tb) = body.strip_prefix("[ ] ") {
                return Some((false, 0, indent, Some(false), tb.to_string()));
            }
            if let Some(tb) = body.strip_prefix("[x] ").or_else(|| body.strip_prefix("[X] ")) {
                return Some((false, 0, indent, Some(true), tb.to_string()));
            }
            if body == "[ ]" {
                return Some((false, 0, indent, Some(false), String::new()));
            }
            if body == "[x]" || body == "[X]" {
                return Some((false, 0, indent, Some(true), String::new()));
            }
            return Some((false, 0, indent, None, body.to_string()));
        }
    }

    // Ordered list: `1. text`
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() {
        let after = &rest[digits.len()..];
        if let Some(body) = after.strip_prefix(". ") {
            let num = digits.parse::<usize>().unwrap_or(1);
            return Some((true, num, indent, None, body.to_string()));
        }
    }
    None
}

fn is_hr_line(trimmed: &str) -> bool {
    matches!(trimmed, "---" | "***" | "___")
        || (trimmed.len() >= 3 && trimmed.chars().all(|c| c == '-'))
        || (trimmed.len() >= 3 && trimmed.chars().all(|c| c == '*'))
}

pub fn parse_markdown(src: &str) -> Vec<MdBlock> {
    let lines: Vec<&str> = src.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        // Fenced code block
        if let Some(rest) = trimmed.strip_prefix("```") {
            let lang = rest.trim().to_string();
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            blocks.push(MdBlock::CodeBlock {
                lang,
                code: code_lines.join("\n"),
            });
            continue;
        }

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        if is_hr_line(trimmed) {
            blocks.push(MdBlock::Hr);
            i += 1;
            continue;
        }

        // Heading H1–H6
        let hashes = line.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) {
            let rest = &line[hashes..];
            if let Some(title) = rest.strip_prefix(' ') {
                blocks.push(MdBlock::Heading {
                    level: hashes as u8,
                    spans: parse_inline_spans(title.trim()),
                });
                i += 1;
                continue;
            }
        }

        // Pipe table (header row + separator row)
        if trimmed.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1]) {
            let headers = split_table_row(line)
                .into_iter()
                .map(|c| parse_inline_spans(&c))
                .collect();
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim().contains('|') && !lines[i].trim().is_empty() {
                let row = split_table_row(lines[i])
                    .into_iter()
                    .map(|c| parse_inline_spans(&c))
                    .collect();
                rows.push(row);
                i += 1;
            }
            blocks.push(MdBlock::Table { headers, rows });
            continue;
        }

        // Blockquote (group contiguous `> ` lines)
        if trimmed.starts_with("> ") || trimmed == ">" {
            let mut q_lines = Vec::new();
            while i < lines.len() {
                let lt = lines[i].trim();
                if let Some(rest) = lt.strip_prefix("> ") {
                    q_lines.push(rest);
                    i += 1;
                } else if lt == ">" {
                    q_lines.push("");
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(MdBlock::BlockQuote {
                spans: parse_inline_spans(&q_lines.join("\n")),
            });
            continue;
        }

        // List or task item
        if let Some((ordered, number, indent, task, body)) = parse_list_line(line) {
            blocks.push(MdBlock::ListItem {
                ordered,
                number,
                indent,
                task,
                line_idx: i,
                spans: parse_inline_spans(&body),
            });
            i += 1;
            continue;
        }

        // Paragraph
        let mut p_lines = vec![line];
        i += 1;
        while i < lines.len() {
            let next = lines[i];
            let nt = next.trim();
            if nt.is_empty()
                || nt.starts_with("```")
                || nt.starts_with("> ")
                || is_hr_line(nt)
                || parse_list_line(next).is_some()
                || ((1..=6).contains(&next.chars().take_while(|&c| c == '#').count())
                    && next.trim_start_matches('#').starts_with(' '))
                || (nt.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1]))
            {
                break;
            }
            p_lines.push(next);
            i += 1;
        }
        blocks.push(MdBlock::Paragraph {
            spans: parse_inline_spans(&p_lines.join("\n")),
        });
    }

    blocks
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
    out
}

pub fn spans_to_pango(spans: &[MdSpan]) -> String {
    let mut out = String::new();
    for sp in spans {
        match sp {
            MdSpan::Text(t) => out.push_str(&xml_escape(t)),
            MdSpan::Code(c) => {
                out.push_str("<tt>");
                out.push_str(&xml_escape(c));
                out.push_str("</tt>");
            }
            MdSpan::Bold(b) => {
                out.push_str("<b>");
                out.push_str(&xml_escape(b));
                out.push_str("</b>");
            }
            MdSpan::Italic(it) => {
                out.push_str("<i>");
                out.push_str(&xml_escape(it));
                out.push_str("</i>");
            }
            MdSpan::BoldItalic(bi) => {
                out.push_str("<b><i>");
                out.push_str(&xml_escape(bi));
                out.push_str("</i></b>");
            }
            MdSpan::Strike(s) => {
                out.push_str("<s>");
                out.push_str(&xml_escape(s));
                out.push_str("</s>");
            }
            MdSpan::Link { label, url } => {
                out.push_str("<a href=\"");
                out.push_str(&xml_escape(url));
                out.push_str("\">");
                out.push_str(&xml_escape(label));
                out.push_str("</a>");
            }
        }
    }
    out
}

fn spans_to_html(spans: &[MdSpan]) -> String {
    let mut out = String::new();
    for sp in spans {
        match sp {
            MdSpan::Text(t) => out.push_str(&xml_escape(t)),
            MdSpan::Code(c) => {
                out.push_str("<code>");
                out.push_str(&xml_escape(c));
                out.push_str("</code>");
            }
            MdSpan::Bold(b) => {
                out.push_str("<strong>");
                out.push_str(&xml_escape(b));
                out.push_str("</strong>");
            }
            MdSpan::Italic(it) => {
                out.push_str("<em>");
                out.push_str(&xml_escape(it));
                out.push_str("</em>");
            }
            MdSpan::BoldItalic(bi) => {
                out.push_str("<strong><em>");
                out.push_str(&xml_escape(bi));
                out.push_str("</em></strong>");
            }
            MdSpan::Strike(s) => {
                out.push_str("<del>");
                out.push_str(&xml_escape(s));
                out.push_str("</del>");
            }
            MdSpan::Link { label, url } => {
                out.push_str("<a href=\"");
                out.push_str(&xml_escape(url));
                out.push_str("\">");
                out.push_str(&xml_escape(label));
                out.push_str("</a>");
            }
        }
    }
    out
}

/// Toggles `[ ]` <-> `[x]` on the given 0-based line index in Markdown source.
pub fn toggle_task_on_line(markdown: &str, line_idx: usize, checked: bool) -> Option<String> {
    let mut lines: Vec<String> = markdown.split('\n').map(|s| s.to_string()).collect();
    let line = lines.get_mut(line_idx)?;
    let target = if checked { "[x]" } else { "[ ]" };
    for old in ["[ ]", "[x]", "[X]"] {
        if let Some(pos) = line.find(old) {
            line.replace_range(pos..pos + 3, target);
            return Some(lines.join("\n"));
        }
    }
    None
}

/// Exports Markdown into a standalone Börü OS v2.0 matte HTML5 document.
pub fn export_markdown_to_html(title: &str, markdown: &str, dark_mode: bool) -> String {
    let p = load_palette(if dark_mode { "dark" } else { "light" });
    let blocks = parse_markdown(markdown);
    let mut body = String::new();
    let mut in_list = false;

    for blk in &blocks {
        if !matches!(blk, MdBlock::ListItem { .. }) && in_list {
            body.push_str("</ul>\n");
            in_list = false;
        }
        match blk {
            MdBlock::Heading { level, spans } => {
                let lv = (*level).clamp(1, 6);
                body.push_str(&format!("<h{lv}>{}</h{lv}>\n", spans_to_html(spans)));
            }
            MdBlock::Paragraph { spans } => {
                let html = spans_to_html(spans).replace('\n', "<br>");
                body.push_str(&format!("<p>{html}</p>\n"));
            }
            MdBlock::CodeBlock { lang, code } => {
                let l_tag = if lang.is_empty() {
                    String::new()
                } else {
                    format!("<div class=\"lang\">{}</div>", xml_escape(lang))
                };
                body.push_str(&format!(
                    "<div class=\"codewrap\">{l_tag}<pre><code>{}</code></pre></div>\n",
                    xml_escape(code)
                ));
            }
            MdBlock::BlockQuote { spans } => {
                let html = spans_to_html(spans).replace('\n', "<br>");
                body.push_str(&format!("<blockquote>{html}</blockquote>\n"));
            }
            MdBlock::ListItem {
                ordered,
                number,
                indent,
                task,
                spans,
                ..
            } => {
                if !in_list {
                    body.push_str("<ul>\n");
                    in_list = true;
                }
                let pad = indent * 20;
                let prefix: String = if let Some(done) = task {
                    if *done {
                        "<span class=\"chk done\">☑</span> ".into()
                    } else {
                        "<span class=\"chk\">☐</span> ".into()
                    }
                } else if *ordered {
                    return_ordered_prefix(*number)
                } else {
                    "• ".into()
                };
                body.push_str(&format!(
                    "<li style=\"margin-left:{pad}px\">{prefix}{}</li>\n",
                    spans_to_html(spans)
                ));
            }
            MdBlock::Table { headers, rows } => {
                body.push_str("<table><thead><tr>");
                for h in headers {
                    body.push_str(&format!("<th>{}</th>", spans_to_html(h)));
                }
                body.push_str("</tr></thead><tbody>");
                for r in rows {
                    body.push_str("<tr>");
                    for cell in r {
                        body.push_str(&format!("<td>{}</td>", spans_to_html(cell)));
                    }
                    body.push_str("</tr>");
                }
                body.push_str("</tbody></table>\n");
            }
            MdBlock::Hr => body.push_str("<hr>\n"),
        }
    }
    if in_list {
        body.push_str("</ul>\n");
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="tr">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
body {{ background:{canvas}; color:{text}; font-family:"IBM Plex Sans","Liberation Sans",sans-serif; font-size:15px; line-height:1.6; margin:0; padding:36px 24px; }}
main {{ max-width:820px; margin:0 auto; background:{surface}; border:none; border-radius:20px; padding:32px 38px; }}
h1,h2,h3,h4 {{ color:{text}; letter-spacing:-0.015em; }}
code,pre {{ font-family:"JetBrains Mono","IBM Plex Mono",monospace; }}
code {{ background:{input}; padding:2px 6px; border-radius:6px; }}
.codewrap {{ background:{input}; border-radius:12px; padding:12px 16px; margin:14px 0; overflow-x:auto; }}
.codewrap pre {{ margin:0; }}
.codewrap .lang {{ font-size:11px; font-weight:700; color:{muted}; margin-bottom:6px; text-transform:uppercase; }}
blockquote {{ background:{input}; border:none; border-radius:12px; padding:10px 16px; margin:12px 0; color:{muted}; }}
ul {{ list-style:none; padding-left:0; }}
li {{ margin:5px 0; }}
.chk.done {{ color:{ok}; }}
table {{ width:100%; border-collapse:separate; border-spacing:6px; margin:14px 0; }}
th {{ background:{input}; border:none; border-radius:8px; padding:8px 12px; text-align:left; }}
td {{ background:{canvas}; border:none; border-radius:8px; padding:8px 12px; }}
hr {{ border:none; height:2px; background:{input}; border-radius:9999px; margin:20px 0; }}
a {{ color:{info}; }}
</style>
</head>
<body>
<main>
{body}
</main>
</body>
</html>
"#,
        title = xml_escape(title),
        canvas = p.canvas,
        surface = p.surface,
        input = p.input,
        text = p.text,
        muted = p.muted,
        ok = p.ok,
        info = p.info,
        body = body,
    )
}

fn return_ordered_prefix(n: usize) -> String {
    format!("<strong>{n}.</strong> ")
}
