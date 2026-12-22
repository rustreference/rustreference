//! Version-tolerant access to rustdoc JSON.
//!
//! The format changes often (v26 in 2023, v61 at the end of 2026: string ids became
//! integers, `decl` became `sig`, `mutable` became `is_mutable`, `#[stable]` attribute
//! strings became a `stability` field, ...). Instead of binding to one version of the
//! `rustdoc-types` crate, everything is read through small accessors that accept every
//! known spelling, so new nightlies and old ones keep working.
//!
//! The index is kept as raw JSON and parsed per item on first use: core.json alone is
//! ~100 MB, most of it `core::arch` intrinsics that are never looked at.

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

pub type Id = String;

pub static NULL: Value = Value::Null;

#[derive(Deserialize)]
struct RawCrate {
    root: Value,
    #[serde(default)]
    crate_version: Option<String>,
    index: HashMap<String, Box<RawValue>>,
    #[serde(default)]
    paths: HashMap<String, RawPath>,
    #[serde(default)]
    external_crates: HashMap<String, RawExternal>,
    #[serde(default)]
    format_version: u64,
}

#[derive(Deserialize)]
struct RawPath {
    crate_id: Value,
    path: Vec<String>,
    #[serde(default)]
    kind: Value,
}

#[derive(Deserialize)]
struct RawExternal {
    name: String,
}

pub struct PathInfo {
    pub crate_id: String,
    pub path: Vec<String>,
    pub kind: String,
}

struct Entry {
    raw: Box<RawValue>,
    parsed: OnceLock<Value>,
}

pub struct Crate {
    pub name: String,
    pub root: Id,
    pub format_version: u64,
    pub crate_version: String,
    index: HashMap<Id, Entry>,
    pub paths: HashMap<Id, PathInfo>,
    /// "core::option::Option" -> local ids (with kinds), for items of this crate.
    pub local_paths: HashMap<String, Vec<(Id, String)>>,
    /// crate id -> crate name
    pub external: HashMap<String, String>,
}

pub fn id_str(v: &Value) -> Option<Id> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

impl Crate {
    pub fn load(path: &Path) -> Result<Crate> {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let raw: RawCrate =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let index: HashMap<Id, Entry> = raw
            .index
            .into_iter()
            .map(|(k, v)| (k, Entry { raw: v, parsed: OnceLock::new() }))
            .collect();
        let mut paths = HashMap::new();
        let mut local_paths = HashMap::new();
        for (id, p) in raw.paths {
            let crate_id = id_str(&p.crate_id).unwrap_or_default();
            let kind = match &p.kind {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            if crate_id == "0" {
                local_paths.entry(p.path.join("::")).or_insert_with(Vec::new).push((id.clone(), kind.clone()));
            }
            paths.insert(id, PathInfo { crate_id, path: p.path, kind });
        }
        let external = raw.external_crates.into_iter().map(|(k, v)| (k, v.name)).collect();
        Ok(Crate {
            name,
            root: id_str(&raw.root).unwrap_or_default(),
            format_version: raw.format_version,
            crate_version: raw.crate_version.unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" "),
            index,
            paths,
            local_paths,
            external,
        })
    }

    pub fn item(&self, id: &str) -> Option<&Value> {
        let e = self.index.get(id)?;
        Some(e.parsed.get_or_init(|| {
            let mut v: Value = serde_json::from_str(e.raw.get()).unwrap_or(Value::Null);
            normalize(&mut v);
            v
        }))
    }

    pub fn has(&self, id: &str) -> bool {
        self.index.contains_key(id)
    }

    /// Ids of all impl blocks, found cheaply by peeking at the raw text.
    pub fn impl_ids(&self) -> Vec<Id> {
        self.index
            .iter()
            .filter(|(_, e)| {
                let r = e.raw.get();
                r.contains("{\"impl\":{") || r.contains("\"kind\":\"impl\"")
            })
            .map(|(k, _)| k.clone())
            .collect()
    }
}

/// Older formats (up to about v25) encode types and other enums adjacently tagged,
/// `{"kind": "resolved_path", "inner": {...}}`; newer ones externally tagged,
/// `{"resolved_path": {...}}`. Rewrite the former into the latter, everywhere.
pub fn normalize(v: &mut Value) {
    match v {
        Value::Object(map) => {
            let adjacently_tagged = map.len() == 2 && map.get("kind").map(|k| k.is_string()).unwrap_or(false) && map.contains_key("inner");
            if adjacently_tagged {
                let kind = map.get("kind").and_then(|k| k.as_str()).unwrap_or("").to_string();
                let mut inner = map.remove("inner").unwrap_or(Value::Null);
                normalize(&mut inner);
                map.clear();
                map.insert(kind, inner);
                return;
            }
            for (_, x) in map.iter_mut() {
                normalize(x);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(normalize),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Accessors
// ---------------------------------------------------------------------------

/// The first present key among `keys`.
pub fn get<'a>(v: &'a Value, keys: &[&str]) -> &'a Value {
    for k in keys {
        if let Some(x) = v.get(*k) {
            if !x.is_null() {
                return x;
            }
        }
    }
    &NULL
}

pub fn flag(v: &Value, keys: &[&str]) -> bool {
    get(v, keys).as_bool().unwrap_or(false)
}

pub fn s<'a>(v: &'a Value) -> &'a str {
    v.as_str().unwrap_or("")
}

pub fn arr(v: &Value) -> &[Value] {
    v.as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

pub fn ids(v: &Value) -> Vec<Id> {
    arr(v).iter().filter_map(id_str).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Module,
    Use,
    ExternCrate,
    Struct,
    Enum,
    Union,
    Variant,
    StructField,
    Function,
    Trait,
    TraitAlias,
    Impl,
    TypeAlias,
    Constant,
    Static,
    Macro,
    ProcMacro,
    Primitive,
    AssocConst,
    AssocType,
    ExternType,
    Other,
}

impl Kind {
    fn from_name(n: &str) -> Kind {
        match n {
            "module" => Kind::Module,
            "use" | "import" => Kind::Use,
            "extern_crate" => Kind::ExternCrate,
            "struct" => Kind::Struct,
            "enum" => Kind::Enum,
            "union" => Kind::Union,
            "variant" => Kind::Variant,
            "struct_field" => Kind::StructField,
            "function" | "method" => Kind::Function,
            "trait" => Kind::Trait,
            "trait_alias" => Kind::TraitAlias,
            "impl" => Kind::Impl,
            "type_alias" | "typedef" => Kind::TypeAlias,
            "constant" => Kind::Constant,
            "static" => Kind::Static,
            "macro" => Kind::Macro,
            "proc_macro" => Kind::ProcMacro,
            "primitive" => Kind::Primitive,
            "assoc_const" => Kind::AssocConst,
            "assoc_type" => Kind::AssocType,
            "extern_type" | "foreign_type" => Kind::ExternType,
            _ => Kind::Other,
        }
    }

    /// rustdoc's URL prefix, which this site mirrors so that links written for
    /// doc.rust-lang.org (in the Reference, release notes, ...) keep working.
    pub fn url_prefix(self) -> &'static str {
        match self {
            Kind::Struct => "struct",
            Kind::Enum => "enum",
            Kind::Union => "union",
            Kind::Function => "fn",
            Kind::Trait => "trait",
            Kind::TraitAlias => "traitalias",
            Kind::TypeAlias => "type",
            Kind::Constant => "constant",
            Kind::Static => "static",
            Kind::Macro | Kind::ProcMacro => "macro",
            Kind::Primitive => "primitive",
            Kind::ExternType => "foreigntype",
            Kind::AssocConst => "associatedconstant",
            Kind::AssocType => "associatedtype",
            _ => "item",
        }
    }

    /// Plural heading used in module listings.
    pub fn plural(self) -> &'static str {
        match self {
            Kind::Module => "Modules",
            Kind::Struct => "Structs",
            Kind::Enum => "Enums",
            Kind::Union => "Unions",
            Kind::Function => "Functions",
            Kind::Trait => "Traits",
            Kind::TraitAlias => "Trait aliases",
            Kind::TypeAlias => "Type aliases",
            Kind::Constant => "Constants",
            Kind::Static => "Statics",
            Kind::Macro => "Macros",
            Kind::ProcMacro => "Attribute and derive macros",
            Kind::Primitive => "Primitive types",
            Kind::ExternType => "Foreign types",
            Kind::Use => "Re-exports",
            _ => "Other items",
        }
    }

    /// The small "(struct)" style label shown under descriptions, as cppreference does.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Module => "module",
            Kind::Struct => "struct",
            Kind::Enum => "enum",
            Kind::Union => "union",
            Kind::Function => "function",
            Kind::Trait => "trait",
            Kind::TraitAlias => "trait alias",
            Kind::TypeAlias => "type alias",
            Kind::Constant => "constant",
            Kind::Static => "static",
            Kind::Macro => "macro",
            Kind::ProcMacro => "macro",
            Kind::Primitive => "primitive type",
            Kind::ExternType => "foreign type",
            Kind::AssocConst => "associated constant",
            Kind::AssocType => "associated type",
            Kind::Variant => "variant",
            Kind::StructField => "field",
            _ => "item",
        }
    }

    /// Order of sections on module pages.
    pub fn order(self) -> u8 {
        match self {
            Kind::Module => 0,
            Kind::Primitive => 1,
            Kind::Macro => 2,
            Kind::Struct => 3,
            Kind::Enum => 4,
            Kind::Union => 5,
            Kind::Trait => 6,
            Kind::TraitAlias => 7,
            Kind::Function => 8,
            Kind::TypeAlias => 9,
            Kind::Constant => 10,
            Kind::Static => 11,
            Kind::ProcMacro => 12,
            Kind::ExternType => 13,
            _ => 20,
        }
    }

    pub fn is_type_like(self) -> bool {
        matches!(self, Kind::Struct | Kind::Enum | Kind::Union | Kind::Primitive | Kind::ExternType)
    }
}

/// The item's kind and the object holding its kind-specific data.
pub fn kind_inner(item: &Value) -> (Kind, &Value) {
    if let Some(obj) = item.get("inner").and_then(|i| i.as_object()) {
        if let Some(k) = item.get("kind").and_then(|k| k.as_str()) {
            // Old formats: {"kind": "struct", "inner": {...}}
            return (Kind::from_name(k), item.get("inner").unwrap());
        }
        if let Some((k, v)) = obj.iter().next() {
            return (Kind::from_name(k), v);
        }
    }
    if let Some(k) = item.get("kind").and_then(|k| k.as_str()) {
        return (Kind::from_name(k), &NULL);
    }
    (Kind::Other, &NULL)
}

pub fn kind(item: &Value) -> Kind {
    kind_inner(item).0
}

/// Attributes as strings, whatever their encoding.
pub fn attrs(item: &Value) -> Vec<String> {
    arr(&item["attrs"])
        .iter()
        .map(|a| match a {
            Value::String(s) => s.clone(),
            Value::Object(o) => match o.get("other") {
                Some(Value::String(s)) => s.clone(),
                _ => a.to_string(),
            },
            other => other.to_string(),
        })
        .collect()
}

pub fn is_hidden(item: &Value) -> bool {
    attrs(item).iter().any(|a| {
        let a = a.replace(' ', "");
        a.contains("doc(hidden)") || a == "hidden" || a.contains("\"hidden\"") && a.contains("doc")
    })
}

pub fn is_public(item: &Value) -> bool {
    match &item["visibility"] {
        Value::String(v) => v == "public" || v == "default",
        Value::Null => true,
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stab {
    Stable(crate::dist::Version),
    Unstable(String),
    Inherit,
}

/// Stability of an item: the `stability` field (newer formats) or the
/// `#[stable]` / `#[unstable]` attribute text (older formats).
pub fn stability(item: &Value, current: crate::dist::Version) -> Stab {
    let parse_since = |s: &str| -> crate::dist::Version {
        if s.contains("CURRENT_RUSTC_VERSION") {
            current
        } else {
            crate::dist::Version::parse(s).unwrap_or(current)
        }
    };
    if let Some(st) = item.get("stability") {
        if st.is_null() {
            return Stab::Inherit;
        }
        let level = &st["level"];
        if let Some(stable) = level.get("stable") {
            return Stab::Stable(parse_since(s(&stable["since"])));
        }
        return Stab::Unstable(s(&st["feature"]).to_string());
    }
    for a in attrs(item) {
        // Inner attributes (`#![unstable(..)]` on a module) count the same.
        let a = a.trim().replacen("#![", "#[", 1);
        let a = a.as_str();
        if a.starts_with("#[stable(") {
            if let Some(i) = a.find("since") {
                let rest = &a[i..];
                let v = rest.split('"').nth(1).unwrap_or("");
                return Stab::Stable(parse_since(v));
            }
            return Stab::Stable(current);
        }
        if a.starts_with("#[unstable(") {
            let feat = a
                .find("feature")
                .and_then(|i| a[i..].split('"').nth(1))
                .unwrap_or("")
                .to_string();
            return Stab::Unstable(feat);
        }
    }
    Stab::Inherit
}

pub struct Deprecation {
    pub since: Option<String>,
    pub note: Option<String>,
}

pub fn deprecation(item: &Value) -> Option<Deprecation> {
    let d = item.get("deprecation")?;
    if d.is_null() {
        return None;
    }
    Some(Deprecation {
        since: d["since"].as_str().map(|s| s.to_string()),
        note: d["note"].as_str().map(|s| s.to_string()),
    })
}

pub fn docs(item: &Value) -> &str {
    item["docs"].as_str().unwrap_or("")
}

pub fn name(item: &Value) -> &str {
    item["name"].as_str().unwrap_or("")
}

/// The intra-doc link table of an item: link text -> id.
pub fn links(item: &Value) -> HashMap<String, Id> {
    item["links"]
        .as_object()
        .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), id_str(v)?))).collect())
        .unwrap_or_default()
}
