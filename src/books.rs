//! Re-renders mdBook output (the Rust Reference, the Edition Guide) shipped in the
//! `rust-docs` component, inside the site's frame. The original directory layout is
//! kept so relative links between chapters, and to `../std/...`, keep working.

use crate::highlight::highlight;
use crate::layout::Frame;
use crate::markdown::join_rel;
use crate::types::esc;
use scraper::{ElementRef, Html, Node, Selector};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct TocNode {
    pub title: String,
    /// Path relative to the book root, e.g. "expressions/if-expr.html".
    pub href: Option<String>,
    pub children: Vec<TocNode>,
}

pub struct BookPage {
    pub href: String,
    pub title: String,
    pub body: String,
    /// The "Summary" list (Edition Guide convention) or first paragraph, as HTML.
    pub summary: String,
    /// Indices of TOC ancestors, as (title, href).
    pub ancestors: Vec<(String, Option<String>)>,
}

pub struct Book {
    /// Output directory, e.g. "reference".
    pub dir: String,
    pub title: String,
    pub toc: Vec<TocNode>,
    pub pages: Vec<BookPage>,
    /// (old chapter path, target) pairs from mdBook redirect stubs.
    pub redirects: Vec<(String, String)>,
}

fn text_of(e: ElementRef) -> String {
    e.text().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_ol(ol: ElementRef) -> Vec<TocNode> {
    let mut out: Vec<TocNode> = vec![];
    for li in ol.children().filter_map(ElementRef::wrap) {
        if li.value().name() != "li" {
            continue;
        }
        let classes: Vec<&str> = li.value().classes().collect();
        if classes.contains(&"spacer") {
            continue;
        }
        // Find the link and any nested list, without descending into the nested list.
        let mut link: Option<ElementRef> = None;
        let mut nested: Option<ElementRef> = None;
        let mut stack: Vec<ElementRef> = li.children().filter_map(ElementRef::wrap).collect();
        stack.reverse();
        while let Some(e) = stack.pop() {
            match e.value().name() {
                "ol" => {
                    if nested.is_none() {
                        nested = Some(e);
                    }
                }
                "a" if link.is_none() => link = Some(e),
                _ => {
                    let mut kids: Vec<ElementRef> = e.children().filter_map(ElementRef::wrap).collect();
                    kids.reverse();
                    stack.extend(kids);
                }
            }
        }
        let children = nested.map(parse_ol).unwrap_or_default();
        match link {
            Some(a) => {
                let number = a
                    .select(&Selector::parse("strong").unwrap())
                    .next()
                    .map(text_of)
                    .unwrap_or_default();
                let full = text_of(a);
                let title = full.strip_prefix(&number).unwrap_or(&full).trim().to_string();
                let href = a.value().attr("href").map(|h| h.split('#').next().unwrap_or(h).to_string());
                out.push(TocNode { title, href, children });
            }
            None if classes.contains(&"part-title") => {
                out.push(TocNode { title: text_of(li), href: None, children });
            }
            None => {
                // Older mdBook: the sub-list sits in its own <li> after its parent.
                if let Some(prev) = out.last_mut() {
                    prev.children.extend(children);
                } else {
                    out.extend(children);
                }
            }
        }
    }
    out
}

fn read_toc(src: &Path) -> Option<Vec<TocNode>> {
    let sel = Selector::parse("ol.chapter").unwrap();
    for f in ["toc.html", "index.html"] {
        let Ok(text) = std::fs::read_to_string(src.join(f)) else { continue };
        let doc = Html::parse_document(&text);
        if let Some(ol) = doc.select(&sel).next() {
            let toc = parse_ol(ol);
            if !toc.is_empty() {
                return Some(toc);
            }
        }
    }
    None
}

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];
const DROP: &[&str] = &["script", "style", "nav", "button", "noscript", "iframe", "link", "meta"];

struct Ser<'a> {
    page_dir: String,
    version: &'a str,
    exists: &'a dyn Fn(&str) -> bool,
    out: String,
    first_h1: Option<String>,
}

impl Ser<'_> {
    fn rewrite_url(&self, url: &str) -> String {
        if url.starts_with("http:") || url.starts_with("https:") || url.starts_with('#') || url.starts_with("mailto:") {
            return url.to_string();
        }
        let (path, frag) = match url.split_once('#') {
            Some((p, f)) => (p, format!("#{f}")),
            None => (url, String::new()),
        };
        let joined = join_rel(&self.page_dir, path);
        if (self.exists)(&joined) || (self.exists)(&format!("{joined}/index.html")) {
            let target = if (self.exists)(&joined) { joined } else { format!("{joined}/index.html") };
            return format!("@/{target}{frag}");
        }
        format!("https://doc.rust-lang.org/{}/{joined}{frag}", self.version)
    }

    fn node(&mut self, n: ego_tree::NodeRef<Node>) {
        match n.value() {
            Node::Text(t) => self.out.push_str(&esc_text(t)),
            Node::Element(e) => {
                let name = e.name();
                if DROP.contains(&name) {
                    return;
                }
                let classes: Vec<&str> = e.classes().collect();
                if classes.iter().any(|c| matches!(*c, "nav-chapters" | "mobile-nav-chapters" | "nav-wrapper" | "boring")) {
                    return;
                }
                if name == "h1" && self.first_h1.is_none() {
                    self.first_h1 = Some(ElementRef::wrap(n).map(text_of).unwrap_or_default());
                    return;
                }
                if name == "pre" {
                    if let Some(code) = n.children().filter_map(ElementRef::wrap).find(|c| c.value().name() == "code") {
                        let cls = code.value().attr("class").unwrap_or("");
                        let is_rust = cls.contains("language-rust") || !cls.contains("language-");
                        let mut txt = String::new();
                        collect_text(*code, &mut txt);
                        let txt = txt.trim_matches('\n');
                        if is_rust && !cls.contains("language-text") {
                            self.out.push_str(&format!("<pre class=\"code rust\"><code>{}</code></pre>", highlight(txt)));
                        } else {
                            self.out.push_str(&format!("<pre class=\"code text\"><code>{}</code></pre>", esc(txt)));
                        }
                        return;
                    }
                }
                self.out.push('<');
                self.out.push_str(name);
                for (k, v) in e.attrs() {
                    let v = match (name, k) {
                        (_, "href") | ("img", "src") => self.rewrite_url(v),
                        _ => v.to_string(),
                    };
                    if k == "target" {
                        continue;
                    }
                    self.out.push_str(&format!(" {k}=\"{}\"", esc(&v)));
                }
                self.out.push('>');
                if VOID.contains(&name) {
                    return;
                }
                for c in n.children() {
                    self.node(c);
                }
                self.out.push_str(&format!("</{name}>"));
            }
            _ => {}
        }
    }
}

fn esc_text(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn collect_text(n: ego_tree::NodeRef<Node>, out: &mut String) {
    for c in n.children() {
        match c.value() {
            Node::Text(t) => out.push_str(t),
            Node::Element(e) => {
                if e.classes().any(|x| x == "boring") {
                    continue;
                }
                collect_text(c, out);
            }
            _ => {}
        }
    }
}

fn flatten(nodes: &[TocNode], ancestors: &mut Vec<(String, Option<String>)>, out: &mut Vec<(TocNode, Vec<(String, Option<String>)>)>) {
    for n in nodes {
        out.push((n.clone(), ancestors.clone()));
        ancestors.push((n.title.clone(), n.href.clone()));
        flatten(&n.children, ancestors, out);
        ancestors.pop();
    }
}

/// Extracts summary text: the list after a "Summary" heading, else the first paragraph.
fn summary_of(body: &str) -> String {
    let lower = body.to_lowercase();
    if let Some(i) = lower.find(">summary</a></h2>").or_else(|| lower.find(">summary</h2>")) {
        let rest = &body[i..];
        if let (Some(a), Some(b)) = (rest.find("<ul>"), rest.find("</ul>")) {
            if a < b && a < 200 {
                return rest[a..b + 5].to_string();
            }
        }
    }
    if let (Some(a), Some(b)) = (body.find("<p>"), body.find("</p>")) {
        if a < b {
            return body[a..b + 4].to_string();
        }
    }
    String::new()
}

/// Loads an mdBook from `src` (its HTML output). `dir` is where it will live in the site.
pub fn load(src: &Path, dir: &str, title: &str, version: &str, exists: &dyn Fn(&str) -> bool) -> Option<Book> {
    if !src.is_dir() {
        return None;
    }
    let toc = read_toc(src).unwrap_or_else(|| {
        vec![TocNode { title: title.to_string(), href: Some("index.html".into()), children: vec![] }]
    });
    let mut flat = vec![];
    flatten(&toc, &mut vec![], &mut flat);
    let main_sel = Selector::parse("main").unwrap();
    let mut pages = vec![];
    for (node, ancestors) in flat {
        let Some(href) = node.href.clone() else { continue };
        if pages.iter().any(|p: &BookPage| p.href == href) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(src.join(&href)) else { continue };
        let doc = Html::parse_document(&text);
        let root = doc
            .select(&main_sel)
            .next()
            .or_else(|| doc.select(&Selector::parse("#content").unwrap()).next())
            .or_else(|| doc.select(&Selector::parse("body").unwrap()).next());
        let Some(root) = root else { continue };
        let page_dir = format!("{dir}/{}", href.rsplit_once('/').map(|(d, _)| d).unwrap_or(""));
        let mut ser = Ser { page_dir: page_dir.trim_end_matches('/').to_string(), version, exists, out: String::new(), first_h1: None };
        for c in root.children() {
            ser.node(c);
        }
        let body = ser.out;
        let page_title = ser.first_h1.filter(|t| !t.is_empty()).unwrap_or_else(|| node.title.clone());
        let summary = summary_of(&body);
        pages.push(BookPage { href, title: page_title, body, summary, ancestors });
    }
    // mdBook leaves redirect stubs at old chapter URLs; keep them so old links work.
    let mut redirects = vec![];
    let mut stack = vec![src.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let Ok(rel) = p.strip_prefix(src) else { continue };
            let rel = rel.to_string_lossy().replace('\\', "/");
            if !rel.ends_with(".html") || pages.iter().any(|pg| pg.href == rel) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            if text.len() > 4000 || !text.contains("http-equiv=\"refresh\"") {
                continue;
            }
            if let Some(i) = text.find("URL=").or_else(|| text.find("url=")) {
                let target: String = text[i + 4..].chars().take_while(|c| *c != '"' && *c != '\'').collect();
                // Keep the target relative if it is on this site, else send it to doc.rust-lang.org.
                let page_dir = format!("{dir}/{}", rel.rsplit_once('/').map(|(d, _)| d).unwrap_or(""));
                let (path, frag) = target.split_once('#').map(|(p, f)| (p, format!("#{f}"))).unwrap_or((&target, String::new()));
                let joined = join_rel(page_dir.trim_end_matches('/'), path);
                let target = if target.starts_with("http") || exists(&joined) || joined.starts_with(&format!("{dir}/")) {
                    target.clone()
                } else {
                    format!("https://doc.rust-lang.org/{version}/{joined}{frag}")
                };
                redirects.push((rel, target));
            }
        }
    }
    Some(Book { dir: dir.to_string(), title: title.to_string(), toc, pages, redirects })
}

impl Book {
    pub fn url(&self, href: &str) -> String {
        format!("{}/{}", self.dir, href)
    }

    /// Frames for every chapter, with breadcrumbs and previous/next links.
    pub fn frames(&self, root_label: &str, root_url: &str) -> Vec<(String, Frame)> {
        let mut out = vec![];
        for (i, p) in self.pages.iter().enumerate() {
            let mut navbar = vec![
                ("Rust".to_string(), Some("index.html".to_string())),
                (esc(root_label), Some(root_url.to_string())),
            ];
            for (t, h) in &p.ancestors {
                navbar.push((esc(t), h.as_ref().map(|h| self.url(h))));
            }
            navbar.push((esc(&p.title), None));
            let prev = i.checked_sub(1).map(|j| &self.pages[j]);
            let next = self.pages.get(i + 1);
            let mut nav = String::from("<div class=\"rr-book-nav\">");
            nav.push_str(&match prev {
                Some(pp) => format!("<a href=\"@/{}\">&larr; {}</a>", self.url(&pp.href), esc(&pp.title)),
                None => "<span></span>".into(),
            });
            nav.push_str(&match next {
                Some(np) => format!("<a href=\"@/{}\">{} &rarr;</a>", self.url(&np.href), esc(&np.title)),
                None => "<span></span>".into(),
            });
            nav.push_str("</div>");
            out.push((
                self.url(&p.href),
                Frame {
                    title: format!("{} - {}", p.title, self.title),
                    heading: esc(&p.title),
                    navbar,
                    body: format!("<div class=\"rr-book\">{}</div>\n{nav}", p.body),
                },
            ));
        }
        out
    }

    pub fn page(&self, href: &str) -> Option<&BookPage> {
        self.pages.iter().find(|p| p.href == href)
    }

    /// A TOC rendered as nested lists.
    pub fn toc_html(&self, nodes: &[TocNode]) -> String {
        let mut o = String::from("<ol>");
        for n in nodes {
            o.push_str("<li>");
            match &n.href {
                Some(h) => o.push_str(&format!("<a href=\"@/{}\">{}</a>", self.url(h), esc(&n.title))),
                None => o.push_str(&format!("<b>{}</b>", esc(&n.title))),
            }
            if !n.children.is_empty() {
                o.push_str(&self.toc_html(&n.children));
            }
            o.push_str("</li>");
        }
        o.push_str("</ol>");
        o
    }
}
