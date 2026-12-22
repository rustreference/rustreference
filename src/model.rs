//! The documentation database: which pages exist, where they live, and what is on them.
//!
//! Crates are walked from their root modules following public items and re-exports,
//! `std` first, so an item shared by core/alloc/std gets exactly one page (at its
//! `std` path, like cppreference documents one `std::vector`), with the other paths
//! recorded as aliases. Items are filtered by stability against the requested version:
//! anything stabilized later, or never stabilized, is left out.

use crate::dist::Version;
use crate::json::{self, arr, flag, get, id_str, ids, kind_inner, Crate, Id, Kind, Stab};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

pub type CrateIdx = usize;
pub type PageIdx = usize;

#[derive(Clone)]
pub struct Child {
    pub name: String,
    pub page: PageIdx,
}

#[derive(Clone)]
pub struct Decl {
    pub krate: CrateIdx,
    pub id: Id,
    /// The impl block the member comes from (None for trait items).
    pub impl_id: Option<Id>,
    pub stab: Stab,
    pub explicit: bool,
}

#[derive(Clone)]
pub struct Member {
    pub name: String,
    pub kind: Kind,
    /// "method", "tymethod", "associatedconstant", "associatedtype"
    pub prefix: &'static str,
    pub decls: Vec<Decl>,
    pub url: String,
    pub required: bool,
}

impl Member {
    pub fn anchor(&self) -> String {
        format!("{}.{}", self.prefix, self.name)
    }
}

#[derive(Clone)]
pub struct ImplRef {
    pub krate: CrateIdx,
    pub id: Id,
    pub trait_page: Option<PageIdx>,
    pub stab: Stab,
    pub explicit: bool,
    pub synthetic: bool,
    pub blanket: bool,
    pub negative: bool,
}

pub struct Page {
    pub kind: Kind,
    pub krate: CrateIdx,
    pub id: Id,
    pub name: String,
    pub path: Vec<String>,
    pub url: String,
    pub stab: Stab,
    /// Stability comes from the item itself, not inherited from its module.
    pub explicit: bool,
    pub parent: Option<PageIdx>,
    pub aliases: Vec<String>,
    pub children: Vec<Child>,
    pub members: Vec<Member>,
    pub impls: Vec<ImplRef>,
    pub implementors: Vec<ImplRef>,
    /// "Methods from Deref<Target = X>": the target page.
    pub deref_target: Option<PageIdx>,
}

impl Page {
    pub fn path_str(&self) -> String {
        self.path.join("::")
    }
    pub fn dir(&self) -> String {
        match self.url.rfind('/') {
            Some(i) => self.url[..i].to_string(),
            None => String::new(),
        }
    }
}

pub struct Db {
    pub crates: Vec<Crate>,
    pub version: Version,
    pub json_version: Version,
    pub include_unstable: bool,
    pub pages: Vec<Page>,
    pub roots: Vec<PageIdx>,
    pub by_ref: HashMap<(CrateIdx, Id), PageIdx>,
    /// item path (any alias, "::"-joined) -> page
    pub by_path: HashMap<String, PageIdx>,
    /// member item -> URL (member page, or owner page anchor for trait-impl members)
    pub member_urls: HashMap<(CrateIdx, Id), String>,
    pub primitives: HashMap<String, PageIdx>,
    /// Every page URL the site will contain (item and member pages).
    pub url_set: HashSet<String>,
    pub doc_version: String,
}

pub struct Options {
    pub doc_version: String,
    pub version: Version,
    pub json_version: Version,
    pub include_unstable: bool,
    pub exclude: Vec<String>,
}

impl Db {
    pub fn item(&self, k: CrateIdx, id: &str) -> Option<&Value> {
        self.crates[k].item(id)
    }

    /// Resolves an id appearing in crate `k` to the crate and local id that define it.
    pub fn resolve(&self, k: CrateIdx, id: &str) -> Option<(CrateIdx, Id)> {
        resolve_in(&self.crates, k, id)
    }

    /// URL for an id used in crate `k` (a type in a signature, an intra-doc link, ...).
    pub fn url_for(&self, k: CrateIdx, id: &str) -> Option<String> {
        let (k2, id2) = self.resolve(k, id)?;
        if let Some(p) = self.by_ref.get(&(k2, id2.clone())) {
            return Some(self.pages[*p].url.clone());
        }
        if let Some(u) = self.member_urls.get(&(k2, id2.clone())) {
            return Some(u.clone());
        }
        // Not walked (e.g. reached only through a path): try by path.
        let path = self.crates[k].paths.get(id).map(|p| p.path.join("::"))?;
        self.by_path.get(&path).map(|p| self.pages[*p].url.clone())
    }

    pub fn allowed(&self, st: &Stab) -> bool {
        allowed(self.version, self.include_unstable, st)
    }
}

fn allowed(version: Version, unstable: bool, st: &Stab) -> bool {
    match st {
        Stab::Stable(v) => v.minor_key() <= version.minor_key(),
        Stab::Unstable(_) => unstable,
        Stab::Inherit => true,
    }
}

/// Stability of an item reached through a re-export: the stricter of both.
fn combine(a: &Stab, b: &Stab) -> Stab {
    match (a, b) {
        (Stab::Inherit, x) | (x, Stab::Inherit) => x.clone(),
        (Stab::Unstable(f), _) | (_, Stab::Unstable(f)) => Stab::Unstable(f.clone()),
        (Stab::Stable(x), Stab::Stable(y)) => Stab::Stable(*x.max(y)),
    }
}

fn inherit(own: Stab, parent: &Stab) -> (Stab, bool) {
    match own {
        Stab::Inherit => (parent.clone(), false),
        s => (s, true),
    }
}

pub fn resolve_in(crates: &[Crate], k: CrateIdx, id: &str) -> Option<(CrateIdx, Id)> {
    let c = &crates[k];
    if let Some(item) = c.item(id) {
        let cid = id_str(&item["crate_id"]).unwrap_or_else(|| "0".into());
        if cid == "0" {
            return Some((k, id.to_string()));
        }
    }
    let info = c.paths.get(id)?;
    let cname = if info.crate_id == "0" {
        c.name.clone()
    } else {
        c.external.get(&info.crate_id)?.clone()
    };
    let k2 = crates.iter().position(|x| x.name == cname)?;
    if k2 == k {
        return c.has(id).then(|| (k, id.to_string()));
    }
    let cands = crates[k2].local_paths.get(&info.path.join("::"))?;
    let lid = cands.iter().find(|(_, kind)| *kind == info.kind).or_else(|| cands.first())?;
    Some((k2, lid.0.clone()))
}

/// The page a primitive-like `for` type of an impl belongs to.
pub fn primitive_name(ty: &Value) -> Option<String> {
    let obj = ty.as_object()?;
    let (k, v) = obj.iter().next()?;
    Some(
        match k.as_str() {
            "primitive" => v.as_str()?.to_string(),
            "slice" => "slice".into(),
            "array" => "array".into(),
            "tuple" => {
                if arr(v).is_empty() {
                    "unit".into()
                } else {
                    "tuple".into()
                }
            }
            "borrowed_ref" => "reference".into(),
            "raw_pointer" => "pointer".into(),
            "function_pointer" => "fn".into(),
            _ => return None,
        },
    )
}

struct Builder<'a> {
    crates: &'a [Crate],
    opts: &'a Options,
    pages: Vec<Page>,
    by_ref: HashMap<(CrateIdx, Id), PageIdx>,
    by_path: HashMap<String, PageIdx>,
    primitives: HashMap<String, PageIdx>,
    used_urls: HashSet<String>,
}

impl<'a> Builder<'a> {
    fn stab(&self, item: &Value) -> Stab {
        json::stability(item, self.opts.json_version)
    }

    fn excluded(&self, path: &[String], kind: Kind) -> bool {
        let p = path.join("::");
        self.opts.exclude.iter().any(|e| match e.strip_suffix("::*") {
            Some(base) => kind == Kind::Module && p.starts_with(&format!("{base}::")),
            None => p == *e || p.starts_with(&format!("{e}::")),
        })
    }

    fn unique_url(&mut self, url: String) -> String {
        if self.used_urls.insert(url.to_lowercase()) {
            return url;
        }
        // Distinct items that would collide (also on case-insensitive filesystems).
        let base = url.trim_end_matches(".html").to_string();
        for n in 2.. {
            let u = format!("{base}-{n}.html");
            if self.used_urls.insert(u.to_lowercase()) {
                return u;
            }
        }
        unreachable!()
    }

    fn add_page(&mut self, mut page: Page) -> PageIdx {
        page.url = self.unique_url(page.url.clone());
        let idx = self.pages.len();
        self.by_ref.insert((page.krate, page.id.clone()), idx);
        self.by_path.entry(page.path_str()).or_insert(idx);
        // The defining path (often in a private module, e.g.
        // core::iter::traits::iterator::Iterator) resolves links but is not shown.
        if let Some(info) = self.crates[page.krate].paths.get(&page.id) {
            self.by_path.entry(info.path.join("::")).or_insert(idx);
        }
        self.pages.push(page);
        idx
    }

    /// Direct children of a module, with `use` items resolved and globs expanded.
    /// Returns (name, crate, id, stability of the re-export).
    fn module_children(&self, k: CrateIdx, mid: &str, depth: u32) -> Vec<(String, CrateIdx, Id, Stab)> {
        let mut out = Vec::new();
        let Some(m) = self.crates[k].item(mid) else { return out };
        let (_, inner) = kind_inner(m);
        for cid in ids(&inner["items"]) {
            let Some(item) = self.crates[k].item(&cid) else { continue };
            if !json::is_public(item) || json::is_hidden(item) {
                continue;
            }
            let (kind, inner) = kind_inner(item);
            if kind == Kind::Use {
                let use_stab = self.stab(item);
                let Some(tid) = id_str(&inner["id"]) else { continue };
                let Some((k2, id2)) = resolve_in(self.crates, k, &tid) else { continue };
                if flag(inner, &["is_glob", "glob"]) {
                    if depth < 4 {
                        for (n, k3, id3, st) in self.module_children(k2, &id2, depth + 1) {
                            out.push((n, k3, id3, combine(&use_stab, &st)));
                        }
                    }
                } else {
                    let name = json::s(&inner["name"]).to_string();
                    out.push((name, k2, id2, use_stab));
                }
            } else if kind != Kind::Impl && kind != Kind::ExternCrate && kind != Kind::Other {
                out.push((json::name(item).to_string(), k, cid, Stab::Inherit));
            }
        }
        // A glob re-export never shadows an explicit item of the same name.
        let mut seen = HashSet::new();
        out.retain(|(n, k2, id2, _)| {
            let kind = self.crates[*k2].item(id2).map(json::kind).unwrap_or(Kind::Other);
            let ns = match kind {
                Kind::Macro | Kind::ProcMacro => 1,
                Kind::Primitive => 2,
                _ => 0,
            };
            seen.insert((n.clone(), ns))
        });
        out
    }

    fn module_page(&mut self, k: CrateIdx, mid: &Id, path: Vec<String>, parent: Option<PageIdx>, stab: Stab, explicit: bool) -> PageIdx {
        let url = format!("{}/index.html", path.join("/"));
        self.add_page(Page {
            kind: Kind::Module,
            krate: k,
            id: mid.clone(),
            name: path.last().cloned().unwrap_or_default(),
            path,
            url,
            stab,
            explicit,
            parent,
            aliases: vec![],
            children: vec![],
            members: vec![],
            impls: vec![],
            implementors: vec![],
            deref_target: None,
        })
    }

    /// Walks a crate breadth-first, so every item gets its shortest path as its
    /// canonical one (`std::vec::Vec`, not `std::prelude::v1::Vec`). Preludes and
    /// other re-export-only modules are visited last.
    fn walk_crate(&mut self, k: CrateIdx, root: &Id, name: &str, stab: Stab, explicit: bool) -> PageIdx {
        let me = self.module_page(k, root, vec![name.to_string()], None, stab, explicit);
        let mut queue = VecDeque::from([me]);
        let mut deferred = VecDeque::new();
        while let Some(m) = queue.pop_front().or_else(|| deferred.pop_front()) {
            self.process_module(m, &mut queue, &mut deferred);
        }
        me
    }

    fn process_module(&mut self, me: PageIdx, queue: &mut VecDeque<PageIdx>, deferred: &mut VecDeque<PageIdx>) {
        let k = self.pages[me].krate;
        let mid = self.pages[me].id.clone();
        let path = self.pages[me].path.clone();
        let stab = self.pages[me].stab.clone();
        let mut children = Vec::new();
        for (name, k2, id2, use_stab) in self.module_children(k, &mid, 0) {
            let Some(child) = self.crates[k2].item(&id2) else { continue };
            if json::is_hidden(child) {
                continue;
            }
            let (kind, inner) = kind_inner(child);
            let own = combine(&use_stab, &self.stab(child));
            let (cstab, cexplicit) = inherit(own, &stab);
            if !allowed(self.opts.version, self.opts.include_unstable, &cstab) {
                continue;
            }
            let mut cpath = path.clone();
            cpath.push(name.clone());
            if self.excluded(&cpath, kind) {
                continue;
            }
            let path_key = cpath.join("::");
            if let Some(&existing) = self.by_ref.get(&(k2, id2.clone())) {
                // Already documented elsewhere: list it here, record the alias.
                self.by_path.entry(path_key.clone()).or_insert(existing);
                if self.pages[existing].path_str() != path_key && !self.pages[existing].aliases.contains(&path_key) {
                    self.pages[existing].aliases.push(path_key);
                }
                children.push(Child { name, page: existing });
                continue;
            }
            if kind == Kind::Module {
                if flag(inner, &["is_stripped"]) {
                    continue;
                }
                let late = path.iter().chain(std::iter::once(&name)).any(|s| is_reexport_only(s));
                let p = self.module_page(k2, &id2, cpath, Some(me), cstab, cexplicit);
                if late {
                    deferred.push_back(p);
                } else {
                    queue.push_back(p);
                }
                children.push(Child { name, page: p });
                continue;
            }
            if kind == Kind::Primitive {
                let pname = json::s(&inner["name"]).to_string();
                let pname = if pname.is_empty() { name.clone() } else { pname };
                if let Some(&existing) = self.primitives.get(&pname) {
                    children.push(Child { name: pname, page: existing });
                    continue;
                }
                let url = format!("{}/primitive.{}.html", path[0], pname);
                let p = self.add_page(Page {
                    kind,
                    krate: k2,
                    id: id2,
                    name: pname.clone(),
                    path: vec![path[0].clone(), "primitive".into(), pname.clone()],
                    url,
                    stab: cstab,
                    explicit: cexplicit,
                    parent: Some(me),
                    aliases: vec![],
                    children: vec![],
                    members: vec![],
                    impls: vec![],
                    implementors: vec![],
                    deref_target: None,
                });
                self.primitives.insert(pname.clone(), p);
                children.push(Child { name: pname, page: p });
                continue;
            }
            if matches!(kind, Kind::Use | Kind::Impl | Kind::Other | Kind::ExternCrate | Kind::Variant | Kind::StructField) {
                continue;
            }
            // Macros live at the crate root in rustdoc's layout.
            let dir = if matches!(kind, Kind::Macro | Kind::ProcMacro) && path.len() == 1 {
                path[0].clone()
            } else {
                path.join("/")
            };
            let url = format!("{dir}/{}.{}.html", kind.url_prefix(), name);
            let p = self.add_page(Page {
                kind,
                krate: k2,
                id: id2,
                name: name.clone(),
                path: cpath,
                url,
                stab: cstab,
                explicit: cexplicit,
                parent: Some(me),
                aliases: vec![],
                children: vec![],
                members: vec![],
                impls: vec![],
                implementors: vec![],
                deref_target: None,
            });
            children.push(Child { name, page: p });
        }
        children.sort_by(|a, b| {
            let ka = self.pages[a.page].kind.order();
            let kb = self.pages[b.page].kind.order();
            ka.cmp(&kb).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        children.dedup_by(|a, b| a.page == b.page && a.name == b.name);
        self.pages[me].children = children;
    }
}

/// Modules that only re-export items documented elsewhere.
fn is_reexport_only(name: &str) -> bool {
    name == "prelude" || name.starts_with("rust_20") || name.starts_with("__") || name.starts_with("ambiguous")
}

/// Crates walked as documentation roots, in priority order.
pub const ROOT_ORDER: &[&str] = &["std", "core", "alloc", "proc_macro", "test"];

pub fn build(crates: Vec<Crate>, opts: &Options) -> Db {
    let mut b = Builder {
        crates: &crates,
        opts,
        pages: vec![],
        by_ref: HashMap::new(),
        by_path: HashMap::new(),
        primitives: HashMap::new(),
        used_urls: HashSet::new(),
    };
    let mut roots = Vec::new();
    for name in ROOT_ORDER {
        let Some(k) = crates.iter().position(|c| c.name == *name) else { continue };
        let root = crates[k].root.clone();
        let Some(item) = crates[k].item(&root) else { continue };
        let st = b.stab(item);
        let (st, explicit) = inherit(st, &Stab::Stable(Version::new(1, 0, 0)));
        if !allowed(opts.version, opts.include_unstable, &st) {
            continue;
        }
        let p = b.walk_crate(k, &root, name, st, explicit);
        roots.push(p);
    }
    let Builder { pages, by_ref, by_path, primitives, .. } = b;
    let mut db = Db {
        version: opts.version,
        json_version: opts.json_version,
        include_unstable: opts.include_unstable,
        crates: vec![],
        pages,
        roots,
        by_ref,
        by_path,
        member_urls: HashMap::new(),
        primitives,
        url_set: HashSet::new(),
        doc_version: opts.doc_version.clone(),
    };
    db.crates = crates;
    collect_impls(&mut db);
    collect_members(&mut db);
    db.url_set = db.pages.iter().flat_map(|p| std::iter::once(p.url.clone()).chain(p.members.iter().map(|m| m.url.clone()))).collect();
    db
}

/// Attaches every impl block of every crate to the type it is for and to the trait it implements.
fn collect_impls(db: &mut Db) {
    let mut seen = HashSet::new();
    let mut for_type: Vec<(PageIdx, ImplRef)> = vec![];
    let mut for_trait: Vec<(PageIdx, ImplRef)> = vec![];
    // rustdoc inlines other crates' impls into a crate's JSON (e.g. core's `impl i32`
    // into std.json), dropping their #[stable] attributes. Use the originals.
    let foreign_srcs: Vec<(usize, String)> = db
        .crates
        .iter()
        .enumerate()
        .map(|(i, c)| (i, format!("library/{}/src/", c.name)))
        .collect();
    for k in 0..db.crates.len() {
        let mut list = db.crates[k].impl_ids();
        list.sort();
        for iid in list {
            let Some(item) = db.crates[k].item(&iid) else { continue };
            let (kind, inner) = kind_inner(item);
            if kind != Kind::Impl || json::is_hidden(item) {
                continue;
            }
            let file = json::s(&item["span"]["filename"]);
            let is_blanket = !get(inner, &["blanket_impl"]).is_null();
            let foreign_id = id_str(&item["crate_id"]).map(|c| c != "0").unwrap_or(false);
            if !is_blanket && (foreign_id || foreign_srcs.iter().any(|(i, src)| *i != k && file.contains(src.as_str()))) {
                continue;
            }
            let ty = get(inner, &["for"]);
            let target_page = if let Some(rp) = ty.get("resolved_path") {
                get(rp, &["id"]).pipe(id_str).and_then(|id| db.resolve(k, &id)).and_then(|r| db.by_ref.get(&r).copied())
            } else {
                primitive_name(ty).and_then(|n| db.primitives.get(&n).copied())
            };
            let tr = get(inner, &["trait"]);
            let trait_page = if tr.is_null() {
                None
            } else {
                match id_str(&tr["id"]).and_then(|id| db.resolve(k, &id)).and_then(|r| db.by_ref.get(&r).copied()) {
                    Some(p) => Some(p),
                    None => continue, // private or unstable trait
                }
            };
            if trait_page.is_none() && target_page.is_none() {
                continue;
            }
            // Implementations from crates that don't define either side are found
            // once per crate; the (crate, id) pair is unique.
            if !seen.insert((k, iid.clone())) {
                continue;
            }
            let synthetic = flag(inner, &["is_synthetic", "synthetic"]);
            let blanket = !get(inner, &["blanket_impl"]).is_null();
            let negative = flag(inner, &["is_negative", "negative"]);
            let parent_stab = target_page
                .map(|p| db.pages[p].stab.clone())
                .unwrap_or(Stab::Inherit);
            // An inherent impl block's own stability (newer formats record one, e.g.
            // when the block also holds an unstable constructor) says nothing about
            // its members, which carry their own; only trait impls are filtered here.
            let (st, explicit) = match trait_page {
                Some(_) => inherit(json::stability(item, db.json_version), &parent_stab),
                None => (parent_stab.clone(), false),
            };
            let st = match (&st, trait_page) {
                // An impl can't be more stable than its trait.
                (_, Some(tp)) => combine(&st, &db.pages[tp].stab).pipe(|c| if explicit { st.clone() } else { c }),
                _ => st,
            };
            if !db.allowed(&st) {
                continue;
            }
            let r = ImplRef {
                krate: k,
                id: iid,
                trait_page,
                stab: st,
                explicit,
                synthetic,
                blanket,
                negative,
            };
            if let Some(tp) = target_page {
                for_type.push((tp, r.clone()));
            }
            if let Some(tr) = trait_page {
                if !synthetic && !blanket {
                    for_trait.push((tr, r));
                }
            }
        }
    }
    for (p, r) in for_type {
        db.pages[p].impls.push(r);
    }
    for (p, r) in for_trait {
        db.pages[p].implementors.push(r);
    }
}

trait Pipe: Sized {
    fn pipe<R>(self, f: impl FnOnce(Self) -> R) -> R {
        f(self)
    }
}
impl<T> Pipe for T {}

fn member_prefix(kind: Kind, in_trait: bool, has_body: bool) -> &'static str {
    match kind {
        Kind::Function if in_trait && !has_body => "tymethod",
        Kind::Function => "method",
        Kind::AssocConst => "associatedconstant",
        Kind::AssocType => "associatedtype",
        _ => "item",
    }
}

fn collect_members(db: &mut Db) {
    let mut member_urls = HashMap::new();
    for p in 0..db.pages.len() {
        let kind = db.pages[p].kind;
        if !(kind.is_type_like() || kind == Kind::Trait) {
            continue;
        }
        let base = db.pages[p].url.trim_end_matches(".html").to_string();
        let page_url = db.pages[p].url.clone();
        let parent_stab = db.pages[p].stab.clone();
        let mut groups: BTreeMap<(u8, String), Member> = BTreeMap::new();
        let add = |db: &Db, groups: &mut BTreeMap<(u8, String), Member>, k: CrateIdx, id: Id, impl_id: Option<Id>, outer: &Stab, in_trait: bool| {
            let Some(item) = db.item(k, &id) else { return };
            if json::is_hidden(item) || (!in_trait && !json::is_public(item)) {
                return;
            }
            let (mk, inner) = kind_inner(item);
            if !matches!(mk, Kind::Function | Kind::AssocConst | Kind::AssocType) {
                return;
            }
            let (st, explicit) = inherit(json::stability(item, db.json_version), outer);
            if !db.allowed(&st) {
                return;
            }
            let has_body = flag(inner, &["has_body"]) || !get(inner, &["default", "value"]).is_null() || !in_trait;
            let prefix = member_prefix(mk, in_trait, has_body);
            let name = json::name(item).to_string();
            let order = match mk {
                Kind::AssocType => 0,
                Kind::AssocConst => 1,
                _ => 2,
            };
            let g = groups.entry((order, name.clone())).or_insert_with(|| Member {
                url: format!("{base}/{prefix}.{name}.html"),
                name: name.clone(),
                kind: mk,
                prefix,
                decls: vec![],
                required: in_trait && !has_body,
            });
            g.decls.push(Decl { krate: k, id, impl_id, stab: st, explicit });
        };
        if kind == Kind::Trait {
            let k = db.pages[p].krate;
            let item = db.item(k, &db.pages[p].id.clone()).cloned().unwrap_or(Value::Null);
            let (_, inner) = kind_inner(&item);
            for id in ids(&inner["items"]) {
                add(db, &mut groups, k, id, None, &parent_stab, true);
            }
        } else {
            let impls: Vec<ImplRef> = db.pages[p].impls.clone();
            for r in impls.iter().filter(|r| r.trait_page.is_none()) {
                let item = db.item(r.krate, &r.id).cloned().unwrap_or(Value::Null);
                let (_, inner) = kind_inner(&item);
                for id in ids(&inner["items"]) {
                    add(db, &mut groups, r.krate, id, Some(r.id.clone()), &r.stab, false);
                }
            }
            // Members of trait impls link to the trait-implementation table.
            for r in impls.iter().filter(|r| r.trait_page.is_some()) {
                let item = db.item(r.krate, &r.id).cloned().unwrap_or(Value::Null);
                let (_, inner) = kind_inner(&item);
                for id in ids(&inner["items"]) {
                    member_urls.insert((r.krate, id), format!("{page_url}#impl-{}", r.id));
                }
            }
            db.pages[p].deref_target = deref_target(db, &impls);
        }
        let members: Vec<Member> = groups.into_values().collect();
        for m in &members {
            for d in &m.decls {
                member_urls.insert((d.krate, d.id.clone()), m.url.clone());
            }
        }
        db.pages[p].members = members;
    }
    // Enum variants and struct fields link to anchors on their owner's page.
    for p in 0..db.pages.len() {
        let pg = &db.pages[p];
        if !matches!(pg.kind, Kind::Enum | Kind::Struct | Kind::Union) {
            continue;
        }
        let Some(item) = db.item(pg.krate, &pg.id) else { continue };
        let (_, inner) = kind_inner(item);
        let mut subs = ids(&inner["variants"]);
        subs.extend(ids(&inner["fields"]));
        if let Some(kd) = inner.get("kind") {
            subs.extend(ids(&kd["plain"]["fields"]));
            subs.extend(ids(&kd["tuple"]));
        }
        for id in subs {
            if let Some(it) = db.item(pg.krate, &id) {
                let prefix = if json::kind(it) == Kind::Variant { "variant" } else { "structfield" };
                member_urls.insert((pg.krate, id), format!("{}#{prefix}.{}", pg.url, json::name(it)));
            }
        }
    }
    db.member_urls.extend(member_urls);
}

/// For `impl Deref for X { type Target = Y; }`, the page of Y.
fn deref_target(db: &Db, impls: &[ImplRef]) -> Option<PageIdx> {
    for r in impls {
        let tp = r.trait_page?;
        if db.pages[tp].path_str() != "std::ops::Deref" && db.pages[tp].path_str() != "core::ops::Deref" {
            continue;
        }
        let item = db.item(r.krate, &r.id)?;
        let (_, inner) = kind_inner(item);
        for id in ids(&inner["items"]) {
            let Some(it) = db.item(r.krate, &id) else { continue };
            let (k, ai) = kind_inner(it);
            if k != Kind::AssocType || json::name(it) != "Target" {
                continue;
            }
            let ty = get(ai, &["type", "default"]);
            if let Some(rp) = ty.get("resolved_path") {
                let id = id_str(&rp["id"])?;
                let r2 = db.resolve(r.krate, &id)?;
                return db.by_ref.get(&r2).copied();
            }
            return primitive_name(ty).and_then(|n| db.primitives.get(&n).copied());
        }
    }
    None
}

impl Db {
    /// Every explicitly versioned API, grouped by the release that stabilized it:
    /// (version) -> [(label, url, kind label)].
    pub fn stabilizations(&self) -> BTreeMap<(u32, u32), Vec<(String, String, &'static str)>> {
        let mut out: BTreeMap<(u32, u32), Vec<(String, String, &'static str)>> = BTreeMap::new();
        let newer = |v: &Version, parent: &Stab| match parent {
            Stab::Stable(pv) => pv.minor_key() < v.minor_key(),
            _ => true,
        };
        for pg in &self.pages {
            // Primitive members read better as `char::MIN` than `std::primitive::char::MIN`.
            let display = if pg.kind == Kind::Primitive { pg.name.clone() } else { pg.path_str() };
            if let (Stab::Stable(v), true) = (&pg.stab, pg.explicit) {
                if pg.kind != Kind::Module || pg.parent.is_some() {
                    out.entry(v.minor_key()).or_default().push((display.clone(), pg.url.clone(), pg.kind.label()));
                }
            }
            // Enum variants added after their enum (e.g. new io::ErrorKind variants).
            if pg.kind == Kind::Enum {
                if let Some(item) = self.item(pg.krate, &pg.id) {
                    for vid in ids(&kind_inner(item).1["variants"]) {
                        let Some(var) = self.item(pg.krate, &vid) else { continue };
                        if let Stab::Stable(v) = json::stability(var, self.json_version) {
                            if newer(&v, &pg.stab) && self.allowed(&Stab::Stable(v)) {
                                out.entry(v.minor_key()).or_default().push((
                                    format!("{display}::{}", json::name(var)),
                                    format!("{}#variant.{}", pg.url, json::name(var)),
                                    "variant",
                                ));
                            }
                        }
                    }
                }
            }
            // Trait implementations stabilized after both the type and the trait.
            for r in &pg.impls {
                let (Stab::Stable(v), true, Some(tp)) = (&r.stab, r.explicit, r.trait_page) else { continue };
                if r.synthetic || r.blanket || !newer(v, &pg.stab) || !newer(v, &self.pages[tp].stab) {
                    continue;
                }
                let neg = if r.negative { "!" } else { "" };
                let label = format!("{neg}{} for {display}", self.pages[tp].name);
                out.entry(v.minor_key()).or_default().push((label, format!("{}#impl-{}", pg.url, r.id), "trait impl"));
            }
            for m in &pg.members {
                // Report a member at the first version any of its overloads appeared.
                let first = m
                    .decls
                    .iter()
                    .filter(|d| d.explicit)
                    .filter_map(|d| match &d.stab {
                        Stab::Stable(v) => Some(*v),
                        _ => None,
                    })
                    .min();
                if let Some(v) = first {
                    let parent_v = match &pg.stab {
                        Stab::Stable(pv) => Some(*pv),
                        _ => None,
                    };
                    if parent_v.map(|pv| pv.minor_key() < v.minor_key()).unwrap_or(true) {
                        let label = match m.kind {
                            Kind::Function => "method",
                            k => k.label(),
                        };
                        out.entry(v.minor_key())
                            .or_default()
                            .push((format!("{display}::{}", m.name), m.url.clone(), label));
                    }
                }
            }
        }
        for list in out.values_mut() {
            list.sort();
            list.dedup();
        }
        out
    }
}
