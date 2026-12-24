//! Reads the web for the model. Only addresses that everybody can reach: a page must not be able to send the app
//! to the router, to another program on this computer or to a cloud server's own data.

use crate::network::is_outside;
use crate::{Access, Ctx, Failure, FailureKind, Output, Plan, Result, short, text_of};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{ACCEPT, CONTENT_TYPE, LOCATION};
use reqwest::{Client, Url};
use serde_json::{Value, json};
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const MOST: usize = 4 * 1024 * 1024;

/// Looks names up and gives back only addresses out on the internet. The connection then goes to exactly these.
struct Guard;

impl Resolve for Guard {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let host = name.as_str().to_string();
            let found: Vec<SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.filter(|a| is_outside(a.ip())).collect();
            if found.is_empty() {
                return Err(format!("{host} is not a public address").into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

pub struct Web {
    guarded: Client,
    /// For hosts of this computer that the user listed by name.
    open: Client,
}

pub struct Page {
    pub url: String,
    pub kind: String,
    pub title: String,
    pub text: String,
}

/// What a search brought, and who was asked.
#[derive(Debug)]
pub struct Found {
    pub text: String,
    pub with: String,
}

pub type Finding<'a> = Pin<Box<dyn Future<Output = Result<Found>> + Send + 'a>>;

/// Looks things up on the web. Which service does that, and what may be used of it, is decided outside.
pub trait Searcher: Send + Sync {
    /// Who gets the question, as the user reads it.
    fn place(&self) -> String;
    fn search<'a>(&'a self, query: &'a str, most: usize) -> Finding<'a>;
}

/// The hits of a search as a model reads them. SearXNG and Tavily have the same names for them.
pub fn hits(reply: &Value, most: usize, length: usize) -> String {
    let mut out = String::new();
    for (i, hit) in reply["results"].as_array().into_iter().flatten().take(most).enumerate() {
        let one = |key: &str| hit[key].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        let short: String = one("content").chars().take(length).collect();
        out.push_str(&format!("{}. {}\n   {}\n   {short}\n", i + 1, one("title"), one("url")));
    }
    if out.is_empty() { "Nothing was found.".into() } else { out }
}

fn failed(e: reqwest::Error) -> Failure {
    let mut why = String::from("The page could not be read");
    let mut source: Option<&dyn std::error::Error> = std::error::Error::source(&e);
    let mut last = String::new();
    while let Some(s) = source {
        last = s.to_string();
        source = s.source();
    }
    if e.is_timeout() {
        return Failure::new(FailureKind::Timeout, "The page did not answer in time.");
    }
    if !last.is_empty() {
        why.push_str(&format!(": {last}"));
    }
    Failure::failed(why)
}

/// "localhost:3000" is on a list as itself, "docs.rs" also covers no other name, "*.rust-lang.org" covers every name below it.
pub fn listed(url: &Url, hosts: &[String]) -> bool {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let with_port = format!("{host}:{}", url.port_or_known_default().unwrap_or(0));
    hosts.iter().any(|h| {
        let h = h.trim().to_ascii_lowercase();
        h == host || h == with_port || h.strip_prefix("*.").is_some_and(|base| host.ends_with(&format!(".{base}")))
    })
}

/// On this computer or its network.
pub fn is_local(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<IpAddr>() {
        Ok(ip) => !is_outside(ip),
        Err(_) => {
            const ENDS: [&str; 9] =
                [".localhost", ".localdomain", ".local", ".test", ".internal", ".lan", ".home", ".corp", ".home.arpa"];
            !host.contains('.') || ENDS.iter().any(|e| host.ends_with(e))
        }
    }
}

/// The part of an address that the user agrees to.
fn site_of(url: &Url) -> String {
    let host = url.host_str().unwrap_or("").trim_start_matches("www.").to_ascii_lowercase();
    // On this computer every port is a program of its own.
    if is_local(url) { format!("{host}:{}", url.port_or_known_default().unwrap_or(0)) } else { host }
}

/// Whether a page may lead there by itself. Another site only follows if the user listed both, and never from the internet
/// to this computer: a page out there must not be able to use a program here, even one that is on the list.
pub fn may_lead(from: &Url, to: &Url, hosts: &[String]) -> bool {
    site_of(from) == site_of(to) || (listed(from, hosts) && listed(to, hosts) && is_local(from) == is_local(to))
}

pub fn check(text: &str, hosts: &[String]) -> Result<Url> {
    let url = Url::parse(text.trim())
        .map_err(|_| Failure::invalid(format!("\"{text}\" is not a complete web address. It starts with https://.")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Failure::refused("Only addresses with http:// or https:// can be read."));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Failure::refused("An address with a user name or password in it is not opened."));
    }
    if is_local(&url) && !listed(&url, hosts) {
        return Err(Failure::refused(format!(
            "\"{}\" is on this computer or its network. The user can allow it by adding it to the list of hosts in Settings.",
            url.host_str().unwrap_or("")
        )));
    }
    Ok(url)
}

impl Web {
    pub fn new(user_agent: &str) -> std::result::Result<Self, String> {
        let make = || {
            Client::builder()
                .user_agent(user_agent)
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(12))
                .timeout(Duration::from_secs(35))
                .referer(false)
                // A proxy would look the names up itself and the guard would see nothing.
                .no_proxy()
        };
        let build = |b: reqwest::ClientBuilder| b.build().map_err(|e| format!("could not start the web reader: {e}"));
        Ok(Self { guarded: build(make().dns_resolver(Arc::new(Guard)))?, open: build(make())? })
    }

    async fn get(&self, url: &Url, hosts: &[String], accept: &str) -> Result<reqwest::Response> {
        let client = if is_local(url) && listed(url, hosts) { &self.open } else { &self.guarded };
        client.get(url.clone()).header(ACCEPT, accept).send().await.map_err(failed)
    }

    async fn body(mut response: reqwest::Response) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        while let Some(piece) = response.chunk().await.map_err(failed)? {
            out.extend_from_slice(&piece);
            if out.len() > MOST {
                out.truncate(MOST);
                break;
            }
        }
        Ok(out)
    }

    pub async fn fetch(&self, address: &str, hosts: &[String]) -> Result<Page> {
        let mut url = check(address, hosts)?;
        for _ in 0..6 {
            let response = self
                .get(
                    &url,
                    hosts,
                    "text/html,application/xhtml+xml,text/plain,text/markdown,application/json;q=0.9,*/*;q=0.5",
                )
                .await?;
            let status = response.status();
            if status.is_redirection() {
                let to = response.headers().get(LOCATION).and_then(|v| v.to_str().ok()).and_then(|l| url.join(l).ok());
                let Some(to) = to else { return Err(Failure::failed("The page leads nowhere.")) };
                let next = check(to.as_str(), hosts)?;
                // The user agreed to one site. Another one is a new question.
                if !may_lead(&url, &next, hosts) {
                    let why = "This address leads to another site. Call fetch_url with that one if you need it.";
                    return Err(Failure::failed(why).with(short(next.as_str(), 1_000)));
                }
                url = next;
                continue;
            }
            if !status.is_success() {
                return Err(Failure::failed(format!(
                    "The site answered {} {}.",
                    status.as_u16(),
                    status.canonical_reason().unwrap_or("")
                )));
            }
            let kind =
                response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
            let mime = kind.split(';').next().unwrap_or("").trim().to_string();
            let readable = mime.is_empty()
                || mime.starts_with("text/")
                || ["json", "xml", "javascript", "yaml", "toml"].iter().any(|w| mime.contains(w));
            if !readable {
                let kind = format!("The site says what it is: {}", short(&mime, 200));
                return Err(Failure::invalid("This is not a page with text.").with(kind));
            }
            let bytes = Self::body(response).await?;
            let text = crate::docs::decode(&bytes, &kind);
            let html = mime.contains("html") || (mime.is_empty() && text.trim_start().starts_with('<'));
            let (title, text) = if html { html_text(&text, Some(&url)) } else { (String::new(), text) };
            return Ok(Page { url: url.to_string(), kind: mime, title, text });
        }
        Err(Failure::failed("The page keeps leading to another one."))
    }

    /// Asks a SearXNG server.
    pub async fn searx(&self, server: &str, query: &str, most: usize) -> Result<String> {
        let wrong = || Failure::failed("The address of the search server in Settings is not valid.");
        let mut url = Url::parse(server.trim()).map_err(|_| wrong())?;
        if !url.path().ends_with("/search") {
            let path = format!("{}/search", url.path().trim_end_matches('/'));
            url.set_path(&path);
        }
        url.query_pairs_mut().append_pair("q", query).append_pair("format", "json");
        // The user named this server, so it may be on this computer.
        let response = self.open.get(url).header(ACCEPT, "application/json").send().await.map_err(failed)?;
        let status = response.status();
        if !status.is_success() {
            let more = if status.as_u16() == 403 {
                " A SearXNG server has to allow the format \"json\" in its settings."
            } else {
                ""
            };
            return Err(Failure::failed(format!("The search server answered {}.{more}", status.as_u16())));
        }
        let reply: Value = serde_json::from_slice(&Self::body(response).await?)
            .map_err(|_| Failure::failed("The search server did not answer with JSON."))?;
        Ok(hits(&reply, most, 400))
    }
}

pub fn plan(name: &str, args: &Value, ctx: &Ctx) -> Result<Plan> {
    if name == "web_search" {
        let Some(searcher) = &ctx.search else {
            return Err(Failure::refused(
                "No search service is set up. The user can do that under Settings > Tools: a free key from Tavily, or the address of a SearXNG server.",
            ));
        };
        let mut plan = Plan::new(Access::Network, format!("Search the web for \"{}\"", text_of(args, "query")));
        plan.subject = Some(format!("search at {}", searcher.place()));
        return Ok(plan);
    }
    let url = check(text_of(args, "url"), &ctx.hosts)?;
    let mut plan = Plan::new(Access::Network, format!("Read {}", short(url.as_str(), 300)));
    plan.subject = url.host_str().map(str::to_string);
    plan.details = json!({ "url": url.as_str() });
    Ok(plan)
}

pub async fn run(name: &str, args: &Value, ctx: &Ctx) -> Result<Output> {
    let stop = |cancel: &CancellationToken| cancel.clone().cancelled_owned();
    if name == "web_search" {
        let query = text_of(args, "query");
        let most = args["max_results"].as_u64().unwrap_or(8) as usize;
        let searcher = ctx.search.as_ref().ok_or_else(|| Failure::refused("No search service is set up."))?;
        let found = tokio::select! {
            _ = stop(&ctx.cancel) => return Err(Failure::new(FailureKind::Cancelled, "Stopped.")),
            r = searcher.search(query, most) => r?,
        };
        let title = format!("Searched \"{query}\" with {}", found.with);
        return Ok(Output { untrusted: true, ..Output::new(title, found.text) });
    }
    let page = tokio::select! {
        _ = stop(&ctx.cancel) => return Err(Failure::new(FailureKind::Cancelled, "Stopped.")),
        r = ctx.web.fetch(text_of(args, "url"), &ctx.hosts) => r?,
    };
    let start = args["start"].as_u64().unwrap_or(0) as usize;
    let total = page.text.chars().count();
    let part: String = page.text.chars().skip(start).take(ctx.max_output * 3 / 4).collect();
    let end = start + part.chars().count();
    let more = if end < total {
        format!("\n\n[Characters {start} to {end} of {total}. Go on with start = {end}.]")
    } else {
        String::new()
    };
    let title = short(if page.title.is_empty() { &page.url } else { &page.title }, 300);
    Ok(Output {
        untrusted: true,
        data: json!({ "url": page.url }),
        ..Output::new(title.clone(), format!("{title}\n{}\n\n{part}{more}", page.url))
    })
}

// From HTML to text ----------------------------------------------------------------------------

pub fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(i, _)| i);
        let letter = end.and_then(|end| {
            let name = &rest[1..end];
            let code = |text: &str, base| {
                u32::from_str_radix(text, base).ok().and_then(char::from_u32).filter(|c| *c != '\0').map(String::from)
            };
            if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                return code(hex, 16);
            }
            if let Some(n) = name.strip_prefix('#') {
                return code(n, 10);
            }
            let known = match name {
                "amp" => "&",
                "lt" => "<",
                "gt" => ">",
                "quot" => "\"",
                "apos" => "'",
                "nbsp" => " ",
                "ndash" => "–",
                "mdash" => "—",
                "hellip" => "…",
                "lsquo" => "‘",
                "rsquo" => "’",
                "ldquo" => "“",
                "rdquo" => "”",
                "copy" => "©",
                "reg" => "®",
                "trade" => "™",
                "euro" => "€",
                "pound" => "£",
                "middot" => "·",
                "bull" => "•",
                "times" => "×",
                "laquo" => "«",
                "raquo" => "»",
                "deg" => "°",
                "rarr" => "→",
                "larr" => "←",
                "shy" | "zwnj" | "zwj" => "",
                _ => return None,
            };
            Some(known.to_string())
        });
        match (letter, end) {
            (Some(letter), Some(end)) => {
                out.push_str(&letter);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name) {
        let start = from + at;
        let after = start + name.len();
        let clean_start = start > 0 && lower.as_bytes()[start - 1].is_ascii_whitespace();
        let rest = tag[after..].trim_start();
        if clean_start && let Some(value) = rest.strip_prefix('=') {
            let value = value.trim_start();
            return match value.chars().next()? {
                q @ ('"' | '\'') => value[1..].split(q).next(),
                _ => value.split(|c: char| c.is_whitespace() || c == '>').next(),
            };
        }
        from = after;
    }
    None
}

/// The title and the words of a page, with headings, lists and links kept as plain text.
pub fn html_text(html: &str, base: Option<&Url>) -> (String, String) {
    let mut out = String::new();
    let mut title = String::new();
    let mut in_title = false;
    let mut keep_lines = 0usize;
    let mut link: Option<(String, usize)> = None;
    let mut rest = html;
    let add = |out: &mut String, text: &str, keep: bool| {
        let text = unescape(text);
        if keep {
            out.push_str(&text);
            return;
        }
        for (i, word) in text.split_whitespace().enumerate() {
            let gap = i > 0 || text.starts_with(char::is_whitespace);
            if gap && !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
            out.push_str(word);
        }
        if text.ends_with(char::is_whitespace) && !out.ends_with([' ', '\n']) && !out.is_empty() {
            out.push(' ');
        }
    };
    let line = |out: &mut String, n: usize| {
        while out.ends_with(' ') {
            out.pop();
        }
        let have = out.len() - out.trim_end_matches('\n').len();
        if !out.is_empty() {
            (have..n).for_each(|_| out.push('\n'));
        }
    };
    while let Some(at) = rest.find('<') {
        let words = &rest[..at];
        if in_title {
            title.push_str(words)
        } else {
            add(&mut out, words, keep_lines > 0)
        }
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |e| &comment[e + 3..]);
            continue;
        }
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        match name.as_str() {
            "script" | "style" | "noscript" | "svg" | "template" | "iframe" | "head"
                if !closing && !tag.ends_with('/') =>
            {
                if name == "head" {
                    // The title is in there.
                    continue;
                }
                let close = format!("</{name}");
                // Bytes of ASCII letters never sit inside another letter, so the place is good for the original too.
                let place = rest.as_bytes().windows(close.len()).position(|w| w.eq_ignore_ascii_case(close.as_bytes()));
                rest = place.and_then(|p| rest[p..].find('>').map(|e| &rest[p + e + 1..])).unwrap_or("");
            }
            "title" => in_title = !closing && title.is_empty(),
            "pre" => {
                line(&mut out, 1);
                keep_lines = if closing { keep_lines.saturating_sub(1) } else { keep_lines + 1 };
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                line(&mut out, 2);
                if !closing {
                    let level = name.as_bytes()[1] - b'0';
                    out.push_str(&format!("{} ", "#".repeat(level as usize)));
                }
            }
            "li" if !closing => {
                line(&mut out, 1);
                out.push_str("- ");
            }
            "br" | "tr" | "dt" | "dd" | "option" => line(&mut out, 1),
            "td" | "th" if closing => out.push_str(" | "),
            "p" | "div" | "section" | "article" | "ul" | "ol" | "table" | "blockquote" | "header" | "footer"
            | "main" | "nav" | "aside" | "form" | "figure" | "hr" => {
                line(&mut out, if matches!(name.as_str(), "p" | "table" | "blockquote" | "ul" | "ol") { 2 } else { 1 })
            }
            "a" if !closing => {
                let to = attribute(tag, "href")
                    .map(unescape)
                    .filter(|h| !h.starts_with(['#']) && !h.to_ascii_lowercase().starts_with("javascript:"));
                link = to.map(|h| (base.and_then(|b| b.join(&h).ok()).map_or(h, |u| u.to_string()), out.len()));
            }
            "a" => {
                if let Some((to, from)) = link.take()
                    && out.get(from..).is_some_and(|t| !t.trim().is_empty() && t.trim() != to)
                {
                    let trimmed = out.trim_end().len();
                    out.truncate(trimmed.max(from));
                    out.push_str(&format!(" ({to})"));
                }
            }
            "img" => {
                if let Some(alt) = attribute(tag, "alt").filter(|a| !a.trim().is_empty()) {
                    add(&mut out, &format!(" [picture: {alt}] "), false);
                }
            }
            _ => {}
        }
    }
    if !rest.contains('<') {
        add(&mut out, rest, false);
    }
    (unescape(title.trim()), out.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Folder;
    use axum::Router;
    use axum::response::{Html, Redirect};
    use axum::routing::get;

    #[test]
    fn only_whole_addresses_out_on_the_internet_are_read() {
        for bad in [
            "http://localhost/",
            "http://127.1/",
            "http://2130706433/",
            "http://0x7f.1/",
            "http://[::1]/",
            "http://router/",
            "http://nas.local/",
            "http://metadata.google.internal/",
            "http://my-shop.test/",
            "http://pc.localdomain/",
            "http://localhost./",
            "file:///etc/passwd",
            "ftp://x.com/",
            "https://user:pass@x.com/",
            "javascript:alert(1)",
            "x.com",
        ] {
            assert!(check(bad, &[]).is_err(), "{bad}");
        }
        assert!(check("https://example.com/a?b=c", &[]).is_ok());
        assert!(check("http://localhost:3000/", &["localhost:3000".into()]).is_ok());
        assert!(check("http://localhost:3001/", &["localhost:3000".into()]).is_err());
        // The names that local web servers give to the user's own projects.
        assert!(check("http://my-shop.test/", &["my-shop.test".into()]).is_ok());
    }

    #[test]
    fn a_list_of_hosts_is_exact() {
        let on = |url: &str, host: &str| listed(&Url::parse(url).unwrap(), &[host.to_string()]);
        assert!(on("https://docs.rs/x", "docs.rs") && on("https://a.b.dev/", "*.b.dev"));
        assert!(
            !on("https://evil-docs.rs/x", "docs.rs")
                && !on("https://b.dev/", "*.b.dev")
                && !on("https://docs.rs.evil.com/", "docs.rs")
        );
    }

    #[test]
    fn which_pages_may_follow() {
        let hosts = ["localhost:3000", "localhost:5173", "*.docs.example", "shop.example"].map(String::from);
        for (from, to, yes) in [
            ("https://a.example/x", "https://a.example/b", true),
            ("https://a.example/x", "http://www.a.example/b", true),
            ("https://a.example/x", "https://pay.a.example/", false),
            ("https://a.example/x", "https://a.example.evil.example/", false),
            // Being on the list says something about that site, and nothing about who leads there.
            ("https://a.example/x", "https://x.docs.example/", false),
            ("https://a.example/x", "http://localhost:3000/x", false),
            ("https://shop.example/", "https://x.docs.example/", true),
            ("https://shop.example/", "http://localhost:3000/x", false),
            ("http://localhost:3000/", "http://localhost:5173/x", true),
            ("http://localhost:3000/", "http://localhost:4000/x", false),
            ("http://localhost:3000/", "https://shop.example/", false),
        ] {
            let at = |t: &str| Url::parse(t).unwrap();
            assert_eq!(may_lead(&at(from), &at(to), &hosts), yes, "{from} to {to}");
        }
    }

    #[test]
    fn a_page_becomes_text() {
        let html = r#"<html><head><title>Tea &amp; more</title><style>x{}</style></head><body><h1>Tea</h1><p>Green   <b>tea</b> is
            <a href="/good?a=1&amp;b=2">good</a>.<script>alert("<p>no</p>")</script></p><ul><li>One<li>Two</ul><pre>a
  b</pre><table><tr><td>1</td><td>2</td></tr></table><img alt="A cup"><!-- <p>hidden</p> -->&#8364;5 &unknown; <a href="javascript:x()">x</a></body></html>"#;
        let (title, text) = html_text(html, Some(&Url::parse("https://t.example/x").unwrap()));
        assert_eq!(title, "Tea & more");
        assert_eq!(
            text,
            "# Tea\n\nGreen tea is good (https://t.example/good?a=1&b=2).\n\n- One\n- Two\n\na\n  b\n\n1 | 2 |\n\n[picture: A cup] €5 &unknown; x"
        );
        for odd in ["<", "<a", "a < b", "<script>", "&", "&#xFFFFFFF;", "<a href=>x</a>", "<title>", "é<p>é"] {
            html_text(odd, None);
        }
    }

    /// A search server of the user's own.
    struct Own(Arc<Web>, String);

    impl Searcher for Own {
        fn place(&self) -> String {
            "127.0.0.1".into()
        }
        fn search<'a>(&'a self, query: &'a str, most: usize) -> Finding<'a> {
            Box::pin(async move { Ok(Found { text: self.0.searx(&self.1, query, most).await?, with: self.place() }) })
        }
    }

    #[tokio::test]
    async fn reads_only_what_was_allowed() {
        let app = Router::new()
            .route("/", get(|| async { Html("<title>Home</title><p>Hello from here</p>") }))
            .route("/title", get(|| async { Html(format!("<title>{}</title><p>x", "Agreed\n".repeat(9_000))) }))
            .route("/json", get(|| async { ([(CONTENT_TYPE, "application/json")], "{\"a\":1}") }))
            .route("/move", get(|| async { Redirect::temporary("/json") }))
            .route("/away", get(|| async { Redirect::temporary("https://example.com/") }))
            .route("/inside", get(|| async { Redirect::temporary("http://169.254.169.254/latest/meta-data") }))
            .route("/picture", get(|| async { ([(CONTENT_TYPE, "image/png")], "x") }))
            .route("/long", get(|| async { "word ".repeat(30_000) }))
            .route(
                "/search",
                get(|q: axum::extract::RawQuery| async move {
                    (
                        [(CONTENT_TYPE, "application/json")],
                        json!({ "results": [{ "title": q.0, "url": "https://a.example", "content": " x  y " }] })
                            .to_string(),
                    )
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        let f = Folder::new(&[]);
        let base = format!("http://{address}");
        let why = f.call("fetch_url", json!({ "url": base })).await.unwrap_err();
        assert_eq!(why.kind, FailureKind::Refused);
        let mut ctx = f.ctx();
        ctx.hosts = vec![address.to_string()];
        let read = |path: &'static str| {
            let (ctx, base) = (ctx.clone(), base.clone());
            async move { run("fetch_url", &json!({ "url": format!("{base}{path}") }), &ctx).await }
        };
        let home = read("/").await.unwrap();
        assert!(home.untrusted && home.text.contains("Hello from here") && home.summary == "Home");
        assert!(read("/move").await.unwrap().text.contains("{\"a\":1}"));
        let away = read("/away").await.unwrap_err();
        assert!(away.message.contains("leads to another site.") && away.outside == "https://example.com/", "{away:?}");
        assert_eq!(read("/title").await.unwrap().summary.chars().count(), 301);
        assert_eq!(read("/inside").await.unwrap_err().kind, FailureKind::Refused);
        assert!(read("/picture").await.unwrap_err().outside.ends_with("image/png"));
        assert!(read("/nothing").await.unwrap_err().message.contains("404"));
        assert!(read("/long").await.unwrap().text.contains("Go on with start ="));
        assert!(plan("web_search", &json!({ "query": "tea" }), &ctx).is_err());
        ctx.search = Some(Arc::new(Own(ctx.web.clone(), base.clone())));
        assert_eq!(
            plan("web_search", &json!({ "query": "tea" }), &ctx).unwrap().subject.as_deref(),
            Some("search at 127.0.0.1")
        );
        let hits = run("web_search", &json!({ "query": "green tea" }), &ctx).await.unwrap().text;
        assert_eq!(hits, "1. q=green+tea&format=json\n   https://a.example\n   x y\n");
    }

    #[tokio::test]
    async fn a_name_that_leads_inside_is_refused_when_it_is_looked_up() {
        // "localhost.example" style tricks: the name looks public, the address is not.
        let web = Web::new("test/1").unwrap();
        let e = web.guarded.get("http://localhost:9/").send().await.unwrap_err();
        assert!(failed(e).message.contains("not a public address"));
    }
}
