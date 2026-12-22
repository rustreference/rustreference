//! Library pages in cppreference layout: module ("header") pages, type and trait
//! pages with member tables, one page per member (overloads numbered), and free items.

use crate::catalog::Catalog;
use crate::json::{self, get, ids, kind_inner, Id, Kind, Stab};
use crate::layout::{h3, mark, DclTable, DscTable, Frame};
use crate::markdown::{self, Resolve};
use crate::model::{CrateIdx, Db, Decl, ImplRef, Member, Page, PageIdx};
use crate::types::{esc, Ctx};
use serde_json::Value;
use std::collections::HashMap;

pub struct DocResolver<'a> {
    pub db: &'a Db,
    pub k: CrateIdx,
    pub links: HashMap<String, Id>,
    pub base: String,
    /// For member pages: the owner type's page, which holds rustdoc-style
    /// `#method.x` anchors that doc text refers to.
    pub owner: Option<String>,
    /// Heading ids defined by the docs being rendered.
    pub local_headings: Vec<String>,
}

impl<'a> DocResolver<'a> {
    pub fn for_item(db: &'a Db, k: CrateIdx, item: &Value, base: &str) -> Self {
        DocResolver { db, k, links: json::links(item), base: base.to_string(), owner: None, local_headings: vec![] }
    }
}

const RUSTDOC_ANCHORS: &[&str] = &["#method.", "#tymethod.", "#associatedconstant.", "#associatedtype.", "#variant.", "#structfield.", "#impl-"];

impl Resolve for DocResolver<'_> {
    fn resolve(&self, target: &str) -> Option<String> {
        if let Some(owner) = &self.owner {
            if RUSTDOC_ANCHORS.iter().any(|a| target.starts_with(a)) {
                return Some(format!("{owner}{target}"));
            }
            // A heading of the owner's docs (e.g. Vec's "#capacity-and-reallocation"),
            // unless the member's own docs define it.
            if let Some(frag) = target.strip_prefix('#') {
                if !self.local_headings.iter().any(|h| h == frag) {
                    return Some(format!("{owner}{target}"));
                }
            }
        }
        if let Some(id) = self.links.get(target) {
            if let Some(u) = self.db.url_for(self.k, id) {
                return Some(u);
            }
        }
        if target.contains("::") {
            let t = target.trim_start_matches("crate::");
            for cand in [t.to_string(), format!("std::{t}"), format!("core::{t}")] {
                if let Some(p) = self.db.by_path.get(&cand) {
                    return Some(self.db.pages[*p].url.clone());
                }
            }
        }
        None
    }
    fn base_dir(&self) -> &str {
        &self.base
    }
    fn local(&self, path: &str) -> bool {
        self.db.url_set.contains(path)
    }
    fn doc_version(&self) -> &str {
        &self.db.doc_version
    }
}

pub fn version_marks(stab: &Stab, explicit: bool, item: Option<&Value>, parent: Option<&Stab>) -> String {
    let mut o = String::new();
    match stab {
        Stab::Stable(v) => {
            let newer = match parent {
                Some(Stab::Stable(pv)) => v.minor_key() > pv.minor_key(),
                _ => true,
            };
            if explicit && newer && *v > crate::dist::Version::new(1, 0, 0) {
                o.push_str(&mark(&format!("since {}", v.short()), ""));
            }
        }
        Stab::Unstable(f) => o.push_str(&mark(&format!("nightly: {f}"), "t-unstable")),
        Stab::Inherit => {}
    }
    if let Some(d) = item.and_then(json::deprecation) {
        let t = match d.since {
            Some(s) if !s.is_empty() && s != "TBD" => format!("deprecated since {s}"),
            Some(_) => "deprecated in a future version".into(),
            None => "deprecated".into(),
        };
        if !o.is_empty() {
            o.push(' ');
        }
        o.push_str(&mark(&t, "t-deprecated"));
    }
    o
}

pub struct Renderer<'a> {
    pub db: &'a Db,
    pub catalog: &'a Catalog,
}

impl<'a> Renderer<'a> {
    fn item(&self, p: &Page) -> &'a Value {
        self.db.item(p.krate, &p.id).unwrap_or(&json::NULL)
    }

    pub fn brief_of(&self, k: CrateIdx, item: &Value, base: &str) -> String {
        let r = DocResolver::for_item(self.db, k, item, base);
        markdown::brief(json::docs(item), &r)
    }

    pub fn page_brief(&self, p: PageIdx) -> String {
        let pg = &self.db.pages[p];
        let item = self.item(pg);
        let b = self.brief_of(pg.krate, item, &pg.dir());
        if b.is_empty() && pg.kind == Kind::Primitive {
            return format!("The <code>{}</code> primitive type", esc(&pg.name));
        }
        b
    }

    fn docs_html(&self, k: CrateIdx, item: &Value, base: &str) -> String {
        let r = DocResolver::for_item(self.db, k, item, base);
        let d = json::docs(item);
        if d.trim().is_empty() {
            return String::new();
        }
        format!("<div class=\"rr-docs\">{}</div>\n", markdown::render(d, &r, 2))
    }

    /// Breadcrumbs: Rust > category > modules... > item
    pub fn navbar(&self, p: PageIdx, extra: Option<&str>) -> Vec<(String, Option<String>)> {
        let mut chain = vec![];
        let mut cur = Some(p);
        while let Some(c) = cur {
            chain.push(c);
            cur = self.db.pages[c].parent;
        }
        chain.reverse();
        let mut nav = vec![("Rust".to_string(), Some("index.html".to_string()))];
        let top = &self.db.pages[*chain.first().unwrap()];
        let module_path = chain
            .iter()
            .rev()
            .map(|c| &self.db.pages[*c])
            .find(|pg| pg.kind == Kind::Module && pg.parent.is_some())
            .map(|pg| pg.path_str());
        // Primitive types are filed with the library area that covers them.
        let prim_module = (self.db.pages[p].kind == Kind::Primitive).then(|| {
            match self.db.pages[p].name.as_str() {
                "str" | "char" => "std::str",
                "slice" | "array" => "std::slice",
                "bool" | "unit" | "tuple" | "never" | "fn" | "reference" | "pointer" => "std::primitive",
                _ => "std::num",
            }
            .to_string()
        });
        let module_path = prim_module.or(module_path);
        if let Some((title, slug)) = module_path.as_deref().and_then(|m| self.catalog.category_of(m)) {
            nav.push((esc(title), Some(format!("library/{slug}.html"))));
        } else {
            nav.push(("Library".into(), Some("library/index.html".into())));
        }
        let _ = top;
        for (i, c) in chain.iter().enumerate() {
            let pg = &self.db.pages[*c];
            let label = if i == 0 { pg.name.clone() } else { pg.path_str() };
            let label = if pg.kind == Kind::Module { label } else { pg.name.clone() };
            let is_last = i + 1 == chain.len() && extra.is_none();
            nav.push((format!("<code>{}</code>", esc(&label)), if is_last { None } else { Some(pg.url.clone()) }));
        }
        if let Some(e) = extra {
            nav.push((format!("<code>{}</code>", esc(e)), None));
        }
        nav
    }

    fn defined_in(&self, p: PageIdx) -> String {
        let pg = &self.db.pages[p];
        let mut o = String::new();
        if let Some(parent) = pg.parent {
            let pp = &self.db.pages[parent];
            o.push_str(&format!(
                "Defined in module <code><a href=\"@/{}\">{}</a></code>",
                pp.url,
                esc(&pp.path_str())
            ));
        }
        let mut aliases: Vec<&String> = pg
            .aliases
            .iter()
            .filter(|a| !a.contains("::prelude::") && !a.contains("::__") && a.as_str() != pg.path_str())
            .collect();
        aliases.sort();
        aliases.dedup();
        if !aliases.is_empty() {
            let list: Vec<String> = aliases.iter().take(6).map(|a| format!("<code>{}</code>", esc(a))).collect();
            o.push_str(&format!(
                "<br><span class=\"rr-aliases\">Also available as {}</span>",
                list.join(", ")
            ));
        }
        o
    }

    fn notices(&self, stab: &Stab, item: &Value) -> String {
        let mut o = String::new();
        if let Some(d) = json::deprecation(item) {
            let since = d.since.map(|s| format!(" since Rust {}", esc(&s))).unwrap_or_default();
            let note = d
                .note
                .map(|n| format!(": {}", markdown::brief(&n, &markdown::NoLinks)))
                .unwrap_or_default();
            o.push_str(&format!("<div class=\"rr-deprecated\"><b>Deprecated</b>{since}{note}</div>\n"));
        }
        if let Stab::Unstable(f) = stab {
            o.push_str(&format!(
                "<div class=\"rr-unstable\">This is a nightly-only experimental API (<code>#![feature({})]</code>).</div>\n",
                esc(f)
            ));
        }
        o
    }

    // ----------------------------------------------------------------------

    pub fn render(&self, p: PageIdx) -> (Frame, Vec<(String, Frame)>) {
        let pg = &self.db.pages[p];
        match pg.kind {
            Kind::Module => (self.module_page(p), vec![]),
            k if k.is_type_like() || k == Kind::Trait => {
                let frame = self.type_page(p);
                let members = pg.members.iter().map(|m| (m.url.clone(), self.member_page(p, m))).collect();
                (frame, members)
            }
            _ => (self.simple_page(p), vec![]),
        }
    }

    fn heading(&self, pg: &Page) -> String {
        if pg.kind == Kind::Primitive {
            return format!("{} <span class=\"rr-ns\">(primitive type)</span>", esc(&pg.name));
        }
        let path = pg.path_str();
        match path.rfind("::") {
            Some(i) => format!("<span class=\"rr-ns\">{}::</span>{}", esc(&path[..i]), esc(&path[i + 2..])),
            None => esc(&path),
        }
    }

    fn module_page(&self, p: PageIdx) -> Frame {
        let pg = &self.db.pages[p];
        let item = self.item(pg);
        let mut body = String::new();
        let mut dcl = DclTable::new(false);
        if pg.parent.is_some() {
            dcl.header(&self.defined_in(p));
        } else {
            dcl.header(&format!("Crate <code>{}</code>", esc(&pg.name)));
        }
        let marks = version_marks(&pg.stab, pg.explicit, Some(item), None);
        if pg.parent.is_some() {
            dcl.decl(&format!("{} {}", crate::types::kw("use"), esc(&pg.path_str())), &marks, None);
        } else {
            dcl.decl(&format!("{} {}", crate::types::kw("extern crate"), esc(&pg.name)), &marks, None);
        }
        body.push_str(&dcl.finish());
        body.push_str(&self.notices(&pg.stab, item));
        let (intro, rest) = markdown::split_intro(json::docs(item));
        let resolver = DocResolver::for_item(self.db, pg.krate, item, &pg.dir());
        if !intro.trim().is_empty() {
            body.push_str(&format!("<div class=\"rr-docs\">{}</div>\n", markdown::render(&intro, &resolver, 2)));
        }
        body.push_str(&self.child_tables(p));
        if !rest.trim().is_empty() {
            let defs = markdown::ref_defs(json::docs(item)).join("\n");
            body.push_str(&format!(
                "<div class=\"rr-docs\">{}</div>\n",
                markdown::render(&format!("{rest}\n\n{defs}"), &resolver, 2)
            ));
        }
        Frame {
            title: pg.path_str(),
            heading: if pg.parent.is_none() {
                format!("Crate {}", esc(&pg.name))
            } else {
                format!("Module {}", self.heading(pg))
            },
            navbar: self.navbar(p, None),
            body,
        }
    }

    /// The listing of a module's items, one table section per kind.
    pub fn child_tables(&self, p: PageIdx) -> String {
        let pg = &self.db.pages[p];
        if pg.children.is_empty() {
            return String::new();
        }
        let mut body = String::new();
        let mut cur_kind: Option<Kind> = None;
        let mut table: Option<DscTable> = None;
        for c in &pg.children {
            let cp = &self.db.pages[c.page];
            if cur_kind != Some(cp.kind) {
                if let Some(t) = table.take() {
                    body.push_str(&t.finish());
                }
                body.push_str(&h3(cp.kind.plural()));
                table = Some(DscTable::new());
                cur_kind = Some(cp.kind);
            }
            let item = self.item(cp);
            let name = match cp.kind {
                Kind::Macro => format!("{}!", c.name),
                Kind::Module => format!("{}", c.name),
                _ => c.name.clone(),
            };
            let marks = version_marks(&cp.stab, cp.explicit, Some(item), Some(&pg.stab));
            let desc = self.page_brief(c.page);
            let elsewhere = cp.parent != Some(p) && cp.kind != Kind::Primitive;
            let label = if elsewhere {
                format!("{}, re-exported from <code>{}</code>", cp.kind.label(), esc(&self.db.pages[cp.parent.unwrap_or(c.page)].path_str()))
            } else {
                cp.kind.label().to_string()
            };
            table.as_mut().unwrap().row(
                None,
                &format!("<a href=\"@/{}\"><code>{}</code></a>", cp.url, esc(&name)),
                &marks,
                &desc,
                &label,
            );
        }
        if let Some(t) = table.take() {
            body.push_str(&t.finish());
        }
        body
    }

    fn type_page(&self, p: PageIdx) -> Frame {
        let pg = &self.db.pages[p];
        let item = self.item(pg);
        let ctx = Ctx::new(self.db, pg.krate);
        let mut body = String::new();
        let mut dcl = DclTable::new(false);
        dcl.header(&self.defined_in(p));
        let decl = ctx.item_decl(item, &pg.name, false);
        dcl.decl(&decl, &version_marks(&pg.stab, pg.explicit, Some(item), None), None);
        body.push_str(&dcl.finish());
        body.push_str(&self.notices(&pg.stab, item));
        // cppreference order: short description, then the member tables, with the
        // longer doc sections (examples, notes, guarantees) at the end of the page.
        let (intro, rest) = markdown::split_intro(json::docs(item));
        let resolver = DocResolver::for_item(self.db, pg.krate, item, &pg.dir());
        if !intro.trim().is_empty() {
            body.push_str(&format!("<div class=\"rr-docs\">{}</div>\n", markdown::render(&intro, &resolver, 2)));
        }

        // Fields and variants
        let (kind, inner) = kind_inner(item);
        if kind == Kind::Enum {
            let mut t = DscTable::new();
            let mut any = false;
            for vid in ids(&inner["variants"]) {
                let Some(v) = self.db.item(pg.krate, &vid) else { continue };
                if json::is_hidden(v) {
                    continue;
                }
                let st = json::stability(v, self.db.json_version);
                if !self.db.allowed(&st) {
                    continue;
                }
                any = true;
                let vname = json::name(v);
                t.row(
                    Some(&format!("variant.{vname}")),
                    &format!("<code>{}</code>", ctx.variant(v)),
                    &version_marks(&st, st != Stab::Inherit, Some(v), Some(&pg.stab)),
                    &self.brief_of(pg.krate, v, &pg.dir()),
                    "",
                );
            }
            if any {
                body.push_str(&h3("Variants"));
                body.push_str(&t.finish());
            }
        }
        if matches!(kind, Kind::Struct | Kind::Union) {
            let mut fields = ids(&inner["fields"]);
            if let Some(kd) = inner.get("kind") {
                fields.extend(ids(&kd["plain"]["fields"]));
                fields.extend(ids(&kd["tuple"]));
            }
            let mut t = DscTable::new();
            let mut any = false;
            for (i, fid) in fields.iter().enumerate() {
                let Some(f) = self.db.item(pg.krate, fid) else { continue };
                if !json::is_public(f) || json::is_hidden(f) {
                    continue;
                }
                let st = json::stability(f, self.db.json_version);
                if !self.db.allowed(&st) {
                    continue;
                }
                any = true;
                let fname = json::name(f);
                let fname = if fname.is_empty() { i.to_string() } else { fname.to_string() };
                t.row(
                    Some(&format!("structfield.{fname}")),
                    &format!("<code>{}: {}</code>", esc(&fname), ctx.ty(kind_inner(f).1)),
                    &version_marks(&st, st != Stab::Inherit, Some(f), Some(&pg.stab)),
                    &self.brief_of(pg.krate, f, &pg.dir()),
                    "",
                );
            }
            if any {
                body.push_str(&h3("Fields"));
                body.push_str(&t.finish());
            }
        }

        // Members (with rustdoc-style anchors for the inherent impl blocks)
        for r in pg.impls.iter().filter(|r| r.trait_page.is_none()) {
            if let Some(imp) = self.db.item(r.krate, &r.id) {
                let rid = rustdoc_impl_id(&Ctx::new(self.db, r.krate), kind_inner(imp).1);
                body.push_str(&format!("<span id=\"{}\"></span>", esc(&rid)));
            }
        }
        body.push_str(&self.member_tables(p));

        // Methods from Deref
        if let Some(dt) = pg.deref_target {
            let tp = &self.db.pages[dt];
            let methods: Vec<&Member> = tp
                .members
                .iter()
                .filter(|m| m.kind == Kind::Function && self.member_has_self(m))
                .filter(|m| !pg.members.iter().any(|own| own.name == m.name))
                .collect();
            if !methods.is_empty() {
                body.push_str(&h3(&format!(
                    "Methods from <code>Deref&lt;Target = <a href=\"@/{}\">{}</a>&gt;</code>",
                    tp.url,
                    esc(&tp.name)
                )));
                // The ids keep rustdoc links such as `Vec#method.sort` working.
                let links: Vec<String> = methods
                    .iter()
                    .map(|m| format!("<a id=\"{}\" href=\"@/{}\"><code>{}</code></a>", m.anchor(), m.url, esc(&m.name)))
                    .collect();
                body.push_str(&format!("<p class=\"rr-deref\">{}</p>\n", links.join(", ")));
            }
        }

        // Trait implementations
        if kind != Kind::Trait {
            body.push_str(&self.impl_tables(p));
        } else {
            body.push_str(&self.implementors(p));
        }

        if !rest.trim().is_empty() {
            let defs = markdown::ref_defs(json::docs(item)).join("\n");
            body.push_str(&format!(
                "<div class=\"rr-docs\">{}</div>\n",
                markdown::render(&format!("{rest}\n\n{defs}"), &resolver, 2)
            ));
        }

        let kind_word = match pg.kind {
            Kind::Trait => "Trait",
            Kind::Struct => "Struct",
            Kind::Enum => "Enum",
            Kind::Union => "Union",
            Kind::ExternType => "Foreign type",
            _ => "",
        };
        Frame {
            title: if pg.kind == Kind::Primitive { format!("{} (primitive)", pg.name) } else { pg.path_str() },
            heading: if kind_word.is_empty() { self.heading(pg) } else { format!("{kind_word} {}", self.heading(pg)) },
            navbar: self.navbar(p, None),
            body,
        }
    }

    fn member_has_self(&self, m: &Member) -> bool {
        m.decls.iter().any(|d| {
            self.db
                .item(d.krate, &d.id)
                .map(|it| {
                    let (_, inner) = kind_inner(it);
                    let sig = get(inner, &["sig", "decl"]);
                    json::arr(&sig["inputs"]).first().map(|p| json::s(&p[0]) == "self").unwrap_or(false)
                })
                .unwrap_or(false)
        })
    }

    fn member_label(&self, pg: &Page, m: &Member) -> &'static str {
        match m.kind {
            Kind::AssocType => "associated type",
            Kind::AssocConst => "associated constant",
            _ if pg.kind == Kind::Trait && m.required => "required method",
            _ if pg.kind == Kind::Trait => "provided method",
            _ if self.member_has_self(m) => "method",
            _ => "associated function",
        }
    }

    fn first_stab(m: &Member) -> (Stab, bool) {
        let mut best: Option<(&Stab, bool)> = None;
        for d in &m.decls {
            match (&d.stab, best) {
                (Stab::Stable(v), Some((Stab::Stable(b), _))) if v < b => best = Some((&d.stab, d.explicit)),
                (Stab::Stable(_), Some((Stab::Unstable(_), _))) => best = Some((&d.stab, d.explicit)),
                (_, None) => best = Some((&d.stab, d.explicit)),
                _ => {}
            }
        }
        best.map(|(s, e)| (s.clone(), e)).unwrap_or((Stab::Inherit, false))
    }

    fn member_tables(&self, p: PageIdx) -> String {
        let pg = &self.db.pages[p];
        if pg.members.is_empty() {
            return String::new();
        }
        let sections: &[(&str, &dyn Fn(&Member) -> bool)] = if pg.kind == Kind::Trait {
            &[
                ("Associated types", &|m: &Member| m.kind == Kind::AssocType),
                ("Associated constants", &|m: &Member| m.kind == Kind::AssocConst),
                ("Required methods", &|m: &Member| m.kind == Kind::Function && m.required),
                ("Provided methods", &|m: &Member| m.kind == Kind::Function && !m.required),
            ]
        } else {
            &[
                ("Associated types", &|m: &Member| m.kind == Kind::AssocType),
                ("Associated constants", &|m: &Member| m.kind == Kind::AssocConst),
                ("Methods", &|m: &Member| m.kind == Kind::Function),
            ]
        };
        let mut body = String::new();
        for (title, pred) in sections {
            let list: Vec<&Member> = pg.members.iter().filter(|m| pred(m)).collect();
            if list.is_empty() {
                continue;
            }
            body.push_str(&h3(title));
            let mut t = DscTable::new();
            for m in list {
                let d0 = &m.decls[0];
                let item = self.db.item(d0.krate, &d0.id).unwrap_or(&json::NULL);
                let (st, explicit) = Self::first_stab(m);
                let marks = version_marks(&st, explicit, Some(item), Some(&pg.stab));
                let desc = self.brief_of(d0.krate, item, &pg.dir());
                let mut label = self.member_label(pg, m).to_string();
                if m.decls.len() > 1 {
                    label.push_str(&format!(", {} overloads", m.decls.len()));
                }
                t.row(
                    Some(&m.anchor()),
                    // rustdoc numbers same-named members of different impls: method.read-1, ...
                    &format!(
                        "{}<a href=\"@/{}\"><code>{}</code></a>",
                        (1..m.decls.len()).map(|i| format!("<span id=\"{}-{i}\"></span>", m.anchor())).collect::<String>(),
                        m.url,
                        esc(&m.name)
                    ),
                    &marks,
                    &desc,
                    &label,
                );
            }
            body.push_str(&t.finish());
        }
        body
    }

    fn impl_tables(&self, p: PageIdx) -> String {
        let pg = &self.db.pages[p];
        let mut body = String::new();
        let mut anchor_ids: std::collections::HashSet<String> = pg.members.iter().map(|m| m.anchor()).collect();
        if let Some(dt) = pg.deref_target {
            anchor_ids.extend(self.db.pages[dt].members.iter().map(|m| m.anchor()));
        }
        let groups: [(&str, Box<dyn Fn(&ImplRef) -> bool>); 3] = [
            ("Trait implementations", Box::new(|r: &ImplRef| r.trait_page.is_some() && !r.synthetic && !r.blanket)),
            ("Auto trait implementations", Box::new(|r: &ImplRef| r.trait_page.is_some() && r.synthetic)),
            ("Blanket implementations", Box::new(|r: &ImplRef| r.trait_page.is_some() && r.blanket && !r.synthetic)),
        ];
        for (title, pred) in groups.iter() {
            let mut list: Vec<&ImplRef> = pg.impls.iter().filter(|r| pred(r)).collect();
            if list.is_empty() {
                continue;
            }
            list.sort_by_key(|r| {
                let tp = &self.db.pages[r.trait_page.unwrap()];
                (tp.name.to_lowercase(), r.krate, r.id.clone())
            });
            body.push_str(&h3(title));
            let mut t = DscTable::new();
            for r in list {
                let tp = &self.db.pages[r.trait_page.unwrap()];
                let item = self.db.item(r.krate, &r.id).unwrap_or(&json::NULL);
                let (_, inner) = kind_inner(item);
                let ctx = Ctx::new(self.db, r.krate);
                let header = ctx.impl_header(inner);
                let marks = version_marks(&r.stab, r.explicit, Some(item), Some(&pg.stab));
                let neg = if r.negative { "!" } else { "" };
                let brief = self.brief_of(r.krate, item, &pg.dir());
                let desc = if brief.is_empty() {
                    format!("<code>{header}</code>")
                } else {
                    format!("<code>{header}</code><br>{brief}")
                };
                // rustdoc-compatible anchors: `#impl-Trait-for-Type` and the methods
                // of the impl (`#method.from_str`), unless an inherent member has them.
                let mut anchors = String::new();
                let rid = rustdoc_impl_id(&ctx, inner);
                if anchor_ids.insert(rid.clone()) {
                    anchors.push_str(&format!("<span id=\"{}\"></span>", esc(&rid)));
                }
                for mid in ids(&inner["items"]) {
                    if let Some(mi) = self.db.item(r.krate, &mid) {
                        let prefix = match json::kind(mi) {
                            Kind::Function => "method",
                            Kind::AssocConst => "associatedconstant",
                            Kind::AssocType => "associatedtype",
                            _ => continue,
                        };
                        let a = format!("{prefix}.{}", json::name(mi));
                        if anchor_ids.insert(a.clone()) {
                            anchors.push_str(&format!("<span id=\"{}\"></span>", esc(&a)));
                        }
                    }
                }
                t.row(
                    Some(&format!("impl-{}", r.id)),
                    &format!("{anchors}{neg}<a href=\"@/{}\"><code>{}</code></a>", tp.url, esc(&tp.name)),
                    &marks,
                    &desc,
                    "",
                );
            }
            body.push_str(&t.finish());
        }
        body
    }

    fn implementors(&self, p: PageIdx) -> String {
        let pg = &self.db.pages[p];
        if pg.implementors.is_empty() {
            return String::new();
        }
        let mut rows: Vec<(String, String, String)> = pg
            .implementors
            .iter()
            .map(|r| {
                let item = self.db.item(r.krate, &r.id).unwrap_or(&json::NULL);
                let (_, inner) = kind_inner(item);
                let ctx = Ctx::new(self.db, r.krate);
                let header = ctx.impl_header(inner);
                let marks = version_marks(&r.stab, r.explicit, Some(item), Some(&pg.stab));
                (crate::types::strip_tags(&ctx.ty(&inner["for"])), header, marks)
            })
            .collect();
        rows.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        rows.dedup_by(|a, b| a.1 == b.1);
        let mut o = h3("Implementors");
        o.push_str("<table class=\"t-dcl-begin\"><tbody>\n");
        for (_, header, marks) in rows {
            o.push_str(&format!(
                "<tr class=\"t-dcl\"><td class=\"t-dcl-code\"><pre class=\"decl\"><code>{header}</code></pre></td><td class=\"t-dcl-rev\">{marks}</td></tr>\n"
            ));
        }
        o.push_str("</tbody></table>\n");
        o
    }

    fn member_page(&self, p: PageIdx, m: &Member) -> Frame {
        let pg = &self.db.pages[p];
        let base = pg.dir();
        let numbered = m.decls.len() > 1;
        let mut dcl = DclTable::new(numbered);
        dcl.header(&format!(
            "Member of {} <code><a href=\"@/{}\">{}</a></code>",
            pg.kind.label(),
            pg.url,
            esc(&if pg.kind == Kind::Primitive { pg.name.clone() } else { pg.path_str() })
        ));
        let mut last_impl_header = String::new();
        let decl_items: Vec<(&Decl, &Value)> = m
            .decls
            .iter()
            .map(|d| (d, self.db.item(d.krate, &d.id).unwrap_or(&json::NULL)))
            .collect();
        for (d, item) in &decl_items {
            let ctx = Ctx::new(self.db, d.krate);
            if let Some(iid) = &d.impl_id {
                if let Some(imp) = self.db.item(d.krate, iid) {
                    let h = ctx.impl_header(kind_inner(imp).1);
                    if h != last_impl_header && (numbered || crate::types::strip_tags(&h).contains('<') || crate::types::strip_tags(&h).contains("where")) {
                        dcl.header(&format!("<code>{h}</code>"));
                    }
                    last_impl_header = h;
                }
            }
            let decl = ctx.item_decl(item, &m.name, pg.kind == Kind::Trait);
            dcl.decl(&decl, &version_marks(&d.stab, d.explicit, Some(item), Some(&pg.stab)), None);
        }
        let mut body = dcl.finish();
        let (st0, _) = Self::first_stab(m);
        body.push_str(&self.notices(&st0, decl_items[0].1));
        // Overloads: one description per distinct doc text, numbered like cppreference.
        let mut seen_docs: Vec<String> = vec![];
        for (i, (d, item)) in decl_items.iter().enumerate() {
            let docs = json::docs(item).to_string();
            if seen_docs.contains(&docs) {
                continue;
            }
            seen_docs.push(docs);
            if numbered {
                let same: Vec<String> = decl_items
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, it))| json::docs(it) == json::docs(item))
                    .map(|(j, _)| format!("{}", j + 1))
                    .collect();
                body.push_str(&format!("<p class=\"t-li1\"><b>{})</b></p>\n", same.join(",")));
            }
            let _ = i;
            let mut r = DocResolver::for_item(self.db, d.krate, item, &base);
            r.owner = Some(pg.url.clone());
            r.local_headings = markdown::heading_slugs(json::docs(item));
            let text = json::docs(item);
            if !text.trim().is_empty() {
                body.push_str(&format!("<div class=\"rr-docs\">{}</div>\n", markdown::render(text, &r, 2)));
            }
        }
        // Where a trait method is implemented explicitly.
        let owner = if pg.kind == Kind::Primitive { pg.name.clone() } else { pg.path_str() };
        Frame {
            title: format!("{owner}::{}", m.name),
            heading: format!("<span class=\"rr-ns\">{}::</span>{}", esc(&owner), esc(&m.name)),
            navbar: self.navbar(p, Some(&m.name)),
            body,
        }
    }

    fn simple_page(&self, p: PageIdx) -> Frame {
        let pg = &self.db.pages[p];
        let item = self.item(pg);
        let ctx = Ctx::new(self.db, pg.krate);
        let mut dcl = DclTable::new(false);
        dcl.header(&self.defined_in(p));
        dcl.decl(&ctx.item_decl(item, &pg.name, false), &version_marks(&pg.stab, pg.explicit, Some(item), None), None);
        let mut body = dcl.finish();
        body.push_str(&self.notices(&pg.stab, item));
        body.push_str(&self.docs_html(pg.krate, item, &pg.dir()));
        let name = if pg.kind == Kind::Macro { format!("{}!", pg.name) } else { pg.name.clone() };
        let path = pg.path_str();
        let ns = path.rfind("::").map(|i| &path[..i + 2]).unwrap_or("");
        Frame {
            title: format!("{ns}{name}"),
            heading: format!("<span class=\"rr-ns\">{}</span>{}", esc(ns), esc(&name)),
            navbar: self.navbar(p, None),
            body,
        }
    }
}

/// rustdoc's anchor for an impl block: `impl-Trait-for-Type` / `impl-Type`, with
/// generic arguments kept and spaces as `+` (e.g. `impl-From%3C%26str%3E-for-String`
/// once percent-encoded).
fn rustdoc_impl_id(ctx: &Ctx, inner: &Value) -> String {
    let ty = crate::types::strip_tags(&ctx.ty(&inner["for"]));
    let tr = &inner["trait"];
    let id = if tr.is_null() {
        format!("impl-{ty}")
    } else {
        let neg = if json::flag(inner, &["is_negative", "negative"]) { "!" } else { "" };
        format!("impl-{neg}{}-for-{ty}", crate::types::strip_tags(&ctx.path(tr)))
    };
    id.replace(' ', "+")
}
