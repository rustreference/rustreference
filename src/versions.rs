//! Files for a directory holding several generated sites (one per version):
//! `versions.js` (read by every page's version selector), `versions.html` (the list),
//! and `index.html`, which sends visitors to the newest stable version.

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
    channel: String,
    edition: u32,
    approximated: bool,
    unstable: bool,
}

fn version_key(v: &str) -> (u32, u32, u32) {
    let mut it = v.split('.').map(|x| x.parse().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

fn read_entries(dir: &Path) -> Result<Vec<Entry>> {
    let editions = crate::editions::EditionTable::builtin();
    let mut entries = vec![];
    for e in fs::read_dir(dir)?.flatten() {
        let Ok(text) = fs::read_to_string(e.path().join("rustref.json")) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        let rust = v["rust"].as_str().unwrap_or("").to_string();
        let version = v["version"].as_str().unwrap_or("").to_string();
        // Sites built before these fields existed: infer them.
        let channel = v["channel"].as_str().map(str::to_string).unwrap_or_else(|| {
            if rust.starts_with("nightly") {
                "nightly".into()
            } else if rust.starts_with("beta") {
                "beta".into()
            } else {
                "stable".into()
            }
        });
        let edition = v["edition"].as_u64().map(|e| e as u32).unwrap_or_else(|| {
            crate::dist::Version::parse(&version).map(|v| editions.edition_of(v)).unwrap_or(2015)
        });
        entries.push(Entry {
            dir: e.file_name().to_string_lossy().to_string(),
            rust,
            version,
            date: v["date"].as_str().unwrap_or("").to_string(),
            channel,
            edition,
            approximated: v["approximated"].as_bool().unwrap_or(false),
            unstable: v["include_unstable"].as_bool().unwrap_or(false),
        });
    }
    // Pre-releases first (they are newest), then stable releases newest first.
    entries.sort_by(|a, b| {
        (a.channel == "stable")
            .cmp(&(b.channel == "stable"))
            .then(version_key(&b.version).cmp(&version_key(&a.version)))
            .then(b.date.cmp(&a.date))
    });
    Ok(entries)
}

/// Writes `index.html`, `versions.html` and `versions.js` into `dir`, covering every
/// site in it (found by their `rustref.json`). Returns the number of sites listed.
pub fn write_index(dir: &Path) -> Result<usize> {
    let entries = read_entries(dir)?;
    if entries.is_empty() {
        return Ok(0);
    }
    let default = entries.iter().find(|e| e.channel == "stable").unwrap_or(&entries[0]);

    let sites: Vec<_> = entries
        .iter()
        .map(|e| {
            serde_json::json!({
                "dir": e.dir, "rust": e.rust, "version": e.version, "date": e.date,
                "channel": e.channel, "edition": e.edition,
            })
        })
        .collect();
    let js = serde_json::json!({ "default": default.dir, "sites": sites });
    fs::write(dir.join("versions.js"), format!("window.RR_VERSIONS = {js};\n"))?;

    let mut rows = String::new();
    for e in &entries {
        let mut notes = vec![];
        if e.dir == default.dir {
            notes.push("latest stable");
        }
        if e.channel != "stable" {
            notes.push("pre-release");
        }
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
            ed = e.edition,
            notes = notes.join("; ")
        ));
    }
    let list = format!(
        r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>rustreference - versions</title><style>{STYLE}</style></head>
<body>
<div id="rr-head"><div id="rr-head-first"><a id="rr-logo" href="index.html"><span class="rr-logo-main">rust</span><span class="rr-logo-dom">reference</span></a></div></div>
<div id="rr-content" style="border-top:1px solid #a7d7f9">
<h1 class="firstHeading">Rust reference: available versions</h1>
<p>Each version documents the language and standard library as they were in that release. The newest
edition column says which edition was current; pick the last release of an edition to read the
documentation as it stood for that edition.</p>
<table class="rr-grid"><thead><tr><th>Version</th><th>Release date</th><th>Newest edition</th><th>Notes</th></tr></thead><tbody>
{rows}</tbody></table>
<div id="rr-download" hidden>
<h3>Download for offline use</h3>
<p>All the versions above are available as one archive: <a id="rr-download-link"><b>rustreference.tar.gz</b></a>
(<span id="rr-download-size"></span>).</p>
<p>Unpack it anywhere, for example with <code>tar -xzf rustreference.tar.gz</code>, and open
<code>rustreference/index.html</code> in a browser. It works straight from the disk, without a web server
or network connection.</p>
</div>
</div>
<script>
// download.js (written by `rustref publish --archive`) holds the archive's name and sizes;
// without it (e.g. in the unpacked copy) the download section stays hidden.
function rrShowDownload() {{
  var d = window.RR_DOWNLOAD;
  if (!d) return;
  function mb(n) {{ return n >= 1e9 ? (n / 1e9).toFixed(1) + " GB" : n >= 1e6 ? (n / 1e6).toFixed(1) + " MB" : Math.round(n / 1e3) + " kB"; }}
  document.getElementById("rr-download-link").href = d.file;
  document.getElementById("rr-download-size").textContent =
    mb(d.bytes) + " download; " + mb(d.unpacked) + " and " + d.files.toLocaleString("en-US") + " files once unpacked";
  document.getElementById("rr-download").hidden = false;
}}
</script>
<script src="download.js" onload="rrShowDownload()"></script>
</body></html>
"#
    );
    fs::write(dir.join("versions.html"), list)?;

    let target = format!("{}/index.html", default.dir);
    let index = format!(
        r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<title>rustreference</title>
<meta http-equiv="refresh" content="0; url={t}">
<link rel="canonical" href="{t}">
<script>location.replace("{t}" + location.hash);</script>
</head>
<body><p>Opening <a href="{t}">Rust {rust}</a> (latest stable). Other versions: <a href="versions.html">all versions</a>.</p></body></html>
"#,
        t = esc(&target),
        rust = esc(&default.rust)
    );
    fs::write(dir.join("index.html"), index)?;
    Ok(entries.len())
}

/// The default (latest stable) version of a published site.
pub struct Deployed {
    pub rust: String,
    pub edition: u32,
}

/// Reads `versions.js` from a published site, given as a URL or a local directory.
/// `Ok(None)` when there is no such site (yet).
pub fn deployed(f: &crate::dist::Fetcher, site: &str) -> Result<Option<Deployed>> {
    let text = if site.starts_with("http://") || site.starts_with("https://") {
        let url = format!("{}/versions.js", site.trim_end_matches('/'));
        match f.get(&url)? {
            Some(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            None => return Ok(None),
        }
    } else {
        match fs::read_to_string(Path::new(site).join("versions.js")) {
            Ok(t) => t,
            Err(_) => return Ok(None),
        }
    };
    let json = text.split_once('=').map(|(_, j)| j.trim().trim_end_matches(';')).unwrap_or("");
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return Ok(None) };
    let default = v["default"].as_str().unwrap_or("");
    let Some(site) = v["sites"].as_array().and_then(|s| s.iter().find(|s| s["dir"] == default)) else {
        return Ok(None);
    };
    Ok(Some(Deployed {
        rust: site["rust"].as_str().unwrap_or("").to_string(),
        edition: site["edition"].as_u64().unwrap_or(0) as u32,
    }))
}
