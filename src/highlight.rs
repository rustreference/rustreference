//! A small, dependency-free Rust syntax highlighter producing `<span class=..>` markup.

use crate::types::esc;

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false",
    "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
    "return", "safe", "self", "Self", "static", "struct", "super", "trait", "true", "type", "union", "unsafe",
    "use", "where", "while", "yield", "macro_rules", "try", "raw",
];

const PRIMS: &[&str] = &[
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128",
    "isize", "f16", "f32", "f64", "f128",
];

fn span(class: &str, text: &str, out: &mut String) {
    out.push_str("<span class=\"");
    out.push_str(class);
    out.push_str("\">");
    out.push_str(&esc(text));
    out.push_str("</span>");
}

pub fn highlight(src: &str) -> String {
    let b: Vec<char> = src.chars().collect();
    let n = b.len();
    let mut out = String::with_capacity(src.len() * 2);
    let mut i = 0;
    let text = |a: usize, z: usize| -> String { b[a..z].iter().collect() };
    while i < n {
        let c = b[i];
        // comments
        if c == '/' && i + 1 < n && b[i + 1] == '/' {
            let st = i;
            while i < n && b[i] != '\n' {
                i += 1;
            }
            let t = text(st, i);
            let cls = if t.starts_with("///") || t.starts_with("//!") { "doccom" } else { "com" };
            span(cls, &t, &mut out);
            continue;
        }
        if c == '/' && i + 1 < n && b[i + 1] == '*' {
            let st = i;
            let mut depth = 0;
            while i < n {
                if b[i] == '/' && i + 1 < n && b[i + 1] == '*' {
                    depth += 1;
                    i += 2;
                } else if b[i] == '*' && i + 1 < n && b[i + 1] == '/' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            span("com", &text(st, i.min(n)), &mut out);
            continue;
        }
        // raw strings r"..", r#".."#, br#".."#, cr".."
        if (c == 'r' || ((c == 'b' || c == 'c') && i + 1 < n && b[i + 1] == 'r'))
            && {
                let mut j = if c == 'r' { i + 1 } else { i + 2 };
                while j < n && b[j] == '#' {
                    j += 1;
                }
                j < n && b[j] == '"'
            }
            && (i == 0 || !(b[i - 1].is_alphanumeric() || b[i - 1] == '_'))
        {
            let st = i;
            let mut j = if c == 'r' { i + 1 } else { i + 2 };
            let mut hashes = 0;
            while b[j] == '#' {
                hashes += 1;
                j += 1;
            }
            j += 1;
            loop {
                if j >= n {
                    break;
                }
                if b[j] == '"' && (0..hashes).all(|h| j + 1 + h < n && b[j + 1 + h] == '#') {
                    j += 1 + hashes;
                    break;
                }
                j += 1;
            }
            i = j.min(n);
            span("str", &text(st, i), &mut out);
            continue;
        }
        // strings
        if c == '"' || ((c == 'b' || c == 'c') && i + 1 < n && b[i + 1] == '"' && (i == 0 || !b[i - 1].is_alphanumeric())) {
            let st = i;
            i += if c == '"' { 1 } else { 2 };
            while i < n && b[i] != '"' {
                if b[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i = (i + 1).min(n);
            span("str", &text(st, i), &mut out);
            continue;
        }
        // chars vs lifetimes
        if c == '\'' || (c == 'b' && i + 1 < n && b[i + 1] == '\'') {
            let st = i;
            let j = if c == 'b' { i + 1 } else { i };
            // char literal: 'x' or '\n' or '\u{..}'
            if j + 2 < n && b[j + 1] == '\\' {
                let mut k = j + 2;
                while k < n && b[k] != '\'' && k - j < 12 {
                    k += 1;
                }
                if k < n && b[k] == '\'' {
                    i = k + 1;
                    span("str", &text(st, i), &mut out);
                    continue;
                }
            } else if j + 2 < n && b[j + 2] == '\'' {
                i = j + 3;
                span("str", &text(st, i), &mut out);
                continue;
            }
            if c == '\'' {
                let mut k = i + 1;
                while k < n && (b[k].is_alphanumeric() || b[k] == '_') {
                    k += 1;
                }
                if k > i + 1 {
                    i = k;
                    span("lt", &text(st, i), &mut out);
                    continue;
                }
            }
        }
        // attributes
        if c == '#' && i + 1 < n && (b[i + 1] == '[' || (b[i + 1] == '!' && i + 2 < n && b[i + 2] == '[')) {
            let st = i;
            let mut depth = 0;
            while i < n {
                if b[i] == '[' {
                    depth += 1;
                } else if b[i] == ']' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                } else if b[i] == '\n' && depth == 0 {
                    break;
                }
                i += 1;
            }
            span("attr", &text(st, i), &mut out);
            continue;
        }
        // numbers
        if c.is_ascii_digit() {
            let st = i;
            while i < n && (b[i].is_alphanumeric() || b[i] == '_' || (b[i] == '.' && i + 1 < n && b[i + 1].is_ascii_digit())) {
                i += 1;
            }
            span("num", &text(st, i), &mut out);
            continue;
        }
        // identifiers
        if c.is_alphabetic() || c == '_' {
            let st = i;
            while i < n && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            let w = text(st, i);
            if i < n && b[i] == '!' && !(i + 1 < n && b[i + 1] == '=') && w != "macro_rules" {
                i += 1;
                span("mac", &format!("{w}!"), &mut out);
            } else if KEYWORDS.contains(&w.as_str()) {
                span("kw", &w, &mut out);
            } else if PRIMS.contains(&w.as_str()) {
                span("prim", &w, &mut out);
            } else if w.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)
                && w.chars().any(|c| c.is_lowercase())
            {
                span("ty", &w, &mut out);
            } else if i < n && b[i] == '(' && st > 0 && {
                // name after `fn`
                let before: String = b[st.saturating_sub(3)..st].iter().collect();
                before == "fn "
            } {
                span("fnname", &w, &mut out);
            } else {
                out.push_str(&esc(&w));
            }
            continue;
        }
        let mut tmp = [0u8; 4];
        out.push_str(&esc(c.encode_utf8(&mut tmp)));
        i += 1;
    }
    out
}

/// Prepares a doc-comment code block: removes rustdoc's hidden `# ` lines.
pub fn strip_hidden_lines(code: &str) -> String {
    let mut out = Vec::new();
    for line in code.lines() {
        let t = line.trim_start();
        if t == "#" || t.starts_with("# ") {
            continue;
        }
        if let Some(rest) = t.strip_prefix("##") {
            let indent = &line[..line.len() - t.len()];
            out.push(format!("{indent}#{rest}"));
            continue;
        }
        out.push(line.to_string());
    }
    while out.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
        out.pop();
    }
    out.join("\n")
}
