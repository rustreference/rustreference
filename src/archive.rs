//! A downloadable copy of a published multi-version site: `rustreference.tar.gz`, plus
//! `download.js`, which tells the About pages where the archive is and how big it is.
//! Both sit next to the version directories. The archive is made after every site is
//! built, so its size cannot be written into the pages it contains; the About page
//! reads it from `download.js` instead (absent in the unpacked copy, where the
//! download section then stays hidden).

use anyhow::{Context, Result};
use flate2::{write::GzEncoder, Compression};
use std::fs;
use std::path::{Path, PathBuf};

pub const ARCHIVE: &str = "rustreference.tar.gz";
const DOWNLOAD_JS: &str = "download.js";
/// Top-level directory inside the archive.
const PREFIX: &str = "rustreference";

pub struct Summary {
    pub bytes: u64,
    pub unpacked: u64,
    pub files: u64,
}

fn collect(dir: &Path, rel: &Path, out: &mut Vec<(PathBuf, PathBuf)>) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name();
        if rel.as_os_str().is_empty() && (name == ARCHIVE || name == DOWNLOAD_JS || name.to_string_lossy().ends_with(".part")) {
            continue;
        }
        let path = e.path();
        let r = rel.join(&name);
        if e.file_type()?.is_dir() {
            collect(&path, &r, out)?;
        } else {
            out.push((path, r));
        }
    }
    Ok(())
}

/// Packs everything in `dir` into `dir/rustreference.tar.gz` and writes `dir/download.js`.
pub fn write(dir: &Path) -> Result<Summary> {
    let mut files = vec![];
    collect(dir, Path::new(""), &mut files)?;
    let tmp = dir.join(format!("{ARCHIVE}.part"));
    let mut unpacked = 0;
    {
        let out = fs::File::create(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
        let mut tar = tar::Builder::new(GzEncoder::new(std::io::BufWriter::new(out), Compression::best()));
        tar.mode(tar::HeaderMode::Deterministic);
        for (path, rel) in &files {
            unpacked += fs::metadata(path)?.len();
            tar.append_path_with_name(path, Path::new(PREFIX).join(rel))
                .with_context(|| format!("adding {}", path.display()))?;
        }
        tar.into_inner()?.finish()?;
    }
    let archive = dir.join(ARCHIVE);
    fs::rename(&tmp, &archive)?;
    let summary = Summary { bytes: fs::metadata(&archive)?.len(), unpacked, files: files.len() as u64 };
    let js = serde_json::json!({
        "file": ARCHIVE,
        "bytes": summary.bytes,
        "unpacked": summary.unpacked,
        "files": summary.files,
    });
    fs::write(dir.join(DOWNLOAD_JS), format!("window.RR_DOWNLOAD = {js};\n"))?;
    Ok(summary)
}

/// "34.2 MB" style sizes (decimal units, as browsers and download dialogs show them).
pub fn human(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.0} kB", b / 1e3)
    }
}
