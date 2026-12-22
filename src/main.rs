//! rustref: generates a cppreference-style static reference site for any Rust version.

mod archive;
mod books;
mod catalog;
mod check;
mod dist;
mod editions;
mod highlight;
mod json;
mod layout;
mod markdown;
mod model;
mod pages;
mod releases;
mod site;
mod types;
mod versions;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "rustref", version, about = "Generate a cppreference-style static site documenting a Rust release")]
struct Cli {
    /// Download cache (default: $XDG_CACHE_HOME/rustref or ~/.cache/rustref)
    #[arg(long, global = true)]
    cache: Option<PathBuf>,
    /// Use only cached downloads
    #[arg(long, global = true)]
    offline: bool,
    /// Declare an edition's first stable release, e.g. 2027=1.110 (repeatable)
    #[arg(long = "edition-start", value_name = "YEAR=VERSION", global = true)]
    edition_start: Vec<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Build the site for a version: stable, beta, nightly, nightly-YYYY-MM-DD, 1.NN[.P], or an edition year (2015, 2018, 2021, 2024, ...)
    Build {
        version: String,
        /// Output directory (default: site/rust-<version>)
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Also document unstable (nightly-only) APIs
        #[arg(long)]
        include_unstable: bool,
        /// Include the thousands of core::arch / std::arch intrinsics
        #[arg(long)]
        include_arch: bool,
        /// Leave out an item path and everything under it (repeatable); PATH::* leaves out only its submodules
        #[arg(long, value_name = "PATH")]
        exclude: Vec<String>,
        /// Use rustdoc JSON files from this directory instead of downloading them
        #[arg(long)]
        json_dir: Option<PathBuf>,
        /// Use a rust-docs html directory (containing reference/ and edition-guide/) instead of downloading
        #[arg(long)]
        docs_dir: Option<PathBuf>,
        /// Use this RELEASES.md instead of fetching it from GitHub
        #[arg(long)]
        releases_file: Option<PathBuf>,
        /// Skip release notes (no request to GitHub)
        #[arg(long)]
        no_releases: bool,
    },
    /// Build the published multi-version site: the latest stable release, the last release
    /// of every older edition, and any --also versions, side by side in one directory whose
    /// index.html opens the latest stable version
    Publish {
        /// Output directory
        #[arg(short, long, default_value = "site")]
        out: PathBuf,
        /// Also build these versions (repeatable), e.g. --also beta --also 1.75
        #[arg(long, value_name = "VERSION")]
        also: Vec<String>,
        /// Build only the latest stable release (plus --also), not one per older edition
        #[arg(long)]
        no_editions: bool,
        /// Run the link checker on every site and fail if a link is broken
        #[arg(long)]
        check: bool,
        /// Also pack the whole result into rustreference.tar.gz for download (linked from the About pages)
        #[arg(long)]
        archive: bool,
        /// Also document unstable APIs in nightly builds
        #[arg(long)]
        include_unstable: bool,
        /// Include core::arch / std::arch intrinsics
        #[arg(long)]
        include_arch: bool,
        /// Skip release notes (no request to GitHub)
        #[arg(long)]
        no_releases: bool,
    },
    /// Tell whether a published site (URL or directory) is behind the current stable Rust.
    /// Prints outdated=true|false, stable=..., deployed=...; under GitHub Actions the same
    /// lines are appended to $GITHUB_OUTPUT
    Outdated { site: String },
    /// Show which artifacts a version resolves to, without building
    Resolve { version: String },
    /// List the known editions and the current stable, beta and nightly versions
    Versions,
    /// Write DIR/index.html listing the sites generated into DIR (done automatically by build)
    Index { dir: PathBuf },
    /// Check a generated site for broken internal links
    Check {
        dir: PathBuf,
        /// List every broken link
        #[arg(short, long)]
        verbose: bool,
    },
}

fn default_cache() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_CACHE_HOME") {
        if !x.is_empty() {
            return PathBuf::from(x).join("rustref");
        }
    }
    if let Ok(h) = std::env::var("HOME") {
        return PathBuf::from(h).join(".cache").join("rustref");
    }
    PathBuf::from(".rustref-cache")
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let fetcher = dist::Fetcher::new(cli.cache.clone().unwrap_or_else(default_cache), cli.offline)?;
    let mut table = editions::EditionTable::builtin();
    for spec in &cli.edition_start {
        table.apply_override(spec)?;
    }
    // Learn about editions newer than the built-in table from the release notes.
    let releases_md = match &cli.cmd {
        Cmd::Build { no_releases: false, releases_file: Some(p), .. } => Some(std::fs::read_to_string(p)?),
        Cmd::Build { no_releases: false, .. } | Cmd::Publish { no_releases: false, .. } | Cmd::Versions | Cmd::Outdated { .. } => {
            site::latest_releases_md(&fetcher)
        }
        _ => None,
    };
    if let Some(md) = releases_md {
        for e in table.detect_from_releases(&releases::parse(&md)) {
            eprintln!("Found Rust {} in the release notes (stable since {})", e.year, e.start.short());
        }
    }
    match cli.cmd {
        Cmd::Build { version, out, include_unstable, include_arch, exclude, json_dir, docs_dir, releases_file, no_releases } => {
            let req = dist::Request::parse(&version)?;
            let res = dist::resolve(&fetcher, &req, &table)?;
            let out = out.unwrap_or_else(|| PathBuf::from("site").join(format!("rust-{}", res.label)));
            let cfg = site::BuildConfig {
                out: out.clone(),
                include_unstable,
                exclude: with_arch(exclude, include_arch),
                json_dir,
                docs_dir,
                releases_file,
                no_releases,
                editions: table,
            };
            site::build(&fetcher, &res, &cfg)?;
            // Keep a version list next to the sites, e.g. site/index.html.
            if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                if let Ok(n) = versions::write_index(parent) {
                    if n > 1 {
                        eprintln!("Updated {} ({n} versions)", parent.join("index.html").display());
                    }
                }
            }
            Ok(())
        }
        Cmd::Publish { out, also, no_editions, check, archive, include_unstable, include_arch, no_releases } => {
            let stable = dist::resolve(&fetcher, &dist::Request::parse("stable")?, &table)?;
            let current = table.edition_of(stable.version);
            let mut wanted = vec![stable];
            if !no_editions {
                // The last release of each older edition, newest first.
                for e in table.list.iter().rev().filter(|e| e.year < current) {
                    wanted.push(dist::resolve(&fetcher, &dist::Request::parse(&e.year.to_string())?, &table)?);
                }
            }
            for v in &also {
                wanted.push(dist::resolve(&fetcher, &dist::Request::parse(v)?, &table)?);
            }
            let mut seen = std::collections::HashSet::new();
            wanted.retain(|r| seen.insert(r.label.clone()));
            eprintln!("Publishing {} version(s) to {}: {}", wanted.len(), out.display(),
                wanted.iter().map(|r| r.label.as_str()).collect::<Vec<_>>().join(", "));
            let mut dirs = vec![];
            for res in &wanted {
                let dir = out.join(format!("rust-{}", res.label));
                let cfg = site::BuildConfig {
                    out: dir.clone(),
                    include_unstable: include_unstable && res.channel == dist::Channel::Nightly,
                    exclude: with_arch(vec![], include_arch),
                    json_dir: None,
                    docs_dir: None,
                    releases_file: None,
                    no_releases,
                    editions: table.clone(),
                };
                site::build(&fetcher, res, &cfg)?;
                dirs.push(dir);
            }
            let n = versions::write_index(&out)?;
            eprintln!("{} opens Rust {} ({n} versions listed in versions.html)", out.join("index.html").display(), wanted[0].label);
            if check {
                let mut ok = true;
                for d in &dirs {
                    ok &= check::run(d, false)?;
                }
                if !ok {
                    anyhow::bail!("broken links found");
                }
            }
            if archive {
                let s = archive::write(&out)?;
                eprintln!(
                    "{}: {} ({} files, {} unpacked)",
                    out.join(archive::ARCHIVE).display(),
                    archive::human(s.bytes),
                    s.files,
                    archive::human(s.unpacked)
                );
            } else {
                // An archive left from an earlier run would no longer match the site.
                let _ = std::fs::remove_file(out.join(archive::ARCHIVE));
                let _ = std::fs::remove_file(out.join("download.js"));
            }
            Ok(())
        }
        Cmd::Resolve { version } => {
            let req = dist::Request::parse(&version)?;
            let res = dist::resolve(&fetcher, &req, &table)?;
            println!("label:          {}", res.label);
            println!("version:        {}", res.version);
            println!("channel:        {:?}", res.channel);
            println!("date:           {}", res.date);
            println!("edition:        Rust {}", table.edition_of(res.version));
            println!("rust-docs:      {}", res.docs_url.as_deref().unwrap_or("(none)"));
            println!("rustdoc JSON:   {} {}", res.json_label, res.json_url.as_deref().unwrap_or("(none)"));
            println!("RELEASES.md at: {}", res.git_ref);
            if res.approximated() {
                println!("note:           API set is cut down from a newer toolchain using #[stable(since)]");
            }
            Ok(())
        }
        Cmd::Index { dir } => {
            let n = versions::write_index(&dir)?;
            println!("{} lists {n} site(s)", dir.join("index.html").display());
            Ok(())
        }
        Cmd::Check { dir, verbose } => {
            if !check::run(&dir, verbose)? {
                std::process::exit(1);
            }
            Ok(())
        }
        Cmd::Outdated { site } => {
            let stable = dist::resolve(&fetcher, &dist::Request::parse("stable")?, &table)?;
            let edition = table.edition_of(stable.version);
            let deployed = versions::deployed(&fetcher, &site)?;
            let (outdated, reason) = match &deployed {
                None => (true, "no published site found".to_string()),
                Some(d) if d.rust != stable.label => (true, format!("Rust {} has been released", stable.label)),
                Some(d) if d.edition != edition => (true, format!("Rust {edition} is now the newest edition")),
                Some(_) => (false, "the published site is current".to_string()),
            };
            let lines = format!(
                "outdated={outdated}\nstable={}\ndeployed={}\nreason={reason}\n",
                stable.label,
                deployed.as_ref().map(|d| d.rust.as_str()).unwrap_or("none")
            );
            print!("{lines}");
            if let Some(path) = std::env::var_os("GITHUB_OUTPUT") {
                use std::io::Write;
                std::fs::OpenOptions::new().append(true).create(true).open(path)?.write_all(lines.as_bytes())?;
            }
            Ok(())
        }
        Cmd::Versions => {
            for ch in ["stable", "beta", "nightly"] {
                if let Some(m) = fetcher.manifest(ch, None)? {
                    println!("{ch:8} {} ({})", m.rust_version().map(|v| v.to_string()).unwrap_or_default(), m.date);
                }
            }
            println!();
            for e in &table.list {
                println!("Rust {}  stable since {}", e.year, e.start.short());
            }
            Ok(())
        }
    }
}

/// Unless asked for, leave out the thousands of platform intrinsics.
fn with_arch(mut exclude: Vec<String>, include_arch: bool) -> Vec<String> {
    if !include_arch {
        exclude.push("core::arch::*".into());
        exclude.push("std::arch::*".into());
    }
    exclude
}
