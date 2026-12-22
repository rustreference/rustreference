//! Per-release pages from RELEASES.md, combined with the list of APIs each release
//! stabilized (computed from the `#[stable(since = ..)]` metadata of every item).

use crate::dist::Version;
use crate::editions::EditionTable;
use crate::layout::{h3, Frame};
use crate::markdown::{self, Resolve};
use crate::model::Db;
use crate::types::esc;
use std::collections::BTreeMap;

pub struct Release {
    pub version: Version,
    pub date: Option<String>,
    pub body: String,
}

impl Release {
    /// The Markdown of a `Name\n----` section (e.g. "Language", "Libraries").
    pub fn section(&self, name: &str) -> Option<String> {
        let lines: Vec<&str> = self.body.lines().collect();
        let is_rule = |l: &str| l.len() >= 3 && l.chars().all(|c| c == '-');
        let mut start = None;
        for i in 0..lines.len().saturating_sub(1) {
            if lines[i].trim().eq_ignore_ascii_case(name) && is_rule(lines[i + 1].trim()) {
                start = Some(i + 2);
                break;
            }
        }
        let start = start?;
        let mut end = lines.len();
        for i in start..lines.len().saturating_sub(1) {
            if !lines[i].trim().is_empty() && is_rule(lines[i + 1].trim()) {
                end = i;
                break;
            }
            if lines[i].trim_start().starts_with("<a id=") {
                end = i;
                break;
            }
        }
        let text = lines[start..end].join("\n").trim().to_string();
        (!text.is_empty()).then(|| markdown::with_defs(&text, &markdown::ref_defs(&self.body)))
    }
}

/// Splits RELEASES.md into releases, newest first.
pub fn parse(md: &str) -> Vec<Release> {
    let lines: Vec<&str> = md.lines().collect();
    let mut heads = vec![];
    for i in 0..lines.len().saturating_sub(1) {
        let l = lines[i].trim();
        let next = lines[i + 1].trim();
        if let Some(rest) = l.strip_prefix("Version ") {
            if next.starts_with("===") {
                let v = rest.split_whitespace().next().unwrap_or("");
                if v.contains('-') {
                    continue; // pre-1.0 alphas/betas
                }
                if let Some(ver) = Version::parse(v) {
                    let date = rest
                        .split('(')
                        .nth(1)
                        .map(|d| d.trim_end_matches(')').trim().to_string())
                        .filter(|d| d.len() == 10);
                    heads.push((i, ver, date));
                }
            }
        }
    }
    let mut out = vec![];
    for (n, (i, ver, date)) in heads.iter().enumerate() {
        let end = heads.get(n + 1).map(|h| h.0).unwrap_or(lines.len());
        let body = lines[i + 2..end].join("\n");
        out.push(Release { version: *ver, date: date.clone(), body });
    }
    out
}

/// Turns links to doc.rust-lang.org into local links when the page exists.
pub struct DocLinkResolver<'a> {
    pub exists: &'a dyn Fn(&str) -> bool,
}

impl Resolve for DocLinkResolver<'_> {
    fn resolve(&self, target: &str) -> Option<String> {
        let rest = target
            .strip_prefix("https://doc.rust-lang.org/")
            .or_else(|| target.strip_prefix("http://doc.rust-lang.org/"))?;
        let (first, after) = rest.split_once('/')?;
        let path = if first == "stable" || first == "beta" || first == "nightly" || Version::parse(first).is_some() && first.contains('.') {
            after
        } else {
            rest
        };
        let (p, frag) = match path.split_once('#') {
            Some((p, f)) => (p, format!("#{f}")),
            None => (path, String::new()),
        };
        let p = if p.ends_with('/') || p.is_empty() { format!("{p}index.html") } else { p.to_string() };
        (self.exists)(&p).then(|| format!("{p}{frag}"))
    }
    fn base_dir(&self) -> &str {
        ""
    }
}

pub fn release_url(v: &Version) -> String {
    format!("releases/{}.html", v)
}

fn api_list(apis: &[(String, String, &'static str)]) -> String {
    let mut o = String::from("<ul class=\"rr-apilist\">");
    for (path, url, kind) in apis {
        o.push_str(&format!(
            "<li><a href=\"@/{url}\"><code>{}</code></a> <span class=\"t-mark\">({kind})</span></li>",
            esc(path)
        ));
    }
    o.push_str("</ul>\n");
    o
}

pub fn pages(
    releases: &[Release],
    db: Option<&Db>,
    target: Version,
    editions: &EditionTable,
    exists: &dyn Fn(&str) -> bool,
) -> Vec<(String, Frame)> {
    let stab: BTreeMap<(u32, u32), Vec<(String, String, &'static str)>> = db.map(|d| d.stabilizations()).unwrap_or_default();
    let resolver = DocLinkResolver { exists };
    let all_bodies: String = releases.iter().map(|r| r.body.as_str()).collect::<Vec<_>>().join("\n");
    let global_defs = markdown::ref_defs(&all_bodies);
    let mut list: Vec<&Release> = releases.iter().filter(|r| r.version <= target || r.version.minor_key() == target.minor_key()).collect();
    list.sort_by(|a, b| b.version.cmp(&a.version));
    let mut out = vec![];
    for (i, r) in list.iter().enumerate() {
        let newer = i.checked_sub(1).map(|j| list[j]);
        let older = list.get(i + 1);
        let ed = editions.edition_of(r.version);
        let mut body = String::from("<table class=\"rr-grid\"><tbody>");
        body.push_str(&format!("<tr><th>Version</th><td>{}</td></tr>", r.version));
        if let Some(d) = &r.date {
            body.push_str(&format!("<tr><th>Released</th><td>{}</td></tr>", esc(d)));
        }
        body.push_str(&format!(
            "<tr><th>Newest edition</th><td><a href=\"@/editions/rust-{ed}.html\">Rust {ed}</a></td></tr>"
        ));
        if let Some(e) = editions.list.iter().find(|e| e.start.minor_key() == r.version.minor_key() && r.version.patch == 0) {
            body.push_str(&format!(
                "<tr><th>Edition</th><td>Stabilizes the <a href=\"@/editions/rust-{y}.html\">Rust {y}</a> edition</td></tr>",
                y = e.year
            ));
        }
        body.push_str("</tbody></table>\n");
        let mut nav = String::from("<p>");
        if let Some(o) = older {
            nav.push_str(&format!("&larr; <a href=\"@/{}\">Rust {}</a> ", release_url(&o.version), o.version.short()));
        }
        nav.push_str("· <a href=\"@/releases/index.html\">All releases</a> ·");
        if let Some(n) = newer {
            nav.push_str(&format!(" <a href=\"@/{}\">Rust {}</a> &rarr;", release_url(&n.version), n.version.short()));
        }
        nav.push_str("</p>\n");
        body.push_str(&nav);
        if r.version.patch == 0 {
            if let Some(apis) = stab.get(&r.version.minor_key()) {
                body.push_str(&h3(&format!("Stabilized APIs ({})", apis.len())));
                body.push_str(
                    "<p class=\"t-mark\">Computed from the stability metadata of the documented items (items and \
                     members whose <code>#[stable(since)]</code> is this release).</p>\n",
                );
                body.push_str(&api_list(apis));
            }
        }
        body.push_str(&h3("Release notes"));
        body.push_str(&format!(
            "<div class=\"rr-release-notes rr-docs\">{}</div>\n",
            markdown::render(&markdown::with_defs(&r.body, &global_defs), &resolver, 2)
        ));
        out.push((
            release_url(&r.version),
            Frame {
                title: format!("Rust {}", r.version.short()),
                heading: format!("Rust {}", r.version.short()),
                navbar: vec![
                    ("Rust".into(), Some("index.html".into())),
                    ("Releases".into(), Some("releases/index.html".into())),
                    (r.version.short(), None),
                ],
                body,
            },
        ));
    }
    // Index
    let mut body = String::from(
        "<p>Every Rust release, newest first. Stable releases ship every six weeks; editions are opt-in \
         sets of changes, and any release supports all editions up to the newest it knows about.</p>\n",
    );
    body.push_str("<table class=\"rr-grid\"><thead><tr><th>Version</th><th>Date</th><th>Newest edition</th><th>Stabilized APIs</th><th>Highlights</th></tr></thead><tbody>\n");
    for r in &list {
        let ed = editions.edition_of(r.version);
        let n = if r.version.patch == 0 {
            stab.get(&r.version.minor_key()).map(|l| l.len().to_string()).unwrap_or_default()
        } else {
            String::new()
        };
        let starts = editions
            .list
            .iter()
            .find(|e| e.start.minor_key() == r.version.minor_key() && r.version.patch == 0)
            .map(|e| format!("<b>Rust {} edition</b>", e.year))
            .unwrap_or_default();
        let cls = if r.version.minor_key() == target.minor_key() { " class=\"rr-current\"" } else { "" };
        body.push_str(&format!(
            "<tr{cls}><td><a href=\"@/{}\">{}</a></td><td>{}</td><td>Rust {ed}</td><td>{n}</td><td>{starts}</td></tr>\n",
            release_url(&r.version),
            r.version,
            esc(r.date.as_deref().unwrap_or(""))
        ));
    }
    body.push_str("</tbody></table>\n");
    out.push((
        "releases/index.html".into(),
        Frame {
            title: "Releases".into(),
            heading: "Rust releases".into(),
            navbar: vec![("Rust".into(), Some("index.html".into())), ("Releases".into(), None)],
            body,
        },
    ));
    out
}
