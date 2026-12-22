//! Builds the whole static site for one resolved Rust version.

use crate::books::{self, Book};
use crate::catalog::{self, Catalog};
use crate::dist::{self, Fetcher, Resolved, Version};
use crate::editions::{self, EditionInput, EditionTable};
use crate::json::{Crate, Kind};
use crate::layout::{self, render_page, Frame, SiteInfo};
use crate::model::{self, Db, Options};
use crate::pages::Renderer;
use crate::releases;
use crate::types::esc;
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct BuildConfig {
    pub out: PathBuf,
    pub include_unstable: bool,
    pub exclude: Vec<String>,
    pub json_dir: Option<PathBuf>,
    pub docs_dir: Option<PathBuf>,
    pub releases_file: Option<PathBuf>,
    pub no_releases: bool,
    pub editions: EditionTable,
}

fn write(out: &Path, url: &str, html: &str) -> Result<()> {
    let p = out.join(url);
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    fs::write(&p, html).with_context(|| format!("writing {}", p.display()))
}

/// Fetches (or finds) inputs and builds the site.
pub fn build(f: &Fetcher, res: &Resolved, cfg: &BuildConfig) -> Result<()> {
    let t0 = Instant::now();
    eprintln!("Building documentation for Rust {} ({})", res.label, res.date);

    // ---- rustdoc JSON ------------------------------------------------------
    let json_dir = match &cfg.json_dir {
        Some(d) => Some(d.clone()),
        None => match &res.json_url {
            Some(url) => {
                let dest = f.cache.join("json").join(&res.json_label);
                dist::extract_tarball(f, url, &dest, "share/doc/rust/json/", &[""])?;
                Some(dest)
            }
            None => {
                eprintln!("  warning: no rustdoc JSON available; the library reference will be empty");
                None
            }
        },
    };

    // ---- rendered books -------------------------------------------------------
    let docs_dir = match &cfg.docs_dir {
        Some(d) => Some(d.clone()),
        None => match &res.docs_url {
            Some(url) => {
                let dest = f.cache.join("docs").join(&res.label);
                dist::extract_tarball(f, url, &dest, "share/doc/rust/html/", &["reference/", "edition-guide/", "reference.html"])?;
                Some(dest)
            }
            None => None,
        },
    };

    // ---- RELEASES.md ----------------------------------------------------------
    let releases_md = if cfg.no_releases {
        None
    } else if let Some(p) = &cfg.releases_file {
        Some(fs::read_to_string(p)?)
    } else {
        // RELEASES.md is append-only history, and a release tag often predates the
        // notes for that very release, so prefer the main branch (cached per day; the
        // list is cut at the target version), then the release's own git ref, then
        // any copy already in the cache (for --offline).
        let today = dist::fmt_date(dist::now_days());
        let main = f.cached_text(
            "https://raw.githubusercontent.com/rust-lang/rust/main/RELEASES.md",
            &format!("releases/main-{today}.md"),
        );
        match main {
            Ok(Some(t)) => Some(t),
            other => {
                if let Err(e) = other {
                    eprintln!("  warning: could not fetch RELEASES.md from main: {e}");
                }
                let url = format!("https://raw.githubusercontent.com/rust-lang/rust/{}/RELEASES.md", res.git_ref);
                f.cached_text(&url, &format!("releases/{}.md", res.git_ref))
                    .ok()
                    .flatten()
                    .or_else(|| newest_cached_releases(&f.cache))
            }
        }
    };
    let releases = releases_md.as_deref().map(releases::parse).unwrap_or_default();

    // ---- load + model -------------------------------------------------------------
    let db = match &json_dir {
        Some(dir) => {
            eprintln!("  loading rustdoc JSON from {}", dir.display());
            let mut files: Vec<PathBuf> = fs::read_dir(dir)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
                .filter(|p| !p.file_stem().map(|s| s == "sysroot").unwrap_or(false))
                .collect();
            files.sort();
            let crates: Vec<Crate> = files.par_iter().map(|p| Crate::load(p)).collect::<Result<_>>()?;
            let jv = crates
                .iter()
                .find(|c| c.name == "std")
                .and_then(|c| Version::parse(&c.crate_version))
                .or(res.json_version)
                .unwrap_or(res.version);
            if let Some(c) = crates.first() {
                eprintln!("  rustdoc JSON format v{} ({})", c.format_version, c.crate_version);
            }
            let opts = Options {
                doc_version: match res.channel {
                    dist::Channel::Stable => res.version.to_string(),
                    dist::Channel::Beta => "beta".into(),
                    dist::Channel::Nightly => "nightly".into(),
                },
                version: res.version,
                json_version: jv,
                include_unstable: cfg.include_unstable,
                exclude: cfg.exclude.clone(),
            };
            let db = model::build(crates, &opts);
            eprintln!("  {} item pages, {} member pages", db.pages.len(), db.pages.iter().map(|p| p.members.len()).sum::<usize>());
            Some(db)
        }
        None => None,
    };

    let format_version = db.as_ref().and_then(|d| d.crates.first().map(|c| c.format_version)).unwrap_or(0);
    let mut editions = cfg.editions.clone();

    fs::create_dir_all(&cfg.out)?;

    // ---- the set of URLs that will exist (for link rewriting) ---------------------------
    let mut urls: HashSet<String> = HashSet::new();
    if let Some(db) = &db {
        for p in &db.pages {
            urls.insert(p.url.clone());
            for m in &p.members {
                urls.insert(m.url.clone());
            }
        }
    }
    let ref_src = docs_dir.as_ref().map(|d| d.join("reference"));
    let guide_src = docs_dir.as_ref().map(|d| d.join("edition-guide"));
    let exists_base = |p: &str| -> bool {
        if urls.contains(p) {
            return true;
        }
        // Book chapters and redirect stubs are written; mdBook's own helper pages are not.
        let book_page = |rest: &str, src: &PathBuf| {
            rest.ends_with(".html") && !matches!(rest, "print.html" | "toc.html" | "404.html") && src.join(rest).is_file()
        };
        if let (Some(rest), Some(src)) = (p.strip_prefix("reference/"), &ref_src) {
            return book_page(rest, src);
        }
        if let (Some(rest), Some(src)) = (p.strip_prefix("edition-guide/"), &guide_src) {
            return book_page(rest, src);
        }
        false
    };
    let doc_version = match res.channel {
        dist::Channel::Stable => res.version.to_string(),
        dist::Channel::Beta => "beta".into(),
        dist::Channel::Nightly => "nightly".into(),
    };
    let reference: Option<Book> = ref_src.as_ref().and_then(|s| books::load(s, "reference", "The Rust Reference", &doc_version, &exists_base));
    let guide: Option<Book> = guide_src
        .as_ref()
        .and_then(|s| books::load(s, "edition-guide", "The Rust Edition Guide", &doc_version, &exists_base));
    editions.discover(guide.as_ref(), res.version);

    let site = SiteInfo {
        label: res.label.clone(),
        version_short: if res.channel == dist::Channel::Stable { res.version.short() } else { res.label.clone() },
        edition: editions.edition_of(res.version),
        date: res.date.clone(),
        source_note: format!(
            "rustdoc JSON{} and the <code>rust-docs</code> component",
            if format_version > 0 { format!(" (format v{format_version}, {})", esc(&res.json_label)) } else { String::new() }
        ),
        approximated: res.approximated() && db.is_some(),
    };

    let mut search: Vec<[String; 4]> = vec![];
    let catalog = Catalog;

    // ---- library pages ---------------------------------------------------------
    if let Some(db) = &db {
        let r = Renderer { db, catalog: &catalog };
        eprintln!("  rendering library pages…");
        let written: Vec<Result<usize>> = (0..db.pages.len())
            .into_par_iter()
            .map(|p| {
                let (frame, members) = r.render(p);
                write(&cfg.out, &db.pages[p].url, &render_page(&db.pages[p].url, &site, &frame))?;
                for (url, mf) in &members {
                    write(&cfg.out, url, &render_page(url, &site, mf))?;
                }
                Ok(1 + members.len())
            })
            .collect();
        let mut n = 0;
        for w in written {
            n += w?;
        }
        eprintln!("  wrote {n} library pages");
        for (url, frame) in catalog::category_pages(&r) {
            write(&cfg.out, &url, &render_page(&url, &site, &frame))?;
            search.push([frame.title.clone(), frame.title.clone(), "category".into(), url]);
        }
        for pg in &db.pages {
            let name = if pg.kind == Kind::Macro { format!("{}!", pg.name) } else { pg.name.clone() };
            let path = if pg.kind == Kind::Primitive { pg.name.clone() } else { pg.path_str() };
            search.push([name, path, pg.kind.label().into(), pg.url.clone()]);
            let owner = if pg.kind == Kind::Primitive { pg.name.clone() } else { pg.path_str() };
            for m in &pg.members {
                let label = match m.kind {
                    Kind::Function => "method",
                    k => k.label(),
                };
                search.push([m.name.clone(), format!("{owner}::{}", m.name), label.into(), m.url.clone()]);
            }
        }
    }

    // ---- books --------------------------------------------------------------------
    if let Some(b) = &reference {
        for (url, frame) in b.frames("Language", "language.html") {
            write(&cfg.out, &url, &render_page(&url, &site, &frame))?;
            search.push([frame.heading.clone(), format!("Reference: {}", strip(&frame.heading)), "language".into(), url]);
        }
        let lang = language_index(b);
        write(&cfg.out, "language.html", &render_page("language.html", &site, &lang))?;
    }
    for b in reference.iter().chain(guide.iter()) {
        for (from, to) in &b.redirects {
            let html = format!(
                "<!DOCTYPE html><meta charset=\"utf-8\"><meta http-equiv=\"refresh\" content=\"0; URL={0}\"><link rel=\"canonical\" href=\"{0}\"><a href=\"{0}\">Moved</a>",
                esc(to)
            );
            write(&cfg.out, &b.url(from), &html)?;
        }
    }
    if let Some(b) = &guide {
        for (url, frame) in b.frames("Edition Guide", "editions/index.html") {
            write(&cfg.out, &url, &render_page(&url, &site, &frame))?;
            search.push([frame.heading.clone(), format!("Edition Guide: {}", strip(&frame.heading)), "edition guide".into(), url]);
        }
    }
    let exists = |p: &str| -> bool {
        exists_base(p) || p.starts_with("editions/") || p.starts_with("releases/") || p.starts_with("library/")
    };

    // ---- releases and editions ---------------------------------------------------------
    for (url, frame) in releases::pages(&releases, db.as_ref(), res.version, &editions, &exists) {
        write(&cfg.out, &url, &render_page(&url, &site, &frame))?;
        search.push([frame.title.clone(), format!("Release {}", frame.title), "release".into(), url]);
    }
    let einp = EditionInput {
        table: &editions,
        guide: guide.as_ref(),
        releases: &releases,
        db: db.as_ref(),
        target: res.version,
        exists: &exists,
    };
    for (url, frame) in editions::pages(&einp) {
        write(&cfg.out, &url, &render_page(&url, &site, &frame))?;
        search.push([frame.title.clone(), format!("Edition {}", frame.title), "edition".into(), url]);
    }

    // ---- main page, about, assets, search index ----------------------------------------
    let main = main_page(db.as_ref(), reference.as_ref(), &releases, &editions, res);
    write(&cfg.out, "index.html", &render_page("index.html", &site, &main))?;
    let about = about_page(res, format_version, cfg);
    write(&cfg.out, "about.html", &render_page("about.html", &site, &about))?;
    write(&cfg.out, "static/style.css", layout::STYLE)?;
    write(&cfg.out, "static/search.js", layout::SEARCH_JS)?;
    search.sort();
    search.dedup();
    let idx = serde_json::to_string(&search)?;
    write(&cfg.out, "static/search-index.js", &format!("window.RR_INDEX={idx};\n"))?;
    let meta = serde_json::json!({
        "rust": res.label, "version": res.version.to_string(), "date": res.date,
        "json": res.json_label, "format_version": format_version,
        "approximated": site.approximated, "include_unstable": cfg.include_unstable,
        "channel": match res.channel { dist::Channel::Stable => "stable", dist::Channel::Beta => "beta", dist::Channel::Nightly => "nightly" },
        "edition": site.edition,
    });
    write(&cfg.out, "rustref.json", &serde_json::to_string_pretty(&meta)?)?;
    eprintln!("Done in {:.1}s: {}", t0.elapsed().as_secs_f64(), cfg.out.join("index.html").display());
    Ok(())
}

fn strip(s: &str) -> String {
    crate::types::strip_tags(s)
}

fn language_index(b: &Book) -> Frame {
    let mut body = String::from(
        "<p>This is the reference for the Rust language, from <i>The Rust Reference</i> of the selected toolchain. \
         It describes each language construct and its use; edition differences are noted inline and summarized on \
         the <a href=\"@/editions/index.html\">edition pages</a>.</p>\n",
    );
    body.push_str("<div class=\"rr-mainpage\"><div>\n");
    let half = (b.toc.len() + 1) / 2;
    for (i, n) in b.toc.iter().enumerate() {
        if i == half {
            body.push_str("</div><div>\n");
        }
        let title = match &n.href {
            Some(h) => format!("<a href=\"@/{}\">{}</a>", b.url(h), esc(&n.title)),
            None => esc(&n.title),
        };
        let kids: Vec<String> = n
            .children
            .iter()
            .filter_map(|c| c.href.as_ref().map(|h| format!("<a href=\"@/{}\">{}</a>", b.url(h), esc(&c.title))))
            .collect();
        body.push_str(&format!(
            "<div class=\"rr-box\"><div class=\"rr-box-title\">{title}</div><div class=\"rr-box-body\">{}</div></div>\n",
            kids.join(" · ")
        ));
    }
    body.push_str("</div></div>\n");
    Frame {
        title: "Rust language".into(),
        heading: "Rust language".into(),
        navbar: vec![("Rust".into(), Some("index.html".into())), ("Language".into(), None)],
        body,
    }
}

fn main_page(db: Option<&Db>, reference: Option<&Book>, releases: &[releases::Release], editions: &EditionTable, res: &Resolved) -> Frame {
    let mut top: Vec<String> = editions
        .list
        .iter()
        .filter(|e| e.start.minor_key() <= res.version.minor_key())
        .map(|e| format!("<a href=\"@/{}\">Rust {}</a>", editions::edition_url(e.year), e.year))
        .collect();
    top.push("│ <a href=\"@/releases/index.html\">Releases</a>".into());
    top.push("│ <a href=\"@/editions/index.html\">Edition Guide</a>".into());
    let mut body = format!("<div class=\"rr-mainpage-top\">{}</div>\n", top.join(" "));
    let mut left: Vec<(String, String)> = vec![];
    if let Some(b) = reference {
        let skip = ["Introduction", "Notation", "Appendices", "Influences", "Glossary", "Test summary"];
        let mut items = vec![];
        for n in &b.toc {
            if skip.iter().any(|s| n.title.starts_with(s)) {
                continue;
            }
            if let Some(h) = &n.href {
                items.push(format!("<a href=\"@/{}\">{}</a>", b.url(h), esc(&n.title)));
            }
        }
        left.push(("<a href=\"@/language.html\">Language</a>".into(), items.join(" · ")));
        // A few of the most used chapters, as cppreference's Language box does.
        let mut common = vec![];
        for (title, href) in [
            ("Keywords", "keywords.html"),
            ("Expressions", "expressions.html"),
            ("Statements", "statements.html"),
            ("Patterns", "patterns.html"),
            ("Types", "types.html"),
            ("Traits", "items/traits.html"),
            ("Generics", "items/generics.html"),
            ("Macros", "macros.html"),
            ("Attributes", "attributes.html"),
            ("Unsafety", "unsafety.html"),
            ("Undefined behavior", "behavior-considered-undefined.html"),
        ] {
            if b.page(href).is_some() {
                common.push(format!("<a href=\"@/{}\">{title}</a>", b.url(href)));
            }
        }
        if !common.is_empty() {
            left.push(("Language quick links".into(), common.join(" · ")));
        }
    }
    let eds: Vec<String> = editions
        .list
        .iter()
        .filter(|e| e.start.minor_key() <= res.version.minor_key())
        .map(|e| format!("<a href=\"@/{}\">Rust {}</a> <span class=\"rr-sub\">(since {})</span>", editions::edition_url(e.year), e.year, e.start.short()))
        .collect();
    left.push(("<a href=\"@/editions/index.html\">Editions</a>".into(), eds.join("<br>")));
    let mut rels: Vec<&releases::Release> = releases.iter().filter(|r| r.version <= res.version && r.version.patch == 0).collect();
    rels.sort_by(|a, b| b.version.cmp(&a.version));
    if !rels.is_empty() {
        let l: Vec<String> = rels
            .iter()
            .take(12)
            .map(|r| format!("<a href=\"@/{}\">{}</a>", releases::release_url(&r.version), r.version.short()))
            .collect();
        left.push(("<a href=\"@/releases/index.html\">Releases</a>".into(), format!("{} · <a href=\"@/releases/index.html\">all…</a>", l.join(" · "))));
    }
    let lib = db.map(catalog::library_boxes).unwrap_or_default();
    // Balance the columns.
    let total = left.len() + lib.len();
    let mut right: Vec<(String, String)> = vec![];
    for (i, b) in lib.into_iter().enumerate() {
        if left.len() < total / 2 && i < 3 {
            left.push(b);
        } else {
            right.push(b);
        }
    }
    let col = |boxes: &[(String, String)]| -> String {
        boxes
            .iter()
            .map(|(t, b)| format!("<div class=\"rr-box\"><div class=\"rr-box-title\">{t}</div><div class=\"rr-box-body\">{b}</div></div>\n"))
            .collect()
    };
    body.push_str(&format!("<div class=\"rr-mainpage\"><div>{}</div><div>{}</div></div>\n", col(&left), col(&right)));
    Frame {
        title: "Rust reference".into(),
        heading: format!("Rust reference <span class=\"rr-ns\">(Rust {})</span>", esc(&res.label)),
        navbar: vec![],
        body,
    }
}

fn about_page(res: &Resolved, format_version: u64, cfg: &BuildConfig) -> Frame {
    let mut body = String::new();
    body.push_str("<table class=\"rr-grid\"><tbody>");
    let row = |k: &str, v: String| format!("<tr><th>{k}</th><td>{v}</td></tr>");
    body.push_str(&row("Rust version", esc(&res.label)));
    body.push_str(&row("Release date", esc(&res.date)));
    body.push_str(&row("Library data", if res.json_label.is_empty() { "none".into() } else { format!("rustdoc JSON from <code>{}</code> (format v{format_version})", esc(&res.json_label)) }));
    body.push_str(&row("Language and edition pages", format!("<code>rust-docs</code> component of Rust {}", esc(&res.label))));
    body.push_str(&row("Release notes", format!("<code>RELEASES.md</code> at <code>{}</code>", esc(&res.git_ref))));
    body.push_str(&row("Unstable APIs", if cfg.include_unstable { "included".into() } else { "omitted".into() }));
    body.push_str("</tbody></table>\n");
    // Filled in by static/search.js from ../download.js, which `rustref publish --archive`
    // writes next to the archive; stays hidden where there is no archive.
    body.push_str(
        "<div id=\"rr-download\" hidden>\n<h3>Download for offline use</h3>\n\
         <p>The whole site, with every version in the version menu, is available as one archive: \
         <a id=\"rr-download-link\"><b>rustreference.tar.gz</b></a> (<span id=\"rr-download-size\"></span>).</p>\n\
         <p>Unpack it anywhere, for example with <code>tar -xzf rustreference.tar.gz</code>, and open \
         <code>rustreference/index.html</code> in a browser. It works straight from the disk, without a web server \
         or network connection.</p>\n</div>\n",
    );
    body.push_str(
        "<h3>How this site is made</h3>\n<p>The library pages are generated from the machine-readable output of \
         <code>rustdoc</code> for <code>core</code>, <code>alloc</code>, <code>std</code> and <code>proc_macro</code>, \
         filtered to what was stable in the selected release (every standard library item records the version that \
         stabilized it). The language pages are the Rust Reference and the Edition Guide shipped with that release. \
         Release pages combine <code>RELEASES.md</code> with the computed list of stabilized APIs.</p>\n\
         <p>Regenerate for another version with <code>rustref build &lt;version&gt;</code>, for example \
         <code>rustref build 1.75</code>, <code>rustref build stable</code>, <code>rustref build nightly</code> or \
         <code>rustref build 2021</code> (the last release of an edition).</p>\n\
         <h3>Version marks</h3>\n<p><span class=\"t-mark-rev\">(since 1.36)</span> the release that stabilized the item, \
         shown when it is newer than its container; <span class=\"t-mark-rev t-deprecated\">(deprecated since 1.42)</span>; \
         <span class=\"t-mark-rev t-unstable\">(nightly: feature)</span> unstable, only with <code>--include-unstable</code>.</p>\n",
    );
    Frame {
        title: "About".into(),
        heading: "About this reference".into(),
        navbar: vec![("Rust".into(), Some("index.html".into())), ("About".into(), None)],
        body,
    }
}

fn newest_cached_releases(cache: &Path) -> Option<String> {
    let mut files: Vec<PathBuf> = fs::read_dir(cache.join("releases"))
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "md").unwrap_or(false))
        .collect();
    files.sort();
    files.iter().rev().find(|p| p.file_name().map(|n| n.to_string_lossy().starts_with("main-")).unwrap_or(false))
        .or(files.last())
        .and_then(|p| fs::read_to_string(p).ok())
}

/// The newest RELEASES.md: the main branch (cached per day), else any cached copy.
pub fn latest_releases_md(f: &Fetcher) -> Option<String> {
    let today = dist::fmt_date(dist::now_days());
    match f.cached_text(
        "https://raw.githubusercontent.com/rust-lang/rust/main/RELEASES.md",
        &format!("releases/main-{today}.md"),
    ) {
        Ok(Some(t)) => Some(t),
        _ => newest_cached_releases(&f.cache),
    }
}
