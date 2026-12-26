//! Models on Hugging Face, where their makers publish them. Only its public pages are read, without an account. What a page
//! says about a model comes from whoever put it there: it is shown, never believed.

use crate::fetch::{Fetch, Piece};
use crate::gguf::split_name;
use regex::Regex;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

const HOME: &str = "https://huggingface.co";
const MOST_FOUND: usize = 40;

#[derive(Clone)]
pub struct HuggingFace {
    fetch: Fetch,
    home: String,
}

/// One line of a search.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Found {
    pub repo: String,
    pub licence: String,
    /// Its owner wants people to sign in first, so the app cannot bring it.
    pub gated: bool,
    pub downloads: u64,
    pub likes: u64,
    /// As the page writes it, like "2026-12-13T11:34:12.000Z".
    pub updated: String,
    pub architecture: String,
    pub context: u64,
    pub pictures: bool,
    pub tools: bool,
}

/// Everything about one model that is needed to choose a file.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Repo {
    #[serde(flatten)]
    pub about: Found,
    /// The exact state of the page, so that all files belong together.
    pub revision: String,
    pub page: String,
    pub variants: Vec<Variant>,
    pub eyes: Vec<Extra>,
    pub helpers: Vec<Extra>,
}

/// The same model, rounded in another way. The smaller, the more is lost.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Variant {
    /// As in "Q4_K_M".
    pub label: String,
    pub size: u64,
    pub files: Vec<Remote>,
}

/// A file that helps a model: one to see pictures, or one to be faster.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Extra {
    pub label: String,
    pub file: Remote,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remote {
    /// Below the folder of the model. Checked: it cannot lead anywhere else.
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// "maker/model", with letters that are harmless in a folder and in an address.
pub fn is_repo(text: &str) -> bool {
    text.split_once('/').is_some_and(|(maker, model)| is_name(maker) && is_name(model))
}

fn is_name(text: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+');
    // Windows drops a dot at the end and keeps some names for itself.
    let first = text.split('.').next().unwrap_or_default().to_ascii_lowercase();
    let own = ["con", "nul", "aux", "prn"].contains(&first.as_str())
        || (first.len() == 4
            && (first.starts_with("com") || first.starts_with("lpt"))
            && first.ends_with(|c: char| c.is_ascii_digit()));
    (1..=160).contains(&text.len()) && text.bytes().all(plain) && !text.starts_with('.') && !text.ends_with('.') && !own
}

/// A path such as "Q8_0/model.gguf" that stays below its folder.
pub fn is_path(text: &str) -> bool {
    text.split('/').count() <= 4 && text.split('/').all(is_name)
}

static LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[-._]((?:UD-)?(?:I?Q\d(?:_[0-9A-Z]+)*|TQ\d(?:_\d)?|BF16|F16|F32|MXFP\d|NVFP\d))$")
        .expect("a fixed pattern")
});

/// How a file was rounded, as its name says: "Q4_K_M" of "Model-Q4_K_M.gguf".
pub fn label(stem: &str) -> Option<&str> {
    LABEL.captures(stem).and_then(|c| c.get(1)).map(|m| m.as_str())
}

/// What a file is for, as its name says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Use {
    Model,
    Eyes,
    Helper,
    None,
}

/// Helpers that guess several words in one go. llama.cpp starts all of them as "draft-dflash".
const BLOCKS: [&str; 4] = ["dflash", "dflash2", "dspark", "lilicorr"];

/// Is it one of the words of this name? "Big-27B-dspark-Q4_1.gguf" has "dspark".
fn has(name: &str, word: &str) -> bool {
    name.split(['-', '_', '.']).any(|w| w == word)
}

pub(crate) fn guesses_blocks(name: &str) -> bool {
    BLOCKS.iter().any(|word| has(name, word))
}

/// Some makers put the kind in front of the name of the model, others behind it. "mtp" behind it means something else: such a
/// model guesses ahead by itself.
pub(crate) fn use_of(name: &str) -> Use {
    let name = name.to_ascii_lowercase();
    if name.starts_with("mmproj") || has(&name, "mmproj") {
        Use::Eyes
    } else if ["mtp-", "draft-"].iter().any(|p| name.starts_with(p)) || has(&name, "eagle3") || guesses_blocks(&name) {
        Use::Helper
    } else if ["imatrix", "ggml-vocab", "lora-"].iter().any(|p| name.starts_with(p)) {
        Use::None
    } else {
        Use::Model
    }
}

impl HuggingFace {
    pub fn new(fetch: Fetch) -> Self {
        Self { fetch, home: HOME.into() }
    }
    /// Another place with the same pages. For tests.
    #[doc(hidden)]
    pub fn at(fetch: Fetch, home: &str) -> Self {
        Self { fetch, home: home.trim_end_matches('/').into() }
    }

    /// Without words: what many people look at right now.
    pub async fn search(&self, words: &str, cancel: &CancellationToken) -> Result<Vec<Found>> {
        let words = words.trim();
        let mut url = self.url(&["api", "models"])?;
        {
            let mut ask = url.query_pairs_mut();
            ask.append_pair("filter", "gguf").append_pair("limit", &MOST_FOUND.to_string());
            ask.append_pair("sort", if words.is_empty() { "trendingScore" } else { "downloads" })
                .append_pair("direction", "-1");
            if !words.is_empty() {
                ask.append_pair("search", words);
            }
            for more in ["gguf", "downloads", "likes", "gated", "tags", "pipeline_tag", "lastModified", "cardData"] {
                ask.append_pair("expand[]", more);
            }
        }
        let answer = self.fetch.json(url.as_str(), cancel).await?;
        let list =
            answer.as_array().ok_or_else(|| Failure::failed("Hugging Face answered something else than a list."))?;
        Ok(list.iter().map(found).filter(|f| is_repo(&f.repo)).take(MOST_FOUND).collect())
    }

    pub async fn look(&self, repo: &str, cancel: &CancellationToken) -> Result<Repo> {
        let (maker, model) = parts(repo)?;
        let about = self.fetch.json(self.url(&["api", "models", maker, model])?.as_str(), cancel).await?;
        let revision = about["sha"].as_str().filter(|s| s.len() >= 7 && s.bytes().all(|b| b.is_ascii_hexdigit()));
        let revision =
            revision.ok_or_else(|| Failure::failed("Hugging Face does not say which state of the model this is."))?;
        let mut url = self.url(&["api", "models", maker, model, "tree", revision])?;
        url.set_query(Some("recursive=true"));
        let files = self.fetch.json(url.as_str(), cancel).await?;
        let files: Vec<Remote> = files.as_array().map(|l| l.iter().filter_map(remote).collect()).unwrap_or_default();
        let mut out = Repo {
            about: Found { repo: repo.to_string(), ..found(&about) },
            revision: revision.to_string(),
            page: format!("{}/{repo}", self.home),
            ..sorted(files)
        };
        if out.variants.is_empty() {
            return Err(Failure::new(
                FailureKind::NotFound,
                format!("{repo} has no files for llama.cpp. Look for the same name with GGUF at its end."),
            ));
        }
        out.about.pictures |= !out.eyes.is_empty();
        Ok(out)
    }

    /// Where a file of a model is brought from. The address names the state of the page, so the file is always the same one.
    pub fn piece(&self, repo: &str, revision: &str, file: &Remote) -> Result<Piece> {
        let (maker, model) = parts(repo)?;
        if !is_path(&file.path) || !is_name(revision) {
            return Err(Failure::refused("The name of this file could lead out of the folder for models."));
        }
        let mut steps = vec![maker, model, "resolve", revision];
        steps.extend(file.path.split('/'));
        Ok(Piece { address: self.url(&steps)?.into(), size: file.size, sha256: file.sha256.clone() })
    }

    fn url(&self, steps: &[&str]) -> Result<Url> {
        let mut url = Url::parse(&self.home).map_err(|e| Failure::failed(e.to_string()))?;
        url.path_segments_mut().map_err(|()| Failure::failed("This is not an address."))?.extend(steps);
        Ok(url)
    }
}

fn parts(repo: &str) -> Result<(&str, &str)> {
    repo.split_once('/')
        .filter(|_| is_repo(repo))
        .ok_or_else(|| Failure::invalid("A model on Hugging Face has a name like ggml-org/gpt-oss-20b-GGUF."))
}

fn found(v: &Value) -> Found {
    let text = |v: &Value| v.as_str().unwrap_or_default().chars().take(120).collect::<String>();
    let tag = |start: &str| {
        let tags = v["tags"].as_array();
        tags.and_then(|t| t.iter().find_map(|t| t.as_str()?.strip_prefix(start))).unwrap_or_default().to_string()
    };
    let licence = match text(&v["cardData"]["license"]) {
        own if !own.is_empty() && own != "other" => own,
        _ => match text(&v["cardData"]["license_name"]) {
            named if !named.is_empty() => named,
            _ => tag("license:"),
        },
    };
    let template = v["gguf"]["chat_template"].as_str().unwrap_or_default();
    Found {
        repo: text(&v["id"]),
        licence,
        // "auto" or "manual", or false.
        gated: v["gated"].is_string() || v["gated"] == true || v["private"] == true || v["disabled"] == true,
        downloads: v["downloads"].as_u64().unwrap_or(0),
        likes: v["likes"].as_u64().unwrap_or(0),
        updated: text(&v["lastModified"]),
        architecture: text(&v["gguf"]["architecture"]),
        context: v["gguf"]["context_length"].as_u64().unwrap_or(0),
        pictures: v["pipeline_tag"].as_str().is_some_and(|t| t.contains("image-text") || t == "any-to-any"),
        tools: template.contains("tools"),
    }
}

/// Only files whose sum is known: without it nobody could tell whether they arrived whole.
fn remote(v: &Value) -> Option<Remote> {
    let path = v["path"].as_str().filter(|p| p.to_ascii_lowercase().ends_with(".gguf") && is_path(p))?;
    let sha256 = v["lfs"]["oid"].as_str().map(|s| s.trim_start_matches("sha256:"))?;
    let right = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
    let size = v["size"].as_u64().filter(|n| *n > 0)?;
    right.then(|| Remote { path: path.into(), size, sha256: sha256.to_ascii_lowercase() })
}

/// Puts the files of a page into groups: each way the model was rounded, and the files that help it.
fn sorted(files: Vec<Remote>) -> Repo {
    let mut out = Repo::default();
    // Name of the group, then number and count of each of its files.
    let mut groups: BTreeMap<String, Vec<(u32, u32, Remote)>> = BTreeMap::new();
    for file in files {
        let (folder, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
        let (stem, number, count) = split_name(name).unwrap_or((name.trim_end_matches(".gguf"), 1, 1));
        let own = label(stem).unwrap_or_default().to_string();
        match use_of(name) {
            Use::Model => {
                let group = format!("{folder}/{stem}");
                groups.entry(group).or_default().push((number, count, file));
            }
            Use::Eyes => out.eyes.push(Extra { label: own, file }),
            Use::Helper => out.helpers.push(Extra { label: own, file }),
            Use::None => {}
        }
    }
    for (group, mut files) in groups {
        files.sort_by_key(|(number, ..)| *number);
        let whole = files
            .iter()
            .enumerate()
            .all(|(n, (number, count, _))| *number == n as u32 + 1 && *count as usize == files.len());
        if !whole {
            continue;
        }
        let stem = group.rsplit('/').next().unwrap_or_default();
        let files: Vec<Remote> = files.into_iter().map(|(.., file)| file).collect();
        let label = label(stem).unwrap_or(stem).to_string();
        out.variants.push(Variant { label, size: files.iter().map(|f| f.size).sum(), files });
    }
    // Some pages offer the same files under two names. The longer one says more.
    let sums = |v: &Variant| v.files.iter().map(|f| f.sha256.clone()).collect::<Vec<_>>();
    out.variants.sort_by(|a, b| (a.size, sums(a), b.label.len()).cmp(&(b.size, sums(b), a.label.len())));
    out.variants.dedup_by(|later, first| sums(later) == sums(first));
    out.eyes.sort_by_key(|e| e.file.size);
    out.helpers.sort_by_key(|e| e.file.size);
    out
}

/// What is taken when the user does not choose: rounded to about four bits, where little is lost and much is saved.
pub fn usual(variants: &[Variant]) -> Option<&Variant> {
    const ORDER: [&str; 10] =
        ["Q4_K_M", "MXFP4", "NVFP4", "Q4_K_S", "Q4_0", "UD-Q4_K_XL", "Q5_K_M", "IQ4_XS", "Q6_K", "Q8_0"];
    ORDER.iter().find_map(|l| variants.iter().find(|v| v.label.eq_ignore_ascii_case(l))).or(variants.first())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(path: &str, size: u64, sum: &str) -> Value {
        json!({ "type": "file", "path": path, "size": size, "lfs": { "oid": sum.repeat(64), "size": size } })
    }

    fn page() -> Value {
        json!([
            { "type": "file", "path": "README.md", "size": 900 },
            file("Big-Q4_K-00001-of-00002.gguf", 10, "a"),
            file("Big-Q4_K-00002-of-00002.gguf", 990, "b"),
            file("Big-Q4_K_M-00001-of-00002.gguf", 10, "a"),
            file("Big-Q4_K_M-00002-of-00002.gguf", 990, "b"),
            file("Big-Q8_0-00001-of-00003.gguf", 10, "c"),
            file("Q2/Big-IQ2_XS.gguf", 500, "d"),
            file("mmproj-Big-BF16.gguf", 90, "e"),
            file("mmproj-Big-Q8_0.gguf", 60, "f"),
            file("mtp-Big-Q4_0.gguf", 20, "1"),
            file("Big-dspark-Q4_1.gguf", 30, "4"),
            file("imatrix-Big.gguf", 5, "2"),
            file("../../evil.gguf", 5, "3"),
            file("without a sum.gguf", 5, ""),
        ])
    }

    #[test]
    fn files_are_put_into_groups() {
        let files: Vec<Remote> = page().as_array().unwrap().iter().filter_map(remote).collect();
        let repo = sorted(files);
        let labels: Vec<_> = repo.variants.iter().map(|v| (v.label.as_str(), v.size, v.files.len())).collect();
        assert_eq!(
            labels,
            [("IQ2_XS", 500, 1), ("Q4_K_M", 1_000, 2)],
            "one of two names, and nothing that is not whole"
        );
        assert_eq!(repo.eyes.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(), ["Q8_0", "BF16"]);
        assert_eq!(repo.helpers.len(), 2, "a helper is no small variant of the model");
        assert_eq!(usual(&repo.variants).unwrap().label, "Q4_K_M");
    }

    #[test]
    fn how_a_file_was_rounded() {
        for (stem, expected) in [
            ("Qwen4-35B-A3B-Q4_K_M", Some("Q4_K_M")),
            ("gpt-oss-20b-MXFP4", Some("MXFP4")),
            ("gemma-4-E4B-it-BF16", Some("BF16")),
            ("Model-UD-Q4_K_XL", Some("UD-Q4_K_XL")),
            ("model.i1-IQ3_M", Some("IQ3_M")),
            ("Qwen3.5-9B", None),
        ] {
            assert_eq!(label(stem), expected, "{stem}");
        }
    }

    #[test]
    fn names_that_could_lead_elsewhere_are_refused() {
        for good in ["ggml-org/gpt-oss-20b-GGUF", "a/b.c_d"] {
            assert!(is_repo(good), "{good}");
        }
        for bad in
            ["", "a", "a/b/c", "../x", "a/..", "a/b c", "a/b\\c", "a/con", "a/nul.gguf", "a/COM1", "a/b.", "a/%2e%2e"]
        {
            assert!(!is_repo(bad), "{bad}");
        }
        assert!(is_path("Q8_0/model.gguf"));
        assert!(!is_path("a/../b.gguf") && !is_path("/a.gguf") && !is_path("C:/a.gguf"));
    }

    #[tokio::test]
    async fn a_search_and_a_look() {
        use axum::extract::Query;
        use axum::routing::get;
        use std::collections::HashMap;
        let one = || {
            json!({
                "id": "maker/Big-GGUF", "sha": "3491e7cd686ae33d", "gated": "manual", "downloads": 12, "likes": 3,
                "lastModified": "2026-12-13T11:34:12.000Z", "tags": ["gguf", "license:apache-2.0"], "pipeline_tag": "image-text-to-text",
                "gguf": { "architecture": "qwen4exp", "context_length": 1048576, "chat_template": "{{ tools }}" }
            })
        };
        let app = axum::Router::new()
            .route(
                "/api/models",
                get(async move |Query(q): Query<HashMap<String, String>>| {
                    assert_eq!((q["search"].as_str(), q["filter"].as_str()), ("big & small", "gguf"));
                    axum::Json(json!([one(), { "id": "../evil" }]))
                }),
            )
            .route("/api/models/maker/Big-GGUF", get(async move || axum::Json(one())))
            .route("/api/models/maker/Big-GGUF/tree/3491e7cd686ae33d", get(async || axum::Json(page())));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let home = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let place = HuggingFace::at(Fetch::new("test").unwrap(), &home);
        let cancel = CancellationToken::new();
        let list = place.search(" big & small ", &cancel).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].licence.as_str(), list[0].gated, list[0].context), ("apache-2.0", true, 1_048_576));
        assert!(list[0].tools && list[0].pictures);

        let repo = place.look("maker/Big-GGUF", &cancel).await.unwrap();
        assert_eq!((repo.revision.as_str(), repo.variants.len()), ("3491e7cd686ae33d", 2));
        let piece = place.piece("maker/Big-GGUF", &repo.revision, &repo.variants[0].files[0]).unwrap();
        assert_eq!(piece.address, format!("{home}/maker/Big-GGUF/resolve/3491e7cd686ae33d/Q2/Big-IQ2_XS.gguf"));
        assert_eq!(place.look("maker/Other", &cancel).await.unwrap_err().kind, FailureKind::NotFound);
        assert_eq!(place.look("nonsense", &cancel).await.unwrap_err().kind, FailureKind::Invalid);
    }
}
