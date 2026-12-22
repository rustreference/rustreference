//! Library categories, playing the role of cppreference's "Containers library",
//! "Concurrency support library", etc. Modules missing from a given Rust version are
//! skipped; modules that appear in future versions and are not listed here show up
//! under "Other modules", so new APIs are never lost.

use crate::json::Kind;
use crate::layout::{h3, DscTable, Frame};
use crate::model::Db;
use crate::pages::{version_marks, Renderer};
use crate::types::esc;

pub struct Category {
    pub title: &'static str,
    pub slug: &'static str,
    pub intro: &'static str,
    pub modules: &'static [&'static str],
    /// Notable items shown on the main page (if they exist in this version).
    pub key_items: &'static [&'static str],
}

pub const CATEGORIES: &[Category] = &[
    Category {
        title: "Language support library",
        slug: "language-support",
        intro: "Traits and types the language itself relies on: marker traits, operator overloading, primitive types, the prelude and compiler hints.",
        modules: &["std::marker", "std::ops", "std::primitive", "std::prelude", "std::hint", "std::intrinsics", "std::autodiff", "std::range"],
        key_items: &["std::marker::Copy", "std::marker::Send", "std::marker::Sized", "std::ops::Drop", "std::ops::Fn", "std::ops::Deref", "std::ops::Add", "std::ops::Range"],
    },
    Category {
        title: "Core traits library",
        slug: "core-traits",
        intro: "The fundamental vocabulary traits for cloning, comparison, conversion, defaults, hashing and dynamic typing.",
        modules: &["std::clone", "std::cmp", "std::convert", "std::default", "std::hash", "std::any", "std::borrow"],
        key_items: &["std::clone::Clone", "std::cmp::PartialEq", "std::cmp::Ord", "std::convert::From", "std::convert::TryFrom", "std::default::Default", "std::hash::Hash", "std::any::Any"],
    },
    Category {
        title: "Error handling library",
        slug: "error-handling",
        intro: "Recoverable errors with Result, optional values with Option, the Error trait, panics and backtraces.",
        modules: &["std::result", "std::option", "std::error", "std::panic", "std::backtrace"],
        key_items: &["std::result::Result", "std::option::Option", "std::error::Error", "std::panic::catch_unwind", "std::backtrace::Backtrace"],
    },
    Category {
        title: "Memory management library",
        slug: "memory",
        intro: "Heap allocation, smart pointers, interior mutability, raw pointers and pinning.",
        modules: &["std::alloc", "std::boxed", "std::rc", "std::cell", "std::mem", "std::ptr", "std::pin"],
        key_items: &["std::boxed::Box", "std::rc::Rc", "std::sync::Arc", "std::cell::RefCell", "std::cell::Cell", "std::mem::swap", "std::ptr::NonNull", "std::pin::Pin"],
    },
    Category {
        title: "Containers library",
        slug: "containers",
        intro: "Sequence and associative collections: vectors, deques, linked lists, maps, sets and heaps, plus arrays and slices.",
        modules: &["std::vec", "std::collections", "std::array", "std::slice"],
        key_items: &["std::vec::Vec", "std::collections::VecDeque", "std::collections::HashMap", "std::collections::BTreeMap", "std::collections::HashSet", "std::collections::BTreeSet", "std::collections::BinaryHeap", "std::collections::LinkedList"],
    },
    Category {
        title: "Iterators library",
        slug: "iterators",
        intro: "The Iterator trait, its adapters, and functions that create iterators.",
        modules: &["std::iter"],
        key_items: &["std::iter::Iterator", "std::iter::IntoIterator", "std::iter::FromIterator", "std::iter::once", "std::iter::repeat", "std::iter::zip"],
    },
    Category {
        title: "Strings and text library",
        slug: "strings",
        intro: "UTF-8 strings and string slices, characters, ASCII utilities, formatting, and platform/C strings.",
        modules: &["std::string", "std::str", "std::char", "std::ascii", "std::fmt", "std::ffi"],
        key_items: &["std::string::String", "std::string::ToString", "std::fmt::Display", "std::fmt::Debug", "std::format", "std::ffi::CString", "std::ffi::OsString"],
    },
    Category {
        title: "Numerics library",
        slug: "numerics",
        intro: "Integer and floating-point types, numeric helpers, non-zero and wrapping types, and constants.",
        modules: &["std::num", "std::f32", "std::f64", "std::f16", "std::f128", "std::simd", "std::random"],
        key_items: &["std::num::NonZero", "std::num::Wrapping", "std::num::ParseIntError", "std::f64::consts"],
    },
    Category {
        title: "Date and time library",
        slug: "time",
        intro: "Durations, monotonic instants and system time.",
        modules: &["std::time"],
        key_items: &["std::time::Duration", "std::time::Instant", "std::time::SystemTime"],
    },
    Category {
        title: "Input/output library",
        slug: "io",
        intro: "Readers and writers, files and the filesystem, paths, the process environment, child processes and networking.",
        modules: &["std::io", "std::fs", "std::path", "std::env", "std::process", "std::net"],
        key_items: &["std::io::Read", "std::io::Write", "std::io::BufReader", "std::fs::File", "std::path::Path", "std::path::PathBuf", "std::process::Command", "std::net::TcpStream"],
    },
    Category {
        title: "Concurrency support library",
        slug: "concurrency",
        intro: "Threads, locks, atomics, channels and one-time initialization.",
        modules: &["std::thread", "std::sync"],
        key_items: &["std::thread::spawn", "std::thread::scope", "std::sync::Mutex", "std::sync::RwLock", "std::sync::Arc", "std::sync::atomic", "std::sync::mpsc", "std::sync::OnceLock"],
    },
    Category {
        title: "Asynchronous programming library",
        slug: "async",
        intro: "Futures, tasks and wakers: the building blocks of async/await.",
        modules: &["std::future", "std::task", "std::async_iter"],
        key_items: &["std::future::Future", "std::future::IntoFuture", "std::task::Poll", "std::task::Waker", "std::task::Context"],
    },
    Category {
        title: "Platform and FFI library",
        slug: "platform",
        intro: "Operating-system specific extensions, C-compatible types, architecture intrinsics and feature detection.",
        modules: &["std::os", "std::arch", "std::ffi", "std::assert_matches", "std::unsafe_binder", "std::pat", "std::bstr"],
        key_items: &["std::ffi::CStr", "std::ffi::c_void", "std::os::raw"],
    },
];

pub struct Catalog;

impl Catalog {
    pub fn category_of(&self, module_path: &str) -> Option<(&'static str, &'static str)> {
        // Normalise core::/alloc:: paths to their std facade.
        let p = normalise(module_path);
        let mut best: Option<(&Category, usize)> = None;
        for c in CATEGORIES {
            for m in c.modules {
                if p == *m || p.starts_with(&format!("{m}::")) {
                    if best.map(|(_, l)| m.len() > l).unwrap_or(true) {
                        best = Some((c, m.len()));
                    }
                }
            }
        }
        best.map(|(c, _)| (c.title, c.slug))
    }

    pub fn categorised(&self, module_path: &str) -> bool {
        self.category_of(module_path).is_some()
    }
}

fn normalise(p: &str) -> String {
    for prefix in ["core::", "alloc::"] {
        if let Some(rest) = p.strip_prefix(prefix) {
            return format!("std::{rest}");
        }
    }
    p.to_string()
}

fn link(db: &Db, path: &str, text: &str) -> Option<String> {
    let p = db.by_path.get(path)?;
    Some(format!("<a href=\"@/{}\"><code>{}</code></a>", db.pages[*p].url, esc(text)))
}

fn short(path: &str) -> &str {
    path.strip_prefix("std::").unwrap_or(path)
}

/// The library category pages (`library/<slug>.html`) and the library index.
pub fn category_pages(r: &Renderer) -> Vec<(String, Frame)> {
    let db = r.db;
    let mut out = vec![];
    for c in CATEGORIES {
        let mut body = format!("<p>{}</p>\n", esc(c.intro));
        let mut any = false;
        for m in c.modules {
            let Some(&mp) = db.by_path.get(*m) else { continue };
            let pg = &db.pages[mp];
            if pg.kind != Kind::Module {
                continue;
            }
            any = true;
            body.push_str(&h3(&format!("<a href=\"@/{}\">Module <code>{}</code></a>", pg.url, esc(m))));
            let brief = r.page_brief(mp);
            if !brief.is_empty() {
                body.push_str(&format!("<p>{brief}</p>\n"));
            }
            let mut t = DscTable::new();
            let mut cur = None;
            for ch in &pg.children {
                let cp = &db.pages[ch.page];
                if cp.kind == Kind::Module && cp.parent != Some(mp) {
                    continue;
                }
                if cur != Some(cp.kind) {
                    t.header(cp.kind.plural());
                    cur = Some(cp.kind);
                }
                let name = if cp.kind == Kind::Macro { format!("{}!", ch.name) } else { ch.name.clone() };
                let item = db.item(cp.krate, &cp.id);
                t.row(
                    None,
                    &format!("<a href=\"@/{}\"><code>{}</code></a>", cp.url, esc(&name)),
                    &version_marks(&cp.stab, cp.explicit, item, Some(&pg.stab)),
                    &r.page_brief(ch.page),
                    cp.kind.label(),
                );
            }
            body.push_str(&t.finish());
        }
        if !any {
            continue;
        }
        out.push((
            format!("library/{}.html", c.slug),
            Frame {
                title: c.title.to_string(),
                heading: esc(c.title),
                navbar: vec![
                    ("Rust".into(), Some("index.html".into())),
                    ("Library".into(), Some("library/index.html".into())),
                    (esc(c.title), None),
                ],
                body,
            },
        ));
    }
    out.push(("library/index.html".into(), library_index(r)));
    out
}

/// All crates and their modules, like cppreference's "Standard library headers".
fn library_index(r: &Renderer) -> Frame {
    let db = r.db;
    let mut body = String::from(
        "<p>The Rust standard library is split into crates: <code>core</code> (no allocation, no OS), \
         <code>alloc</code> (heap allocation), <code>std</code> (the full library, re-exporting the other two), \
         and <code>proc_macro</code> (for procedural macros). Items available in several crates are documented \
         once, under their <code>std</code> path.</p>\n",
    );
    body.push_str(&h3("Library categories"));
    let mut t = DscTable::new();
    for c in CATEGORIES {
        if !c.modules.iter().any(|m| db.by_path.contains_key(*m)) {
            continue;
        }
        t.row(None, &format!("<a href=\"@/library/{}.html\">{}</a>", c.slug, esc(c.title)), "", &esc(c.intro), "");
    }
    body.push_str(&t.finish());
    for root in &db.roots {
        let pg = &db.pages[*root];
        body.push_str(&h3(&format!("Crate <a href=\"@/{}\"><code>{}</code></a>", pg.url, esc(&pg.name))));
        let brief = r.page_brief(*root);
        if !brief.is_empty() {
            body.push_str(&format!("<p>{brief}</p>\n"));
        }
        let mut t = DscTable::new();
        for ch in &pg.children {
            let cp = &db.pages[ch.page];
            if cp.kind != Kind::Module {
                continue;
            }
            let item = db.item(cp.krate, &cp.id);
            let label = if cp.parent != Some(*root) {
                format!("re-export of <code>{}</code>", esc(&cp.path_str()))
            } else {
                String::new()
            };
            t.row(
                None,
                &format!("<a href=\"@/{}\"><code>{}::{}</code></a>", cp.url, esc(&pg.name), esc(&ch.name)),
                &version_marks(&cp.stab, cp.explicit, item, Some(&pg.stab)),
                &r.page_brief(ch.page),
                &label,
            );
        }
        body.push_str(&t.finish());
    }
    Frame {
        title: "Standard library".into(),
        heading: "Standard library".into(),
        navbar: vec![("Rust".into(), Some("index.html".into())), ("Library".into(), None)],
        body,
    }
}

/// Main-page boxes for the library.
pub fn library_boxes(db: &Db) -> Vec<(String, String)> {
    let mut boxes = vec![];
    // Crates
    let crates: Vec<String> = db
        .roots
        .iter()
        .map(|r| {
            let pg = &db.pages[*r];
            format!("<a href=\"@/{}\"><code>{}</code></a>", pg.url, esc(&pg.name))
        })
        .collect();
    boxes.push((
        "<a href=\"@/library/index.html\">Standard library crates</a>".to_string(),
        crates.join(" · "),
    ));
    for c in CATEGORIES {
        let mods: Vec<String> = c.modules.iter().filter_map(|m| link(db, m, short(m))).collect();
        if mods.is_empty() {
            continue;
        }
        let items: Vec<String> = c.key_items.iter().filter_map(|i| link(db, i, short(i))).collect();
        let mut body = format!("<span class=\"rr-sub\">Modules:</span> {}", mods.join(", "));
        if !items.is_empty() {
            body.push_str(&format!("<br>{}", items.join(", ")));
        }
        boxes.push((format!("<a href=\"@/library/{}.html\">{}</a>", c.slug, esc(c.title)), body));
    }
    // Macros at the std root
    if let Some(&std) = db.by_path.get("std") {
        let macros: Vec<String> = db.pages[std]
            .children
            .iter()
            .filter(|c| db.pages[c.page].kind == Kind::Macro)
            .map(|c| format!("<a href=\"@/{}\"><code>{}!</code></a>", db.pages[c.page].url, esc(&c.name)))
            .collect();
        if !macros.is_empty() {
            boxes.push(("Macros".into(), macros.join(", ")));
        }
        let cat = Catalog;
        let others: Vec<String> = db.pages[std]
            .children
            .iter()
            .filter(|c| db.pages[c.page].kind == Kind::Module && !cat.categorised(&format!("std::{}", c.name)))
            .map(|c| format!("<a href=\"@/{}\"><code>{}</code></a>", db.pages[c.page].url, esc(&c.name)))
            .collect();
        if !others.is_empty() {
            boxes.push(("Other modules".into(), others.join(", ")));
        }
    }
    boxes
}
