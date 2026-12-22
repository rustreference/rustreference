//! rustref: generates a cppreference-style static reference site for any Rust version.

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
    match cli.cmd {
        Cmd::Build { version, out, include_unstable, include_arch, exclude, json_dir, docs_dir, releases_file, no_releases } => {
            let req = dist::Request::parse(&version)?;
            let res = dist::resolve(&fetcher, &req, &table)?;
            let out = out.unwrap_or_else(|| PathBuf::from("site").join(format!("rust-{}", res.label)));
            let mut exclude = exclude;
            if !include_arch {
                exclude.push("core::arch::*".into());
                exclude.push("std::arch::*".into());
            }
            let cfg = site::BuildConfig {
                out: out.clone(),
                include_unstable,
                exclude,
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
