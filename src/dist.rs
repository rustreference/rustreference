//! Locating and downloading Rust distribution artifacts from static.rust-lang.org.
//!
//! Three kinds of input are fetched, all cached on disk:
//!   * `rust-docs-json` (nightly only): machine-readable rustdoc output for
//!     core/alloc/std/proc_macro/test, used for the library reference;
//!   * `rust-docs` (every release): the rendered mdBooks, of which the Rust
//!     Reference and the Edition Guide are re-rendered as the language pages;
//!   * `RELEASES.md` from the rust-lang/rust repository at the release tag.

use anyhow::{anyhow, bail, Context, Result};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const DIST: &str = "https://static.rust-lang.org/dist";
/// Docs are target-independent; this target is built for every release.
const DOC_TARGET: &str = "x86_64-unknown-linux-gnu";
/// The first 1.x whose nightlies ship the `rust-docs-json` component.
const FIRST_JSON_MINOR: u32 = 65;

/// A Rust release number. Ordering ignores nothing: (major, minor, patch).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    pub fn new(major: u32, minor: u32, patch: u32) -> Self {
        Version { major, minor, patch }
    }
    /// Parses "1.83", "1.83.0", "1.83.0-nightly", "1.83.0 (90b35a623 2024-11-26)".
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim();
        let s = s.split(|c: char| c.is_whitespace() || c == '-' || c == '\t').next()?;
        let mut it = s.split('.');
        let major = it.next()?.parse().ok()?;
        let minor = it.next()?.parse().ok()?;
        let patch = match it.next() {
            Some(p) => p.parse().ok()?,
            None => 0,
        };
        Some(Version { major, minor, patch })
    }
    /// "1.83" for x.y.0 releases, "1.83.1" otherwise.
    pub fn short(&self) -> String {
        if self.patch == 0 {
            format!("{}.{}", self.major, self.minor)
        } else {
            self.to_string()
        }
    }
    pub fn minor_key(&self) -> (u32, u32) {
        (self.major, self.minor)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

// ---------------------------------------------------------------------------
// Calendar helpers (no external date crate needed)
// ---------------------------------------------------------------------------

/// Days since 1970-01-01 for a proleptic Gregorian date.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn parse_date(s: &str) -> Option<i64> {
    let mut it = s.trim().split('-');
    let y = it.next()?.parse().ok()?;
    let m = it.next()?.parse().ok()?;
    let d = it.next()?.parse().ok()?;
    Some(days_from_civil(y, m, d))
}

pub fn fmt_date(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

// ---------------------------------------------------------------------------
// HTTP + cache
// ---------------------------------------------------------------------------

pub struct Fetcher {
    pub cache: PathBuf,
    pub offline: bool,
}

impl Fetcher {
    pub fn new(cache: PathBuf, offline: bool) -> Result<Self> {
        fs::create_dir_all(&cache).with_context(|| format!("creating cache {}", cache.display()))?;
        Ok(Fetcher { cache, offline })
    }

    /// GET a URL. `Ok(None)` for 404/403 (dist returns 403 for missing keys).
    pub fn get(&self, url: &str) -> Result<Option<Vec<u8>>> {
        if self.offline {
            bail!("offline mode: {url} is not in the cache");
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .user_agent("rustref-docgen")
            .build()
            .into();
        let mut last_err = None;
        for attempt in 0..3 {
            match agent.get(url).call() {
                Ok(mut resp) => {
                    let status = resp.status().as_u16();
                    if status == 404 || status == 403 {
                        return Ok(None);
                    }
                    if status != 200 {
                        last_err = Some(anyhow!("HTTP {status} for {url}"));
                        continue;
                    }
                    let mut buf = Vec::new();
                    resp.body_mut()
                        .as_reader()
                        .read_to_end(&mut buf)
                        .with_context(|| format!("reading {url}"))?;
                    return Ok(Some(buf));
                }
                Err(e) => {
                    last_err = Some(anyhow!("{e} ({url})"));
                    std::thread::sleep(std::time::Duration::from_millis(500 * (attempt + 1)));
                }
            }
        }
        Err(last_err.unwrap())
    }

    /// Fetches `url` into `cache/rel` unless it is already there. `Ok(None)` if absent upstream.
    /// Negative results are cached too (as `rel.missing`) so repeated probes stay cheap.
    pub fn cached(&self, url: &str, rel: &str) -> Result<Option<PathBuf>> {
        let path = self.cache.join(rel);
        let missing = self.cache.join(format!("{rel}.missing"));
        if path.exists() {
            return Ok(Some(path));
        }
        if missing.exists() {
            return Ok(None);
        }
        if self.offline {
            return Ok(None);
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        match self.get(url)? {
            Some(bytes) => {
                let tmp = path.with_extension("part");
                fs::write(&tmp, &bytes)?;
                fs::rename(&tmp, &path)?;
                Ok(Some(path))
            }
            None => {
                fs::write(&missing, b"")?;
                Ok(None)
            }
        }
    }

    pub fn cached_text(&self, url: &str, rel: &str) -> Result<Option<String>> {
        match self.cached(url, rel)? {
            Some(p) => Ok(Some(fs::read_to_string(p)?)),
            None => Ok(None),
        }
    }
}

// ---------------------------------------------------------------------------
// Channel manifests
// ---------------------------------------------------------------------------

pub struct Manifest {
    pub date: String,
    table: toml::Table,
}

impl Manifest {
    fn parse(text: &str) -> Result<Manifest> {
        let table: toml::Table = text.parse().context("parsing channel manifest")?;
        let date = table.get("date").and_then(|d| d.as_str()).unwrap_or("").to_string();
        Ok(Manifest { date, table })
    }

    fn pkg(&self, names: &[&str]) -> Option<&toml::Table> {
        let pkgs = self.table.get("pkg")?.as_table()?;
        names.iter().find_map(|n| pkgs.get(*n).and_then(|p| p.as_table()))
    }

    /// The version string of a package, e.g. "1.83.0 (90b35a623 2024-11-26)".
    pub fn pkg_version(&self, names: &[&str]) -> Option<String> {
        Some(self.pkg(names)?.get("version")?.as_str()?.to_string())
    }

    pub fn rust_version(&self) -> Option<Version> {
        Version::parse(&self.pkg_version(&["rust", "rustc"])?)
    }

    pub fn git_commit(&self) -> Option<String> {
        let p = self.pkg(&["rust", "rustc"])?;
        Some(p.get("git_commit_hash")?.as_str()?.to_string())
    }

    /// Download URL (gzip tarball) of a component for the docs target.
    pub fn component_url(&self, names: &[&str]) -> Option<String> {
        let target = self.pkg(names)?.get("target")?.as_table()?;
        let t = target.get(DOC_TARGET).or_else(|| target.get("*"))?.as_table()?;
        if !t.get("available")?.as_bool()? {
            return None;
        }
        Some(t.get("url")?.as_str()?.to_string())
    }

    pub fn docs_json_url(&self) -> Option<String> {
        self.component_url(&["rust-docs-json-preview", "rust-docs-json"])
    }
    pub fn docs_url(&self) -> Option<String> {
        self.component_url(&["rust-docs"])
    }
}

impl Fetcher {
    /// `name` is e.g. "stable", "1.83.0", "1.83"; `date` selects an archived manifest.
    pub fn manifest(&self, name: &str, date: Option<&str>) -> Result<Option<Manifest>> {
        let (url, rel) = match date {
            Some(d) => (
                format!("{DIST}/{d}/channel-rust-{name}.toml"),
                format!("manifests/{d}/channel-rust-{name}.toml"),
            ),
            None => (
                format!("{DIST}/channel-rust-{name}.toml"),
                format!("manifests/channel-rust-{name}.toml"),
            ),
        };
        // Moving channels must not be served stale from the cache.
        let moving = date.is_none() && matches!(name, "stable" | "beta" | "nightly");
        if moving && !self.offline {
            let _ = fs::remove_file(self.cache.join(&rel));
            let _ = fs::remove_file(self.cache.join(format!("{rel}.missing")));
        }
        match self.cached_text(&url, &rel)? {
            Some(t) => Ok(Some(Manifest::parse(&t)?)),
            None => Ok(None),
        }
    }
}

// ---------------------------------------------------------------------------
// Resolving what the user asked for
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum Request {
    Stable,
    Beta,
    Nightly(Option<String>),
    Release(u32, u32, Option<u32>),
    /// Last release of an edition (or current stable if the edition is current).
    Edition(u32),
}

impl Request {
    pub fn parse(s: &str) -> Result<Request> {
        let s = s.trim();
        if s == "stable" {
            return Ok(Request::Stable);
        }
        if s == "beta" {
            return Ok(Request::Beta);
        }
        if s == "nightly" {
            return Ok(Request::Nightly(None));
        }
        if let Some(d) = s.strip_prefix("nightly-") {
            parse_date(d).ok_or_else(|| anyhow!("bad nightly date {d}"))?;
            return Ok(Request::Nightly(Some(d.to_string())));
        }
        let e = s.trim_start_matches("edition").trim_start_matches('-');
        if e.len() == 4 && e.chars().all(|c| c.is_ascii_digit()) {
            return Ok(Request::Edition(e.parse()?));
        }
        let parts: Vec<&str> = s.split('.').collect();
        if (2..=3).contains(&parts.len()) {
            let n: Vec<u32> = parts.iter().map(|p| p.parse()).collect::<Result<_, _>>()
                .map_err(|_| anyhow!("unrecognised version {s:?}"))?;
            return Ok(Request::Release(n[0], n[1], n.get(2).copied()));
        }
        bail!("unrecognised version {s:?}: use stable, beta, nightly, nightly-YYYY-MM-DD, 1.NN[.P] or an edition year such as 2021")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Channel {
    Stable,
    Beta,
    Nightly,
}

/// Everything needed to build the site for one version.
#[derive(Debug, Clone)]
pub struct Resolved {
    /// Human label, e.g. "1.83.0" or "nightly-2026-12-20".
    pub label: String,
    pub version: Version,
    pub channel: Channel,
    /// Release (or nightly) date.
    pub date: String,
    /// Tarball containing the rendered books (Reference, Edition Guide).
    pub docs_url: Option<String>,
    /// Tarball containing rustdoc JSON, and the nightly it came from.
    pub json_url: Option<String>,
    pub json_label: String,
    pub json_version: Option<Version>,
    /// Git ref used to fetch RELEASES.md.
    pub git_ref: String,
}

impl Resolved {
    /// True if the API set comes from a newer toolchain and is cut down by `since`.
    pub fn approximated(&self) -> bool {
        match self.json_version {
            Some(v) => v.minor_key() > self.version.minor_key(),
            None => true,
        }
    }
}

fn nightly_version_at(f: &Fetcher, day: i64) -> Result<Option<(Version, Option<String>)>> {
    let d = fmt_date(day);
    let m = match f.manifest("nightly", Some(&d))? {
        Some(m) => m,
        None => return Ok(None),
    };
    let v = match m.rust_version() {
        Some(v) => v,
        None => return Ok(None),
    };
    Ok(Some((v, m.docs_json_url())))
}

/// Finds the last nightly whose version is `1.minor` and that ships rustdoc JSON,
/// i.e. the nightly the `1.minor` beta (and then stable) branched from.
/// `hint` is a day near which to start searching.
pub fn find_nightly_for(f: &Fetcher, minor: u32, hint: i64) -> Result<Option<(String, String, Version)>> {
    let mut day = hint;
    let today = days_from_civil(2100, 1, 1).min(now_days());
    for _ in 0..80 {
        if day > today {
            day = today;
        }
        let Some((v, _)) = nightly_version_at(f, day)? else {
            day -= 1;
            continue;
        };
        if v.minor > minor {
            day -= if v.minor - minor > 1 { 30 } else { 5 };
        } else if v.minor < minor {
            day += if minor - v.minor > 1 { 30 } else { 5 };
        } else {
            // Inside the 6-week window: walk forward to its end, then back to the
            // newest day that actually has the JSON component.
            let mut last = day;
            let mut probe = day + 1;
            let mut gaps = 0;
            while probe <= today && gaps < 4 {
                match nightly_version_at(f, probe)? {
                    Some((pv, _)) if pv.minor == minor => {
                        last = probe;
                        gaps = 0;
                    }
                    Some(_) => break,
                    None => gaps += 1,
                }
                probe += 1;
            }
            let mut d = last;
            while d > last - 50 {
                if let Some((pv, Some(url))) = nightly_version_at(f, d)? {
                    if pv.minor == minor {
                        return Ok(Some((url, format!("nightly-{}", fmt_date(d)), pv)));
                    }
                    if pv.minor < minor {
                        break;
                    }
                }
                d -= 1;
            }
            return Ok(None);
        }
    }
    Ok(None)
}

pub fn now_days() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    (secs / 86400) as i64
}

/// Rough release date of 1.minor: 1.0 shipped 2015-05-15, then every 6 weeks.
fn estimated_release_day(minor: u32) -> i64 {
    days_from_civil(2015, 5, 15) + 42 * minor as i64
}

pub fn resolve(f: &Fetcher, req: &Request, editions: &crate::editions::EditionTable) -> Result<Resolved> {
    match req {
        Request::Edition(year) => {
            let stable = f.manifest("stable", None)?.ok_or_else(|| anyhow!("no stable manifest"))?;
            let cur = stable.rust_version().ok_or_else(|| anyhow!("no stable version"))?;
            let ed = editions
                .get(*year)
                .ok_or_else(|| anyhow!("unknown edition {year}; known: {}", editions.years().join(", ")))?;
            if ed.start.minor_key() > cur.minor_key() {
                bail!("edition {year} is not stable yet (expected in {})", ed.start.short());
            }
            match editions.next_after(*year) {
                Some(next) if next.start.minor_key() <= cur.minor_key() => {
                    resolve(f, &Request::Release(1, next.start.minor - 1, None), editions)
                }
                _ => resolve(f, &Request::Stable, editions),
            }
        }
        Request::Stable | Request::Beta => {
            let (name, channel) = if matches!(req, Request::Stable) {
                ("stable", Channel::Stable)
            } else {
                ("beta", Channel::Beta)
            };
            let m = f.manifest(name, None)?.ok_or_else(|| anyhow!("no {name} manifest"))?;
            let v = m.rust_version().ok_or_else(|| anyhow!("{name} manifest has no version"))?;
            let mut r = build_release(f, &m, v, channel)?;
            if matches!(req, Request::Beta) {
                r.label = format!("beta-{}", m.date);
            }
            Ok(r)
        }
        Request::Release(maj, min, patch) => {
            if *maj != 1 {
                bail!("only Rust 1.x versions exist");
            }
            let name = match patch {
                Some(p) => format!("{maj}.{min}.{p}"),
                None => format!("{maj}.{min}"),
            };
            if let Some(m) = f.manifest(&name, None)? {
                let v = m.rust_version().unwrap_or(Version::new(1, *min, patch.unwrap_or(0)));
                return build_release(f, &m, v, Channel::Stable);
            }
            // Not released yet: it may be the current beta or nightly.
            if patch.is_none() || *patch == Some(0) {
                if let Some(m) = f.manifest("beta", None)? {
                    if m.rust_version().map(|v| v.minor) == Some(*min) {
                        return resolve(f, &Request::Beta, editions);
                    }
                }
                if let Some(m) = f.manifest("nightly", None)? {
                    if m.rust_version().map(|v| v.minor) == Some(*min) {
                        return resolve(f, &Request::Nightly(None), editions);
                    }
                }
            }
            bail!("Rust {name} does not exist (no stable, beta or nightly toolchain has that version)")
        }
        Request::Nightly(date) => {
            let m = match date {
                Some(d) => f.manifest("nightly", Some(d))?,
                None => f.manifest("nightly", None)?,
            }
            .ok_or_else(|| anyhow!("no nightly manifest for {date:?}"))?;
            let v = m.rust_version().ok_or_else(|| anyhow!("nightly manifest has no version"))?;
            let label = format!("nightly-{}", m.date);
            let mut json_url = m.docs_json_url();
            let mut json_label = label.clone();
            if json_url.is_none() {
                // The JSON component occasionally fails to build: use a nearby day.
                let day = parse_date(&m.date).unwrap_or_else(now_days);
                for back in 1..10 {
                    if let Some((jv, Some(u))) = nightly_version_at(f, day - back)? {
                        if jv.minor == v.minor {
                            json_url = Some(u);
                            json_label = format!("nightly-{}", fmt_date(day - back));
                            break;
                        }
                    }
                }
            }
            Ok(Resolved {
                label,
                version: v,
                channel: Channel::Nightly,
                date: m.date.clone(),
                docs_url: m.docs_url(),
                json_version: json_url.as_ref().map(|_| v),
                json_url,
                json_label,
                git_ref: m.git_commit().unwrap_or_else(|| "main".into()),
            })
        }
    }
}

fn build_release(f: &Fetcher, m: &Manifest, v: Version, channel: Channel) -> Result<Resolved> {
    let day = parse_date(&m.date).unwrap_or_else(|| estimated_release_day(v.minor));
    // The JSON for 1.N comes from the last 1.N nightly, ~6 weeks (beta) or ~12
    // weeks (stable) before the manifest date.
    let back = if channel == Channel::Beta { 21 } else { 63 };
    eprintln!("  locating the nightly that became {}…", v.short());
    let mut found = if v.minor >= FIRST_JSON_MINOR {
        find_nightly_for(f, v.minor, day - back)?
    } else {
        None
    };
    // rustdoc JSON only exists from late 2022 on. For older releases use the
    // oldest JSON available and cut the API down using stability metadata.
    let mut minor = v.minor.max(FIRST_JSON_MINOR - 1) + 1;
    while found.is_none() && minor < v.minor.max(FIRST_JSON_MINOR) + 8 {
        eprintln!("  no rustdoc JSON for {}; trying 1.{minor} and cutting back by `since`…", v.short());
        found = find_nightly_for(f, minor, estimated_release_day(minor) - 63)?;
        minor += 1;
    }
    let git_ref = match channel {
        Channel::Stable => v.to_string(),
        _ => m.git_commit().unwrap_or_else(|| "main".into()),
    };
    let (json_url, json_label, json_version) = match found {
        Some((u, l, jv)) => (Some(u), l, Some(jv)),
        None => (None, String::new(), None),
    };
    Ok(Resolved {
        label: v.to_string(),
        version: v,
        channel,
        date: m.date.clone(),
        docs_url: m.docs_url(),
        json_url,
        json_label,
        json_version,
        git_ref,
    })
}

// ---------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------

/// Downloads a tarball (cached) and extracts the entries whose path contains one of
/// `wanted` (after `strip_through`, which removes everything up to and including that
/// marker) into `dest`. Skips work if `dest/.complete` exists.
pub fn extract_tarball(
    f: &Fetcher,
    url: &str,
    dest: &Path,
    strip_through: &str,
    wanted: &[&str],
) -> Result<()> {
    let done = dest.join(".complete");
    if done.exists() {
        return Ok(());
    }
    let file_name = url.rsplit('/').next().unwrap_or("download.tar.gz");
    let date_dir = url.trim_start_matches(DIST).trim_start_matches('/').split('/').next().unwrap_or("x");
    let rel = format!("downloads/{date_dir}/{file_name}");
    eprintln!("  fetching {url}");
    let tarball = f
        .cached(url, &rel)?
        .ok_or_else(|| anyhow!("{url} is not available"))?;
    eprintln!("  extracting into {}", dest.display());
    fs::create_dir_all(dest)?;
    let gz = flate2::read::GzDecoder::new(fs::File::open(&tarball)?);
    let mut ar = tar::Archive::new(gz);
    for entry in ar.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path()?.to_string_lossy().replace('\\', "/");
        let Some(pos) = path.find(strip_through) else { continue };
        let rest = &path[pos + strip_through.len()..];
        if !wanted.iter().any(|w| rest.starts_with(w)) || rest.contains("..") {
            continue;
        }
        let out = dest.join(rest);
        if let Some(p) = out.parent() {
            fs::create_dir_all(p)?;
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        fs::write(&out, buf)?;
    }
    fs::write(&done, b"")?;
    Ok(())
}
