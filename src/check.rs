//! `rustref check DIR`: verifies that every internal link and anchor in a generated site resolves.

use anyhow::Result;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

fn html_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for e in fs::read_dir(dir)? {
        let p = e?.path();
        if p.is_dir() {
            html_files(&p, out)?;
        } else if p.extension().map(|x| x == "html").unwrap_or(false) {
            out.push(p);
        }
    }
    Ok(())
}

fn attr_values<'a>(html: &'a str, attr: &str) -> Vec<&'a str> {
    let pat = format!(" {attr}=\"");
    let mut out = vec![];
    let mut rest = html;
    while let Some(i) = rest.find(&pat) {
        rest = &rest[i + pat.len()..];
        if let Some(j) = rest.find('"') {
            out.push(&rest[..j]);
            rest = &rest[j..];
        }
    }
    out
}

fn normalize(base: &Path, rel: &str) -> PathBuf {
    let mut parts: Vec<std::ffi::OsString> = base.components().map(|c| c.as_os_str().to_owned()).collect();
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s.into()),
        }
    }
    parts.iter().collect()
}

pub fn run(dir: &Path, verbose: bool) -> Result<bool> {
    let mut files = vec![];
    html_files(dir, &mut files)?;
    // Anchors defined per file.
    let ids: HashMap<PathBuf, HashSet<String>> = files
        .par_iter()
        .map(|f| {
            let html = fs::read_to_string(f).unwrap_or_default();
            let set = attr_values(&html, "id").into_iter().map(decode_id).collect();
            (f.clone(), set)
        })
        .collect();
    let results: Vec<(usize, usize, Vec<(String, String)>)> = files
        .par_iter()
        .map(|f| {
            let html = fs::read_to_string(f).unwrap_or_default();
            let base = f.parent().unwrap().to_path_buf();
            let mut total = 0;
            let mut bad_anchor = 0;
            let mut broken = vec![];
            for v in attr_values(&html, "href").into_iter().chain(attr_values(&html, "src")) {
                if v.starts_with("http:") || v.starts_with("https:") || v.starts_with("mailto:") || v.starts_with("javascript:") || v.is_empty() {
                    continue;
                }
                total += 1;
                let (path, frag) = match v.split_once('#') {
                    Some((p, fr)) => (p, Some(fr)),
                    None => (v, None),
                };
                let target = if path.is_empty() { f.clone() } else { normalize(&base, path) };
                if !target.exists() {
                    broken.push((f.strip_prefix(dir).unwrap_or(f).display().to_string(), v.to_string()));
                    continue;
                }
                if let Some(fr) = frag {
                    if !fr.is_empty() && target.is_file() {
                        if let Some(set) = ids.get(&target) {
                            if !set.contains(fr) && !set.contains(&decode_fragment(fr)) {
                                bad_anchor += 1;
                                if verbose && bad_anchor <= 400 {
                                    eprintln!("  missing anchor: {} -> {v}", f.strip_prefix(dir).unwrap_or(f).display());
                                }
                            }
                        }
                    }
                }
            }
            (total, bad_anchor, broken)
        })
        .collect();
    let total: usize = results.iter().map(|r| r.0).sum();
    let anchors: usize = results.iter().map(|r| r.1).sum();
    let broken: Vec<&(String, String)> = results.iter().flat_map(|r| r.2.iter()).collect();
    println!("{} pages, {} internal links: {} broken, {} with a missing #anchor", files.len(), total, broken.len(), anchors);
    if !broken.is_empty() {
        let mut by_target: BTreeMap<String, usize> = BTreeMap::new();
        for (_, t) in &broken {
            let key = t.trim_start_matches("../").to_string();
            *by_target.entry(key).or_default() += 1;
        }
        let mut top: Vec<(&String, &usize)> = by_target.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1));
        println!("most common broken targets:");
        for (t, n) in top.iter().take(if verbose { 200 } else { 15 }) {
            println!("  {n:6}  {t}");
        }
        if verbose {
            for (f, t) in broken.iter().take(200) {
                println!("  {f} -> {t}");
            }
        }
    }
    Ok(broken.is_empty())
}

/// Turns an href fragment into the id it targets: HTML entities and %-escapes decoded.
fn decode_fragment(f: &str) -> String {
    let f = f.replace("&#x27;", "'").replace("&#39;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    let bytes = f.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() + 0 && i + 2 <= bytes.len() - 1 {
            if let Ok(b) = u8::from_str_radix(&f[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_id(id: &str) -> String {
    id.replace("&#x27;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}
