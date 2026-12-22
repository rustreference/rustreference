//! Renders rustdoc JSON types, generics and item headers as HTML declarations.
//! Links are emitted as `@/path` hrefs and made relative when a page is written.

use crate::json::{self, arr, flag, get, id_str, ids, kind_inner, s, Kind};
use crate::model::{CrateIdx, Db};
use serde_json::Value;

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '&' => o.push_str("&amp;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

pub fn kw(s: &str) -> String {
    format!("<span class=\"kw\">{s}</span>")
}

pub struct Ctx<'a> {
    pub db: &'a Db,
    pub k: CrateIdx,
}

impl<'a> Ctx<'a> {
    pub fn new(db: &'a Db, k: CrateIdx) -> Self {
        Ctx { db, k }
    }

    fn link(&self, id: Option<String>, text: &str, class: &str) -> String {
        let t = esc(text);
        match id.and_then(|i| self.db.url_for(self.k, &i)) {
            Some(u) => format!("<a href=\"@/{u}\" class=\"{class}\">{t}</a>"),
            None => format!("<span class=\"{class}\">{t}</span>"),
        }
    }

    fn prim(&self, name: &str) -> String {
        match self.db.primitives.get(name) {
            Some(p) => format!("<a href=\"@/{}\" class=\"prim\">{}</a>", self.db.pages[*p].url, esc(name)),
            None => format!("<span class=\"prim\">{}</span>", esc(name)),
        }
    }

    // ----- paths and generic args -------------------------------------------

    /// A resolved path such as `Vec<T, A>`. Shows the last segment, linked.
    pub fn path(&self, p: &Value) -> String {
        let full = s(get(p, &["path", "name"]));
        let last = full.rsplit("::").next().unwrap_or(full);
        let mut o = self.link(id_str(&p["id"]), last, "ty");
        o.push_str(&self.generic_args(&p["args"]));
        o
    }

    pub fn generic_args(&self, a: &Value) -> String {
        if a.is_null() {
            return String::new();
        }
        if let Some(ab) = a.get("angle_bracketed") {
            let mut parts: Vec<String> = arr(&ab["args"])
                .iter()
                .map(|g| {
                    if let Some(l) = g.get("lifetime") {
                        esc(s(l))
                    } else if let Some(t) = g.get("type") {
                        self.ty(t)
                    } else if let Some(c) = g.get("const") {
                        esc(s(get(c, &["expr", "value"])))
                    } else {
                        "_".into()
                    }
                })
                .collect();
            for c in arr(get(ab, &["constraints", "bindings"])) {
                let mut x = esc(s(&c["name"]));
                x.push_str(&self.generic_args(&c["args"]));
                let b = &c["binding"];
                if let Some(eq) = b.get("equality") {
                    x.push_str(" = ");
                    x.push_str(&self.term(eq));
                } else if let Some(cs) = b.get("constraint") {
                    x.push_str(": ");
                    x.push_str(&self.bounds(cs));
                }
                parts.push(x);
            }
            if parts.is_empty() {
                return String::new();
            }
            return format!("&lt;{}&gt;", parts.join(", "));
        }
        if let Some(pz) = a.get("parenthesized") {
            let ins: Vec<String> = arr(&pz["inputs"]).iter().map(|t| self.ty(t)).collect();
            let mut o = format!("({})", ins.join(", "));
            if !pz["output"].is_null() {
                o.push_str(" -&gt; ");
                o.push_str(&self.ty(&pz["output"]));
            }
            return o;
        }
        if a.get("return_type_notation").is_some() {
            return "(..)".into();
        }
        String::new()
    }

    fn term(&self, t: &Value) -> String {
        if let Some(ty) = t.get("type") {
            self.ty(ty)
        } else if let Some(c) = t.get("constant") {
            esc(s(get(c, &["expr", "value"])))
        } else {
            self.ty(t)
        }
    }

    // ----- types -------------------------------------------------------------

    pub fn ty(&self, t: &Value) -> String {
        let Some(obj) = t.as_object() else {
            return match t {
                Value::String(x) if x == "infer" => "_".into(),
                _ => "_".into(),
            };
        };
        let Some((k, v)) = obj.iter().next() else { return "_".into() };
        match k.as_str() {
            "resolved_path" => self.path(v),
            "generic" => format!("<span class=\"gen\">{}</span>", esc(s(v))),
            "primitive" => self.prim(s(v)),
            "tuple" => {
                let items: Vec<String> = arr(v).iter().map(|x| self.ty(x)).collect();
                if items.len() == 1 {
                    format!("({},)", items[0])
                } else {
                    format!("({})", items.join(", "))
                }
            }
            "slice" => format!("[{}]", self.ty(v)),
            "array" => format!("[{}; {}]", self.ty(&v["type"]), esc(s(&v["len"]))),
            "pat" => self.ty(&v["type"]),
            "infer" => "_".into(),
            "never" => "!".into(),
            "raw_pointer" => {
                let m = if flag(v, &["is_mutable", "mutable"]) { "mut" } else { "const" };
                format!("*{} {}", kw(m), self.ty(&v["type"]))
            }
            "borrowed_ref" => {
                let mut o = String::from("&amp;");
                if let Some(l) = v["lifetime"].as_str() {
                    o.push_str(&esc(l));
                    o.push(' ');
                }
                if flag(v, &["is_mutable", "mutable"]) {
                    o.push_str(&kw("mut"));
                    o.push(' ');
                }
                o.push_str(&self.ty(&v["type"]));
                o
            }
            "impl_trait" => format!("{} {}", kw("impl"), self.bounds(v)),
            "dyn_trait" => {
                let mut parts: Vec<String> = arr(&v["traits"])
                    .iter()
                    .map(|pt| {
                        let hrtb = self.hrtb(&pt["generic_params"]);
                        format!("{hrtb}{}", self.path(&pt["trait"]))
                    })
                    .collect();
                if let Some(l) = v["lifetime"].as_str() {
                    parts.push(esc(l));
                }
                format!("{} {}", kw("dyn"), parts.join(" + "))
            }
            "function_pointer" => {
                let hrtb = self.hrtb(&v["generic_params"]);
                let header = self.fn_header(&v["header"], true);
                let sig = get(v, &["sig", "decl"]);
                format!("{hrtb}{header}{}{}", kw("fn"), self.fn_params(sig, false))
            }
            "qualified_path" => {
                let name = esc(s(&v["name"]));
                let self_ty = self.ty(&v["self_type"]);
                let args = self.generic_args(&v["args"]);
                let tr = &v["trait"];
                if tr.is_null() || s(get(tr, &["path", "name"])).is_empty() {
                    format!("{self_ty}::{name}{args}")
                } else {
                    format!("&lt;{self_ty} {} {}&gt;::{name}{args}", kw("as"), self.path(tr))
                }
            }
            _ => esc(k),
        }
    }

    fn hrtb(&self, params: &Value) -> String {
        let ps = arr(params);
        if ps.is_empty() {
            return String::new();
        }
        let names: Vec<String> = ps.iter().map(|p| esc(s(&p["name"]))).collect();
        format!("{}&lt;{}&gt; ", kw("for"), names.join(", "))
    }

    pub fn bounds(&self, b: &Value) -> String {
        let parts: Vec<String> = arr(b)
            .iter()
            .map(|x| {
                if let Some(tb) = x.get("trait_bound") {
                    let m = match s(&tb["modifier"]) {
                        "maybe" => "?",
                        "maybe_const" | "const" => "",
                        _ => "",
                    };
                    format!("{}{m}{}", self.hrtb(&tb["generic_params"]), self.path(&tb["trait"]))
                } else if let Some(o) = x.get("outlives") {
                    esc(s(o))
                } else if let Some(u) = x.get("use") {
                    let args: Vec<String> = arr(u)
                        .iter()
                        .map(|a| match a {
                            Value::String(x) => esc(x),
                            o => esc(s(get(o, &["lifetime", "param"]))),
                        })
                        .collect();
                    format!("{}&lt;{}&gt;", kw("use"), args.join(", "))
                } else {
                    String::new()
                }
            })
            .filter(|x| !x.is_empty())
            .collect();
        parts.join(" + ")
    }

    // ----- generics ----------------------------------------------------------

    /// `<T: Clone, const N: usize>`; synthetic `impl Trait` params are hidden.
    pub fn generics(&self, g: &Value) -> String {
        let ps: Vec<String> = arr(&g["params"])
            .iter()
            .filter_map(|p| {
                let name = esc(s(&p["name"]));
                let kd = &p["kind"];
                if let Some(l) = kd.get("lifetime") {
                    let outl: Vec<String> = arr(&l["outlives"]).iter().map(|x| esc(s(x))).collect();
                    return Some(if outl.is_empty() { name } else { format!("{name}: {}", outl.join(" + ")) });
                }
                if let Some(t) = kd.get("type") {
                    if flag(t, &["is_synthetic", "synthetic"]) {
                        return None;
                    }
                    let mut o = format!("<span class=\"gen\">{name}</span>");
                    let b = self.bounds(&t["bounds"]);
                    if !b.is_empty() {
                        o.push_str(": ");
                        o.push_str(&b);
                    }
                    if !t["default"].is_null() {
                        o.push_str(" = ");
                        o.push_str(&self.ty(&t["default"]));
                    }
                    return Some(o);
                }
                if let Some(c) = kd.get("const") {
                    let mut o = format!("{} {name}: {}", kw("const"), self.ty(&c["type"]));
                    if let Some(d) = c["default"].as_str() {
                        o.push_str(" = ");
                        o.push_str(&esc(d));
                    }
                    return Some(o);
                }
                None
            })
            .collect();
        if ps.is_empty() {
            String::new()
        } else {
            format!("&lt;{}&gt;", ps.join(", "))
        }
    }

    pub fn where_clause(&self, g: &Value) -> String {
        let preds: Vec<String> = arr(&g["where_predicates"])
            .iter()
            .filter_map(|w| {
                if let Some(bp) = w.get("bound_predicate") {
                    let b = self.bounds(&bp["bounds"]);
                    if b.is_empty() {
                        return None;
                    }
                    let hr = self.hrtb(&bp["generic_params"]);
                    return Some(format!("{hr}{}: {b}", self.ty(&bp["type"])));
                }
                if let Some(lp) = w.get("lifetime_predicate") {
                    let o: Vec<String> = arr(&lp["outlives"]).iter().map(|x| esc(s(x))).collect();
                    return Some(format!("{}: {}", esc(s(&lp["lifetime"])), o.join(" + ")));
                }
                if let Some(ep) = w.get("eq_predicate") {
                    return Some(format!("{} = {}", self.ty(&ep["lhs"]), self.term(&ep["rhs"])));
                }
                None
            })
            .collect();
        if preds.is_empty() {
            String::new()
        } else {
            format!("\n{}\n    {}", kw("where"), preds.join(",\n    "))
        }
    }

    // ----- functions ---------------------------------------------------------

    fn fn_header(&self, h: &Value, show_const: bool) -> String {
        let mut o = String::new();
        // Very old formats encode the header as a list of strings.
        let has = |k: &str, alts: &[&str]| -> bool {
            if let Some(list) = h.as_array() {
                return list.iter().any(|x| x.as_str() == Some(k));
            }
            flag(h, alts)
        };
        if show_const && has("const", &["is_const", "const"]) {
            o.push_str(&kw("const"));
            o.push(' ');
        }
        if has("async", &["is_async", "async"]) {
            o.push_str(&kw("async"));
            o.push(' ');
        }
        if has("unsafe", &["is_unsafe", "unsafe"]) {
            o.push_str(&kw("unsafe"));
            o.push(' ');
        }
        let abi = &h["abi"];
        let abi_name = match abi {
            Value::String(a) => a.clone(),
            Value::Object(m) => m.keys().next().cloned().unwrap_or_default(),
            _ => String::new(),
        };
        if !abi_name.is_empty() && abi_name != "Rust" {
            let name = match abi_name.as_str() {
                "C" | "c" => "C".to_string(),
                "System" | "system" => "system".to_string(),
                other => other.to_string(),
            };
            o.push_str(&format!("{} <span class=\"str\">\"{}\"</span> ", kw("extern"), esc(&name)));
        }
        o
    }

    fn fn_params(&self, sig: &Value, multiline: bool) -> String {
        let ins: Vec<String> = arr(&sig["inputs"])
            .iter()
            .map(|p| {
                let n = s(&p[0]);
                let t = &p[1];
                if n == "self" {
                    if t.get("generic").and_then(|g| g.as_str()) == Some("Self") {
                        return kw("self");
                    }
                    if let Some(r) = t.get("borrowed_ref") {
                        if r["type"].get("generic").and_then(|g| g.as_str()) == Some("Self") {
                            let mut o = String::from("&amp;");
                            if let Some(l) = r["lifetime"].as_str() {
                                o.push_str(&esc(l));
                                o.push(' ');
                            }
                            if flag(r, &["is_mutable", "mutable"]) {
                                o.push_str(&kw("mut"));
                                o.push(' ');
                            }
                            o.push_str(&kw("self"));
                            return o;
                        }
                    }
                    return format!("{}: {}", kw("self"), self.ty(t));
                }
                if n.is_empty() || n == "_" && t.is_null() {
                    self.ty(t)
                } else {
                    format!("{}: {}", esc(n), self.ty(t))
                }
            })
            .collect();
        let mut ins = ins;
        if flag(sig, &["is_c_variadic", "c_variadic"]) {
            ins.push("...".into());
        }
        let total: usize = ins.iter().map(|x| strip_tags(x).len() + 2).sum();
        let mut o = if multiline && total > 70 && ins.len() > 1 {
            format!("(\n    {},\n)", ins.join(",\n    "))
        } else {
            format!("({})", ins.join(", "))
        };
        let out = get(sig, &["output"]);
        if !out.is_null() && !(out.get("tuple").map(|t| arr(t).is_empty()).unwrap_or(false)) {
            o.push_str(" -&gt; ");
            o.push_str(&self.ty(out));
        }
        o
    }

    pub fn function(&self, vis: &str, name: &str, inner: &Value, show_const: bool) -> String {
        let header = self.fn_header(&inner["header"], show_const);
        let g = &inner["generics"];
        let sig = get(inner, &["sig", "decl"]);
        format!(
            "{vis}{header}{} <span class=\"fnname\">{}</span>{}{}{}",
            kw("fn"),
            esc(name),
            self.generics(g),
            self.fn_params(sig, true),
            self.where_clause(g)
        )
    }

    // ----- items -------------------------------------------------------------

    /// The declaration of an item, as shown in its declaration box.
    pub fn item_decl(&self, item: &Value, display_name: &str, in_trait: bool) -> String {
        let (kind, inner) = kind_inner(item);
        let vis = if in_trait || !matches!(item["visibility"].as_str(), Some("public")) {
            String::new()
        } else {
            format!("{} ", kw("pub"))
        };
        let name = esc(display_name);
        match kind {
            Kind::Function => self.function(&vis, display_name, inner, self.const_visible(item)),
            Kind::Struct => {
                let g = &inner["generics"];
                let mut o = format!("{vis}{} <span class=\"ty\">{name}</span>{}", kw("struct"), self.generics(g));
                let sk = &inner["kind"];
                let wc = self.where_clause(g);
                if sk.as_str() == Some("unit") || (sk.is_null() && s(&inner["struct_type"]) == "unit") {
                    o.push_str(&wc);
                    o.push(';');
                } else if let Some(t) = sk.get("tuple") {
                    let fs: Vec<String> = arr(t)
                        .iter()
                        .map(|f| match id_str(f).and_then(|id| self.db.item(self.k, &id)) {
                            Some(fi) if json::is_public(fi) => {
                                format!("{} {}", kw("pub"), self.ty(&kind_inner(fi).1))
                            }
                            _ => "<span class=\"com\">/* private */</span>".into(),
                        })
                        .collect();
                    o.push_str(&format!("({}){wc};", fs.join(", ")));
                } else {
                    let (fields, stripped) = match sk.get("plain") {
                        Some(p) => (ids(&p["fields"]), flag(p, &["has_stripped_fields", "fields_stripped"])),
                        None => (ids(&inner["fields"]), flag(inner, &["fields_stripped"])),
                    };
                    o.push_str(&wc);
                    o.push_str(&self.field_block(&fields, stripped));
                }
                o
            }
            Kind::Union => {
                let g = &inner["generics"];
                let fields = ids(&inner["fields"]);
                let stripped = flag(inner, &["has_stripped_fields", "fields_stripped"]);
                format!(
                    "{vis}{} <span class=\"ty\">{name}</span>{}{}{}",
                    kw("union"),
                    self.generics(g),
                    self.where_clause(g),
                    self.field_block(&fields, stripped)
                )
            }
            Kind::Enum => {
                let g = &inner["generics"];
                let mut o = format!("{vis}{} <span class=\"ty\">{name}</span>{}{} {{\n", kw("enum"), self.generics(g), self.where_clause(g));
                for vid in ids(&inner["variants"]) {
                    if let Some(v) = self.db.item(self.k, &vid) {
                        if json::is_hidden(v) {
                            continue;
                        }
                        o.push_str("    ");
                        o.push_str(&self.variant(v));
                        o.push_str(",\n");
                    }
                }
                if flag(inner, &["has_stripped_variants", "variants_stripped"]) {
                    o.push_str("    <span class=\"com\">// some variants omitted</span>\n");
                }
                o.push('}');
                o
            }
            Kind::Trait => {
                let g = &inner["generics"];
                let mut o = vis.clone();
                if flag(inner, &["is_unsafe"]) {
                    o.push_str(&kw("unsafe"));
                    o.push(' ');
                }
                if flag(inner, &["is_auto"]) {
                    o.push_str(&kw("auto"));
                    o.push(' ');
                }
                o.push_str(&format!("{} <span class=\"ty\">{name}</span>{}", kw("trait"), self.generics(g)));
                let b = self.bounds(&inner["bounds"]);
                if !b.is_empty() {
                    o.push_str(": ");
                    o.push_str(&b);
                }
                o.push_str(&self.where_clause(g));
                o.push_str(" { <span class=\"com\">/* … */</span> }");
                o
            }
            Kind::TraitAlias => format!(
                "{vis}{} <span class=\"ty\">{name}</span>{} = {};",
                kw("trait"),
                self.generics(&inner["generics"]),
                self.bounds(&inner["params"])
            ),
            Kind::TypeAlias => {
                let g = &inner["generics"];
                format!(
                    "{vis}{} <span class=\"ty\">{name}</span>{}{} = {};",
                    kw("type"),
                    self.generics(g),
                    self.where_clause(g),
                    self.ty(&inner["type"])
                )
            }
            Kind::Constant => {
                let ty = get(inner, &["type"]);
                let val = s(get(&inner["const"], &["expr", "value"]));
                let val = if val.is_empty() { s(get(inner, &["expr", "value"])) } else { val };
                let mut o = format!("{vis}{} {name}: {}", kw("const"), self.ty(ty));
                if !val.is_empty() && val != "_" && val.len() < 80 {
                    o.push_str(&format!(" = {}", esc(val)));
                }
                o.push(';');
                o
            }
            Kind::Static => {
                let m = if flag(inner, &["is_mutable", "mutable"]) { format!("{} ", kw("mut")) } else { String::new() };
                format!("{vis}{} {m}{name}: {};", kw("static"), self.ty(&inner["type"]))
            }
            Kind::Macro => {
                let src = inner.as_str().unwrap_or("");
                if src.is_empty() {
                    format!("{}! {name} {{ … }}", kw("macro_rules"))
                } else {
                    crate::highlight::highlight(src)
                }
            }
            Kind::ProcMacro => match s(&inner["kind"]) {
                "derive" => format!("#[derive({name})]"),
                "attr" => format!("#[{name}]"),
                _ => format!("{name}!(…)"),
            },
            Kind::AssocConst => {
                let ty = get(inner, &["type"]);
                let mut o = format!("{vis}{} {name}: {}", kw("const"), self.ty(ty));
                let val = s(get(inner, &["value", "default"]));
                if !val.is_empty() && val.len() < 80 && val != "_" {
                    o.push_str(&format!(" = {}", esc(val)));
                }
                o.push(';');
                o
            }
            Kind::AssocType => {
                let mut o = format!("{} <span class=\"ty\">{name}</span>{}", kw("type"), self.generics(&inner["generics"]));
                let b = self.bounds(&inner["bounds"]);
                if !b.is_empty() {
                    o.push_str(": ");
                    o.push_str(&b);
                }
                let t = get(inner, &["type", "default"]);
                if !t.is_null() {
                    o.push_str(" = ");
                    o.push_str(&self.ty(t));
                }
                o.push(';');
                o
            }
            Kind::Primitive => format!("<span class=\"prim\">{name}</span>"),
            Kind::ExternType => format!("{} {{ {vis}{} {name}; }}", kw("extern"), kw("type")),
            Kind::Module => format!("{vis}{} {name}", kw("mod")),
            _ => name,
        }
    }

    fn field_block(&self, fields: &[String], stripped: bool) -> String {
        let mut o = String::from(" {\n");
        let mut any = false;
        let mut skipped = false;
        for fid in fields {
            if let Some(f) = self.db.item(self.k, fid) {
                if !json::is_public(f) || json::is_hidden(f) || !self.db.allowed(&json::stability(f, self.db.json_version)) {
                    skipped = true;
                    continue;
                }
                any = true;
                o.push_str(&format!("    {} {}: {},\n", kw("pub"), esc(json::name(f)), self.ty(kind_inner(f).1)));
            }
        }
        if stripped || skipped || !any && fields.is_empty() {
            o.push_str("    <span class=\"com\">/* private fields */</span>\n");
        }
        o.push('}');
        o
    }

    pub fn variant(&self, v: &Value) -> String {
        let (_, inner) = kind_inner(v);
        let name = format!("<span class=\"var\">{}</span>", esc(json::name(v)));
        let vk = get(inner, &["kind"]);
        let disc = match get(inner, &["discriminant"]) {
            Value::Null => String::new(),
            d => format!(" = {}", esc(s(get(d, &["expr", "value"])))),
        };
        if let Some(t) = vk.get("tuple") {
            let fs: Vec<String> = arr(t)
                .iter()
                .map(|f| match id_str(f).and_then(|id| self.db.item(self.k, &id)) {
                    Some(fi) => self.ty(kind_inner(fi).1),
                    None => "_".into(),
                })
                .collect();
            return format!("{name}({}){disc}", fs.join(", "));
        }
        if let Some(st) = vk.get("struct") {
            let fs: Vec<String> = ids(&st["fields"])
                .iter()
                .filter_map(|f| self.db.item(self.k, f))
                .map(|fi| format!("{}: {}", esc(json::name(fi)), self.ty(kind_inner(fi).1)))
                .collect();
            return format!("{name} {{ {} }}{disc}", fs.join(", "));
        }
        // Old formats: {"variant_kind": "tuple", "variant_inner": [...]}
        if let Some(vi) = inner.get("variant_inner") {
            if let Some(list) = vi.as_array() {
                let fs: Vec<String> = list
                    .iter()
                    .map(|f| match id_str(f).and_then(|id| self.db.item(self.k, &id)) {
                        Some(fi) => self.ty(kind_inner(fi).1),
                        None => self.ty(f),
                    })
                    .collect();
                return format!("{name}({})", fs.join(", "));
            }
        }
        format!("{name}{disc}")
    }

    /// `impl<T> Trait for Type where ...`
    pub fn impl_header(&self, inner: &Value) -> String {
        let g = &inner["generics"];
        let mut o = String::new();
        if flag(inner, &["is_unsafe"]) {
            o.push_str(&kw("unsafe"));
            o.push(' ');
        }
        o.push_str(&kw("impl"));
        o.push_str(&self.generics(g));
        o.push(' ');
        let tr = &inner["trait"];
        if !tr.is_null() {
            if flag(inner, &["is_negative", "negative"]) {
                o.push('!');
            }
            o.push_str(&self.path(tr));
            o.push(' ');
            o.push_str(&kw("for"));
            o.push(' ');
        }
        o.push_str(&self.ty(&inner["for"]));
        o.push_str(&self.where_clause(g));
        o
    }
}

pub fn strip_tags(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => o.push(c),
            _ => {}
        }
    }
    o.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&").replace("&quot;", "\"")
}

impl Ctx<'_> {
    /// Whether to show `const` on a function: only if it is const-stable in the
    /// documented release (many std functions are const only on nightly).
    pub fn const_visible(&self, item: &Value) -> bool {
        if let Some(cs) = item.get("const_stability") {
            if cs.is_null() {
                // Not a staged-const API: trust the header (e.g. non-std crates).
                return !item.get("stability").map(|s| !s.is_null()).unwrap_or(false) || self.db.include_unstable;
            }
            if let Some(st) = cs["level"].get("stable") {
                let since = s(&st["since"]);
                if since.contains("CURRENT_RUSTC_VERSION") {
                    return true;
                }
                return crate::dist::Version::parse(since)
                    .map(|v| v.minor_key() <= self.db.version.minor_key())
                    .unwrap_or(true);
            }
            return self.db.include_unstable;
        }
        for a in json::attrs(item) {
            if a.contains("rustc_const_unstable") {
                return self.db.include_unstable;
            }
            if a.contains("rustc_const_stable") {
                if let Some(v) = a.find("since").and_then(|i| a[i..].split('"').nth(1)).and_then(crate::dist::Version::parse) {
                    return v.minor_key() <= self.db.version.minor_key();
                }
            }
        }
        true
    }
}
