# rustref

`rustref` generates a static reference website for any Rust release, laid out and styled
like [cppreference.com](https://en.cppreference.com). It covers the language, the standard
library (`std`, `core`, `alloc`, `proc_macro`), each edition and each release. Everything
comes from official Rust Project artifacts, so you can regenerate the site whenever a new
Rust version ships.

```sh
cargo build --release
./target/release/rustref build stable          # -> site/rust-1.100.1/index.html
./target/release/rustref build 1.75            # any release
./target/release/rustref build 2021            # last release of an edition (1.84)
./target/release/rustref build nightly --include-unstable
./target/release/rustref build nightly-2026-12-01
```

Open `site/index.html`. It opens the newest stable version you have generated; the version
menu in every page header switches to any other generated version (grouped by edition) and
keeps you on the same page. `site/versions.html` lists them all. The site is plain HTML and
CSS with a small script for search and the version menu. It works from `file://` or from any
static web server.

## Publishing

```sh
./target/release/rustref publish --out site --check
```

builds what a public site needs: the latest stable release, which `index.html` opens, plus the
last release of every older edition (today 1.84.1 for Rust 2021, 1.55.0 for 2018 and 1.30.1
for 2015). Add more with `--also beta`, `--also 1.75` and so on. `--check` runs the link
checker on every site and fails if a link is broken. `--archive` also packs the whole result
into `rustreference.tar.gz` (about 11 MB; 150 MB unpacked) and writes `download.js` with its
size, which the About page of every version reads to offer the download. The copy inside the
archive has no `download.js`, so the unpacked site simply leaves the download section out.

`.github/workflows/pages.yml` runs this on GitHub Actions and deploys the result to GitHub
Pages whenever a tag starting with `v` is pushed (`git tag v1.100.1 && git push origin v1.100.1`),
or when started by hand from the Actions tab. Before the first run, set
**Settings → Pages → Build and deployment → Source** to **GitHub Actions**. The published site
is about 180 MB.

The same workflow also runs every day. It asks `rustref outdated` whether the current stable
Rust release (or a new edition) is newer than what the live site was built from, and rebuilds
only then, so a new Rust release appears on the site the morning after it ships. You can run
the same check locally: `rustref outdated https://rustreference.org` or `rustref outdated site`.
GitHub switches off scheduled workflows in repositories with no activity for 60 days; the
scheduled run re-enables itself through the API each day to prevent that.

Every scheduled or hand-started run that publishes tags the commit it built with the Rust
version the site opens by default, so `v1.101.0` marks the code that produced the site for
Rust 1.101.0 (`git tag -n` lists them with their messages). A tag that already exists is left
alone, so a later rebuild for the same Rust release does not move it. These tags do not start
another run. To rebuild by hand, prefer the Actions tab over pushing a tag of your own, so
that `v` tags keep meaning Rust versions.

## What you get

| cppreference | rustref |
|---|---|
| Main page with library areas | Main page: language chapters, editions, releases, library categories |
| `C++11`, `C++17`, `C++20` pages | `editions/rust-2015.html` … `rust-2024.html`: edition changes (from the Edition Guide), plus the language and library features added while each edition was the newest |
| Compiler support and DR lists | `releases/1.NN.0.html`: release notes plus a computed list of every API stabilized in that release |
| Standard library headers | `library/index.html`: crates and modules; `library/<category>.html` for "Containers library" and similar |
| `std::vector` page | `std/vec/struct.Vec.html`: declaration box, short description, member tables with `(since 1.x)` marks, trait implementations, then examples and notes |
| `std::vector::push_back` | `std/vec/struct.Vec/method.push.html`: one page per member, with overloads numbered (1), (2) and so on |
| Language pages | `reference/…`: The Rust Reference of that release, re-rendered in the same frame; `language.html` is the index |

Library page URLs follow rustdoc's layout (`std/vec/struct.Vec.html#method.push`), so links
written for doc.rust-lang.org, such as those in the Reference and the release notes, work
inside the site. Links to books that aren't included (The Book, Cargo, rustc) go to
doc.rust-lang.org for the same version.

## Where the content comes from

| Content | Source | Notes |
|---|---|---|
| Library | `rust-docs-json` component (rustdoc JSON) | Published only for nightlies (from late 2022 on). For release 1.N, rustref uses the last 1.N nightly, which is the nightly that became the 1.N beta and stable. |
| Language and Edition Guide | `rust-docs` component of the selected release | Available for every release. |
| Release notes | `RELEASES.md` in rust-lang/rust | Fetched from `main`, cached per day, cut at the selected version. Falls back to the release tag, then to any cached copy. `--no-releases` skips it. |

Every standard library item records the release that stabilized it (`#[stable(since = "…")]`).
rustref uses this in three ways:

* it leaves out anything stabilized after the selected release, and every unstable item
  unless you pass `--include-unstable`;
* it shows `(since 1.x)` marks, like cppreference's `(C++11)`;
* it computes the "stabilized in this release" lists on release and edition pages.

For releases older than the rustdoc JSON (before about 1.65), rustref reconstructs the API
from the oldest available JSON by applying that cut. A banner on every page says so. The
API list is exact; the descriptions are the slightly newer ones.

The rustdoc JSON format changes often (v22 in 2022, v61 at the end of 2026). rustref reads it
through version-tolerant accessors rather than a pinned `rustdoc-types` crate, so older and
newer toolchains keep working.

## Commands

```
rustref build <VERSION> [-o DIR] [--include-unstable] [--include-arch] [--exclude PATH]...
                        [--json-dir DIR] [--docs-dir DIR] [--releases-file FILE] [--no-releases]
rustref resolve <VERSION>    # show which artifacts a version maps to
rustref versions             # current stable/beta/nightly and the known editions
rustref publish [-o DIR] [--also VERSION]... [--no-editions] [--check] [--archive]
rustref outdated <URL|DIR>     # is a published site behind the current stable release?
rustref index <DIR>          # rebuild DIR's index.html, versions.html and versions.js
rustref check <DIR> [-v]     # verify every internal link and #anchor of a generated site
```

`VERSION` can be `stable`, `beta`, `nightly`, `nightly-YYYY-MM-DD`, `1.NN`, `1.NN.P`, or an
edition year (`2015`, `2018`, `2021`, `2024`).

Global options:

* `--cache DIR`: where downloads are kept. Defaults to `$XDG_CACHE_HOME/rustref` or
  `~/.cache/rustref`. A build downloads about 50–100 MB per version, mostly the `rust-docs` tarball.
* `--offline`: use only cached downloads.
* `--edition-start YEAR=1.NN`: declare a new edition before rustref knows about it.

### Future versions and editions

* **New releases** need no changes: `rustref build stable` finds them through the official
  channel manifests.
* **New editions** need no changes either. When the release notes announce one ("The 2027
  Edition is now stable"), rustref adds it, starting at that release, and `publish` adds the
  previous edition's last release to the version menu. Before that, an edition described in the
  Edition Guide is shown as "upcoming". `--edition-start 2027=1.NN` overrides the detection.
* **New library modules** appear on module and crate pages automatically. Until they are
  added to a category in `src/catalog.rs`, the main page lists them under "Other modules".
* **New rustdoc JSON fields** only matter if a renamed field breaks rendering. The accessors in
  `src/json.rs` accept every known spelling, so add the new spelling there.
* **Your own documentation:** `--json-dir` and `--docs-dir` accept JSON or books you built
  yourself (for example from a rust-lang/rust checkout).

## Source layout

| File | Purpose |
|---|---|
| `src/dist.rs` | channel manifests, version → artifact resolution, download cache |
| `src/json.rs` | version-tolerant rustdoc JSON access and stability parsing |
| `src/model.rs` | crate walk, canonical pages, impls, members, version cut |
| `src/types.rs` | signatures and declarations as highlighted, linked HTML |
| `src/markdown.rs` | doc Markdown, intra-doc links, code blocks |
| `src/highlight.rs` | Rust syntax highlighter |
| `src/pages.rs` | library page layouts |
| `src/catalog.rs` | library categories and the main page boxes |
| `src/books.rs` | re-rendering the mdBook Reference and Edition Guide |
| `src/releases.rs` | release pages |
| `src/editions.rs` | edition pages |
| `src/site.rs` | build orchestration |
| `src/check.rs` | link checker |
| `src/versions.rs` | the multi-version index, redirect and version-menu data |
| `src/archive.rs` | the downloadable archive of a published site |
| `assets/` | stylesheet and search script, embedded into the binary |

## License

The rustref source code is released under the MIT License; see [LICENSE](LICENSE).

### Generated content

Generated pages contain documentation from the Rust project, © The Rust Project Developers,
dual-licensed under Apache-2.0 and MIT. The footer of every page says so.
