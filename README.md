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

Open `site/index.html` (a list of all generated versions) or the `index.html` of one
version. The site is plain HTML and CSS with a small search script. It works from
`file://` or from any static web server.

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
rustref index <DIR>          # rebuild DIR/index.html, the list of generated versions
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
* **New editions** are picked up from the Edition Guide's table of contents. Until the
  edition is stable it is marked "upcoming". Its first stable release goes in `builtin()` in
  `src/editions.rs`, or you can pass `--edition-start 2027=1.NN`.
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
| `src/versions.rs` | the multi-version index |
| `assets/` | stylesheet and search script, embedded into the binary |

## License of generated content

Generated pages contain documentation from the Rust project, © The Rust Project Developers,
dual-licensed under Apache-2.0 and MIT. The footer of every page says so.
