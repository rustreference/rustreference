//! Edition pages, the counterpart of cppreference's "C++11", "C++17", ... pages:
//! what the edition changes (from the Edition Guide of the selected toolchain), plus
//! the language and library features that arrived while it was the newest edition
//! (from RELEASES.md and from stability metadata).

use crate::books::Book;
use crate::dist::Version;
use crate::layout::{h3, DscTable, Frame};
use crate::markdown;
use crate::model::Db;
use crate::releases::{release_url, DocLinkResolver, Release};
use crate::types::esc;
use anyhow::{anyhow, Result};

#[derive(Clone, Debug)]
pub struct Edition {
    pub year: u32,
    /// The first release that supports the edition on stable.
    pub start: Version,
}

#[derive(Clone, Debug)]
pub struct EditionTable {
    pub list: Vec<Edition>,
}

impl EditionTable {
    /// Known editions. Future ones can be added with `--edition-start YEAR=1.N`
    /// (or are picked up from the Edition Guide, see `discover`).
    pub fn builtin() -> Self {
        EditionTable {
            list: vec![
                Edition { year: 2015, start: Version::new(1, 0, 0) },
                Edition { year: 2018, start: Version::new(1, 31, 0) },
                Edition { year: 2021, start: Version::new(1, 56, 0) },
                Edition { year: 2024, start: Version::new(1, 85, 0) },
            ],
        }
    }

    pub fn set(&mut self, year: u32, start: Version) {
        self.list.retain(|e| e.year != year);
        self.list.push(Edition { year, start });
        self.list.sort_by_key(|e| e.year);
    }

    pub fn apply_override(&mut self, spec: &str) -> Result<()> {
        let (y, v) = spec.split_once('=').ok_or_else(|| anyhow!("expected YEAR=VERSION, got {spec:?}"))?;
        let year: u32 = y.trim().parse()?;
        let v = Version::parse(v).ok_or_else(|| anyhow!("bad version in {spec:?}"))?;
        self.set(year, v);
        Ok(())
    }

    pub fn get(&self, year: u32) -> Option<&Edition> {
        self.list.iter().find(|e| e.year == year)
    }

    pub fn next_after(&self, year: u32) -> Option<&Edition> {
        self.list.iter().filter(|e| e.year > year).min_by_key(|e| e.year)
    }

    pub fn years(&self) -> Vec<String> {
        self.list.iter().map(|e| e.year.to_string()).collect()
    }

    /// The newest edition available in a release.
    pub fn edition_of(&self, v: Version) -> u32 {
        self.list
            .iter()
            .filter(|e| e.start.minor_key() <= v.minor_key())
            .map(|e| e.year)
            .max()
            .unwrap_or(2015)
    }

    /// Adds editions whose stabilization RELEASES.md announces ("The 2024 Edition is now
    /// stable.", "This version marks the release of the 2018 edition") but the table does
    /// not list yet, starting at the release that announced them. Returns what was added.
    pub fn detect_from_releases(&mut self, releases: &[Release]) -> Vec<Edition> {
        let mut added = vec![];
        let mut ordered: Vec<&Release> = releases.iter().collect();
        ordered.sort_by_key(|r| r.version);
        for r in ordered {
            for year in announced_editions(&r.body) {
                if self.get(year).is_none() {
                    self.set(year, r.version);
                    added.push(Edition { year, start: r.version });
                }
            }
        }
        added
    }

    /// Editions described by an Edition Guide that the table does not know yet are
    /// added as "upcoming" (start version unknown: after the target release).
    pub fn discover(&mut self, guide: Option<&Book>, target: Version) {
        let Some(g) = guide else { return };
        for n in &g.toc {
            if let Some(y) = edition_year(&n.title) {
                if self.get(y).is_none() {
                    self.set(y, Version::new(target.major, target.minor + 1, 0));
                }
            }
        }
    }
}

fn edition_year(title: &str) -> Option<u32> {
    let t = title.trim();
    let rest = t.strip_prefix("Rust ")?;
    let y: u32 = rest.get(..4)?.parse().ok()?;
    (2015..2100).contains(&y).then_some(y)
}

fn ordinal(n: usize) -> String {
    match n {
        1 => "first".into(),
        2 => "second".into(),
        3 => "third".into(),
        4 => "fourth".into(),
        5 => "fifth".into(),
        6 => "sixth".into(),
        n => format!("{n}th"),
    }
}

pub fn edition_url(year: u32) -> String {
    format!("editions/rust-{year}.html")
}

pub struct EditionInput<'a> {
    pub table: &'a EditionTable,
    pub guide: Option<&'a Book>,
    pub releases: &'a [Release],
    pub db: Option<&'a Db>,
    pub target: Version,
    pub exists: &'a dyn Fn(&str) -> bool,
}

pub fn pages(inp: &EditionInput) -> Vec<(String, Frame)> {
    let mut out = vec![];
    let stab = inp.db.map(|d| d.stabilizations()).unwrap_or_default();
    let resolver = DocLinkResolver { exists: inp.exists };
    let current = inp.table.edition_of(inp.target);
    let visible: Vec<&Edition> = inp
        .table
        .list
        .iter()
        .filter(|e| e.start.minor_key() <= inp.target.minor_key() || guide_node(inp.guide, e.year).is_some())
        .collect();
    for (idx, ed) in visible.iter().enumerate() {
        let upcoming = ed.start.minor_key() > inp.target.minor_key();
        let next = inp.table.next_after(ed.year).filter(|n| n.start.minor_key() <= inp.target.minor_key());
        let last_minor = next.map(|n| n.start.minor - 1).unwrap_or(inp.target.minor);
        let start_rel = inp.releases.iter().find(|r| r.version == Version::new(1, ed.start.minor, 0));
        let mut body = String::new();
        // Intro
        let mut intro = format!("<p><b>Rust {}</b> is the {} edition of Rust", ed.year, ordinal(idx + 1));
        if upcoming {
            intro.push_str(". It is <b>not yet stable</b> in the selected toolchain; the changes below describe the edition as planned.");
        } else if ed.year == 2015 {
            intro.push_str(", the language as released in Rust 1.0");
            if let Some(d) = start_rel.and_then(|r| r.date.as_ref()) {
                intro.push_str(&format!(" ({})", esc(d)));
            }
            intro.push_str(". Code that does not select an edition is compiled as Rust 2015.");
        } else {
            intro.push_str(&format!(
                ". It became available on stable in <a href=\"@/{}\">Rust {}</a>",
                release_url(&Version::new(1, ed.start.minor, 0)),
                ed.start.short()
            ));
            if let Some(d) = start_rel.and_then(|r| r.date.as_ref()) {
                intro.push_str(&format!(" (released {})", esc(d)));
            }
            intro.push('.');
        }
        if !upcoming {
            match next {
                Some(n) => intro.push_str(&format!(
                    " It was the newest edition until Rust {} introduced <a href=\"@/{}\">Rust {}</a>.",
                    n.start.short(),
                    edition_url(n.year),
                    n.year
                )),
                None => intro.push_str(" It is the newest edition in the selected toolchain."),
            }
        }
        intro.push_str("</p>\n");
        body.push_str(&intro);
        body.push_str(&format!(
            "<p>Select it with <code>edition = \"{y}\"</code> in the <code>[package]</code> section of \
             <code>Cargo.toml</code>, or <code>rustc --edition {y}</code>. Crates of different editions \
             link together freely, and every new release keeps supporting all earlier editions.</p>\n",
            y = ed.year
        ));

        // Edition changes from the guide
        if let Some(node) = guide_node(inp.guide, ed.year) {
            let g = inp.guide.unwrap();
            if !node.children.is_empty() {
                body.push_str(&h3("Edition changes"));
                let mut t = DscTable::new();
                for c in &node.children {
                    let Some(h) = &c.href else { continue };
                    let summary = g.page(h).map(|p| p.summary.clone()).unwrap_or_default();
                    t.row(None, &format!("<a href=\"@/{}\">{}</a>", g.url(h), esc(&c.title)), "", &summary, "");
                }
                body.push_str(&t.finish());
            }
            if let Some(h) = &node.href {
                body.push_str(&format!(
                    "<p>See the <a href=\"@/{}\">Edition Guide chapter on Rust {}</a> for migration details.</p>\n",
                    g.url(h),
                    ed.year
                ));
            }
        }

        if !upcoming {
            let mut rels: Vec<&Release> = inp
                .releases
                .iter()
                .filter(|r| r.version.patch == 0 && r.version.minor >= ed.start.minor && r.version.minor <= last_minor && r.version <= inp.target)
                .collect();
            rels.sort_by_key(|r| r.version);
            // Language features
            let lang: Vec<(&Release, String)> = rels.iter().filter_map(|r| r.section("Language").map(|s| (*r, s))).collect();
            if !lang.is_empty() {
                body.push_str(&h3(&format!(
                    "Language features added while Rust {} was the newest edition",
                    ed.year
                )));
                body.push_str("<table class=\"rr-grid\"><thead><tr><th>Release</th><th>Language changes</th></tr></thead><tbody>\n");
                for (r, s) in lang {
                    body.push_str(&format!(
                        "<tr><td><a href=\"@/{}\">{}</a></td><td class=\"rr-docs\">{}</td></tr>\n",
                        release_url(&r.version),
                        r.version.short(),
                        markdown::render(&s, &resolver, 3)
                    ));
                }
                body.push_str("</tbody></table>\n");
            }
            // Library features
            let mut any = false;
            let mut lib = String::from("<table class=\"rr-grid\"><thead><tr><th>Release</th><th>Newly stabilized APIs</th></tr></thead><tbody>\n");
            for m in ed.start.minor..=last_minor {
                if let Some(apis) = stab.get(&(1, m)) {
                    any = true;
                    let mut items = String::new();
                    for (path, url, kind) in apis {
                        items.push_str(&format!(
                            "<li><a href=\"@/{url}\"><code>{}</code></a> <span class=\"t-mark\">({kind})</span></li>",
                            esc(path)
                        ));
                    }
                    // Unreleased versions (nightly) have no release page yet.
                    let v = Version::new(1, m, 0);
                    let label = if inp.releases.iter().any(|r| r.version == v) {
                        format!("<a href=\"@/{}\">1.{m}</a>", release_url(&v))
                    } else {
                        format!("1.{m} <span class=\"t-mark\">(unreleased)</span>")
                    };
                    lib.push_str(&format!(
                        "<tr><td>{label}</td><td><details class=\"rr-fold\"><summary>{} APIs</summary><ul class=\"rr-apilist\">{items}</ul></details></td></tr>\n",
                        apis.len()
                    ));
                }
            }
            lib.push_str("</tbody></table>\n");
            if any {
                body.push_str(&h3(&format!("Library features added while Rust {} was the newest edition", ed.year)));
                body.push_str(&lib);
            }
            if !rels.is_empty() {
                body.push_str(&h3("Releases"));
                let links: Vec<String> = rels
                    .iter()
                    .map(|r| format!("<a href=\"@/{}\">{}</a>", release_url(&r.version), r.version.short()))
                    .collect();
                body.push_str(&format!("<p>{}</p>\n", links.join(" · ")));
            }
        }
        body.push_str(&h3("See also"));
        let others: Vec<String> = visible
            .iter()
            .filter(|o| o.year != ed.year)
            .map(|o| format!("<a href=\"@/{}\">Rust {}</a>", edition_url(o.year), o.year))
            .collect();
        body.push_str(&format!("<p>Other editions: {} · <a href=\"@/editions/index.html\">Editions overview</a></p>\n", others.join(" · ")));
        let mark = if ed.year == current { " (current)" } else if upcoming { " (upcoming)" } else { "" };
        out.push((
            edition_url(ed.year),
            Frame {
                title: format!("Rust {}", ed.year),
                heading: format!("Rust {}{}", ed.year, mark),
                navbar: vec![
                    ("Rust".into(), Some("index.html".into())),
                    ("Editions".into(), Some("editions/index.html".into())),
                    (format!("Rust {}", ed.year), None),
                ],
                body,
            },
        ));
    }

    // Overview
    let mut body = String::new();
    if let Some(g) = inp.guide {
        if let Some(p) = g.pages.iter().find(|p| p.href.starts_with("editions/index")) {
            body.push_str(&p.summary);
            body.push_str(&format!("<p>More in the Edition Guide: <a href=\"@/{}\">What are editions?</a></p>\n", g.url(&p.href)));
        }
    }
    if body.is_empty() {
        body.push_str("<p>Editions let Rust make changes that would otherwise break existing code. Each crate opts into an edition; crates of different editions interoperate.</p>\n");
    }
    body.push_str("<table class=\"rr-grid\"><thead><tr><th>Edition</th><th>Stable since</th><th>Release date</th><th>Newest edition until</th><th>Changes</th></tr></thead><tbody>\n");
    for ed in &visible {
        let upcoming = ed.start.minor_key() > inp.target.minor_key();
        let date = inp
            .releases
            .iter()
            .find(|r| r.version == Version::new(1, ed.start.minor, 0) && !upcoming)
            .and_then(|r| r.date.clone())
            .unwrap_or_default();
        let until = inp
            .table
            .next_after(ed.year)
            .filter(|n| n.start.minor_key() <= inp.target.minor_key())
            .map(|n| format!("1.{}", n.start.minor - 1))
            .unwrap_or_else(|| if upcoming { "—".into() } else { "current".into() });
        let changes = guide_node(inp.guide, ed.year).map(|n| n.children.len()).unwrap_or(0);
        let cls = if ed.year == current { " class=\"rr-current\"" } else { "" };
        body.push_str(&format!(
            "<tr{cls}><td><a href=\"@/{}\">Rust {}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            edition_url(ed.year),
            ed.year,
            if upcoming { "not yet stable".into() } else { ed.start.short() },
            esc(&date),
            until,
            if changes > 0 { changes.to_string() } else { String::new() }
        ));
    }
    body.push_str("</tbody></table>\n");
    if let Some(g) = inp.guide {
        body.push_str(&h3("Edition Guide"));
        body.push_str(&format!("<div class=\"rr-toc\">{}</div>\n", g.toc_html(&g.toc)));
    }
    out.push((
        "editions/index.html".into(),
        Frame {
            title: "Editions".into(),
            heading: "Rust editions".into(),
            navbar: vec![("Rust".into(), Some("index.html".into())), ("Editions".into(), None)],
            body,
        },
    ));
    out
}

fn guide_node(guide: Option<&Book>, year: u32) -> Option<&crate::books::TocNode> {
    guide?.toc.iter().find(|n| edition_year(&n.title) == Some(year))
}

/// Edition years a release-notes body announces as stabilized.
fn announced_editions(body: &str) -> Vec<u32> {
    let mut years = vec![];
    for line in body.lines() {
        let l = line.to_ascii_lowercase();
        for (i, _) in l.match_indices("20") {
            let Some(y) = l.get(i..i + 4).and_then(|s| s.parse::<u32>().ok()) else { continue };
            let boundary = |c: Option<char>| c.map(|c| !c.is_ascii_alphanumeric()).unwrap_or(true);
            if !boundary(l[..i].chars().last()) || !boundary(l[i + 4..].chars().next()) {
                continue;
            }
            let announces = [
                format!("the {y} edition is now stable"),
                format!("rust {y} is now stable"),
                format!("the {y} edition of rust is now stable"),
                format!("release of the {y} edition"),
                format!("stabilize the {y} edition"),
            ]
            .iter()
            .any(|p| l.contains(p.as_str()));
            if announces && !years.contains(&y) {
                years.push(y);
            }
        }
    }
    years
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_edition_announcements() {
        assert_eq!(announced_editions("- [The 2024 Edition is now stable.](https://x)"), vec![2024]);
        assert_eq!(announced_editions("- 🎉 [This version marks the release of the 2018 edition of Rust.][54057] 🎉"), vec![2018]);
        assert_eq!(announced_editions("- [Stabilize the 2027 edition](https://x)"), vec![2027]);
        assert!(announced_editions("- [Stabilize `#![feature(let_chains)]` in the 2024 edition.](https://x)").is_empty());
        assert!(announced_editions("- [Fix the doctest-merging feature of the 2024 Edition.](https://x)").is_empty());
    }
}

#[cfg(test)]
mod real_notes {
    use super::*;

    /// Set RR_RELEASES_MD to a RELEASES.md to check detection against the real history.
    #[test]
    fn detects_known_editions_from_release_notes() {
        let Ok(path) = std::env::var("RR_RELEASES_MD") else { return };
        let md = std::fs::read_to_string(path).unwrap();
        let mut t = EditionTable { list: vec![] };
        let found: Vec<(u32, String)> =
            t.detect_from_releases(&crate::releases::parse(&md)).iter().map(|e| (e.year, e.start.short())).collect();
        for e in EditionTable::builtin().list.iter().filter(|e| e.year > 2015) {
            assert!(found.contains(&(e.year, e.start.short())), "expected Rust {} at {}, found {found:?}", e.year, e.start.short());
        }
        assert_eq!(found.len(), 3, "unexpected editions in {found:?}");
    }
}
