//! A landing page for a directory holding several generated sites (one per version).

use crate::layout::STYLE;
use crate::types::esc;
use anyhow::Result;
use std::fs;
use std::path::Path;

struct Entry {
    dir: String,
    rust: String,
    version: String,
    date: String,
    approximated: bool,
    unstable: bool,
}

fn version_key(v: &str) -> (u32, u32, u32) {
    let mut it = v.split('.').map(|x| x.parse().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

/// Writes `dir/index.html` listing every site in `dir` (found by their `rustref.json`).
/// Returns the number of sites listed.
pub fn write_index(dir: &Path) -> Result<usize> {
    let mut entries = vec![];
    for e in fs::read_dir(dir)?.flatten() {
        let meta = e.path().join("rustref.json");
        let Ok(text) = fs::read_to_string(&meta) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        entries.push(Entry {
            dir: e.file_name().to_string_lossy().to_string(),
            rust: v["rust"].as_str().unwrap_or("").to_string(),
            version: v["version"].as_str().unwrap_or("").to_string(),
            date: v["date"].as_str().unwrap_or("").to_string(),
            approximated: v["approximated"].as_bool().unwrap_or(false),
            unstable: v["include_unstable"].as_bool().unwrap_or(false),
        });
    }
    if entries.is_empty() {
        return Ok(0);
    }
    entries.sort_by(|a, b| version_key(&b.version).cmp(&version_key(&a.version)).then(b.date.cmp(&a.date)));
    let editions = crate::editions::EditionTable::builtin();
    let mut rows = String::new();
    for e in &entries {
        let ed = crate::dist::Version::parse(&e.version).map(|v| editions.edition_of(v)).unwrap_or(2015);
        let mut notes = vec![];
        if e.approximated {
            notes.push("API reconstructed from newer metadata");
        }
        if e.unstable {
            notes.push("includes unstable APIs");
        }
        rows.push_str(&format!(
            "<tr><td><a href=\"{dir}/index.html\">Rust {rust}</a></td><td>{date}</td><td>Rust {ed}</td><td>{notes}</td></tr>\n",
            dir = esc(&e.dir),
            rust = esc(&e.rust),
            date = esc(&e.date),
            notes = notes.join("; ")
        ));
    }
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>rustreference - versions</title><style>{STYLE}</style></head>
<body>
<div id="rr-head"><div id="rr-head-first"><span id="rr-logo"><span class="rr-logo-main">rust</span><span class="rr-logo-dom">reference</span></span></div></div>
<div id="rr-content" style="border-top:1px solid #a7d7f9">
<h1 class="firstHeading">Rust reference: available versions</h1>
<table class="rr-grid"><thead><tr><th>Version</th><th>Release date</th><th>Newest edition</th><th>Notes</th></tr></thead><tbody>
{rows}</tbody></table>
<p>Generate another with <code>rustref build &lt;version&gt;</code>.</p>
</div></body></html>
"#
    );
    fs::write(dir.join("index.html"), html)?;
    Ok(entries.len())
}
