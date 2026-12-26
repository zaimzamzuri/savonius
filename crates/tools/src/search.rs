//! Walks through a project: lists, finds and searches, without what nobody wants to see.

use crate::path::{Workspace, may_hold_secrets};
use crate::{Failure, Result};
use globset::{Glob, GlobBuilder, GlobMatcher};
use ignore::WalkBuilder;
use regex::RegexBuilder;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tokio_util::sync::CancellationToken;

/// Folders with other people's code or build results, for projects without a .gitignore.
const SKIP: [&str; 10] =
    [".git", "node_modules", "__pycache__", ".venv", ".next", ".turbo", ".gradle", ".svn", ".hg", ".DS_Store"];
const MAX_FILE: u64 = 4 * 1024 * 1024;
/// Files that are there only while a program works on another one: the mark of Office or LibreOffice for a document that is
/// open, what an editor has not saved yet, and downloads that are not through.
const MARKS: [&str; 2] = ["~$", ".~lock."];
const UNFINISHED: [&str; 5] = [".tmp", ".swp", ".swo", ".crdownload", ".part"];

pub struct Found {
    pub path: PathBuf,
    pub is_dir: bool,
    /// It only points to something else, perhaps outside the project. Nobody who reads many files follows it.
    pub is_link: bool,
    pub size: u64,
    pub written: Option<SystemTime>,
    pub created: Option<SystemTime>,
}

pub fn walk(start: &Path, depth: Option<usize>, cancel: &CancellationToken) -> impl Iterator<Item = Found> {
    let cancel = cancel.clone();
    let top = start.to_path_buf();
    WalkBuilder::new(start)
        .hidden(false)
        .require_git(false)
        .follow_links(false)
        .max_depth(depth)
        .sort_by_file_path(|a, b| a.cmp(b))
        .filter_entry(|e| !e.file_name().to_str().is_some_and(|n| SKIP.contains(&n)))
        .build()
        .take_while(move |_| !cancel.is_cancelled())
        .filter_map(std::result::Result::ok)
        .filter(move |e| e.path() != top)
        .map(|e| {
            let kind = e.file_type();
            let is_link = kind.is_some_and(|k| k.is_symlink());
            let about = e.metadata().ok();
            let written = about.as_ref().and_then(|m| m.modified().ok());
            // Not every file system knows when a file was made.
            let created = about.as_ref().and_then(|m| m.created().ok()).or(written);
            let size = about.map_or(0, |m| m.len());
            Found { is_dir: kind.is_some_and(|k| k.is_dir()), is_link, size, written, created, path: e.into_path() }
        })
}

/// Size and time of files, by their path in the project.
pub type Files = std::collections::BTreeMap<String, (u64, i64)>;

fn passes_by(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    MARKS.iter().any(|m| name.starts_with(m)) || UNFINISHED.iter().any(|u| name.ends_with(u))
}

/// How the files that fit a pattern are now. An empty pattern fits all of them. None: there are more than `most`. Files that
/// only pass by are left out.
pub fn state(w: &Workspace, pattern: &str, most: usize, cancel: &CancellationToken) -> Result<Option<Files>> {
    let glob = if pattern.trim().is_empty() { None } else { Some(matcher(pattern)?) };
    let mut out = Files::new();
    for f in walk(w.root(), None, cancel).filter(|f| !f.is_dir && !f.is_link && !passes_by(&f.path)) {
        let shown = w.show(&f.path);
        if glob.as_ref().is_none_or(|g| g.is_match(&shown)) {
            if out.len() == most {
                return Ok(None);
            }
            let at = f.written.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
            out.insert(shown, (f.size, at.map_or(0, |t| t.as_millis() as i64)));
        }
    }
    Ok(Some(out))
}

/// Whether a pattern can be read at all.
pub fn check(pattern: &str) -> Result<()> {
    if pattern.trim().is_empty() { Ok(()) } else { matcher(pattern).map(|_| ()) }
}

pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.1} KB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// "*.rs" means any folder, "src/*.rs" means exactly there.
fn matcher(pattern: &str) -> Result<GlobMatcher> {
    let pattern = pattern.trim().replace('\\', "/");
    let bad = |e: globset::Error| Failure::invalid(format!("\"{pattern}\" is not a pattern: {e}"));
    let whole =
        if pattern.contains('/') { pattern.trim_start_matches('/').to_string() } else { format!("**/{pattern}") };
    // Neither of these two tells "A.txt" and "a.txt" apart.
    let either = cfg!(any(windows, target_os = "macos"));
    let glob: Glob = GlobBuilder::new(&whole).case_insensitive(either).literal_separator(true).build().map_err(bad)?;
    Ok(glob.compile_matcher())
}

pub fn list(w: &Workspace, start: &Path, depth: usize, cancel: &CancellationToken) -> (String, usize) {
    const MOST: usize = 600;
    let mut out = String::new();
    let mut n = 0;
    for f in walk(start, Some(depth), cancel) {
        n += 1;
        if n <= MOST {
            out.push_str(&w.show(&f.path));
            out.push_str(&match (f.is_dir, f.is_link) {
                (true, _) => "/\n".to_string(),
                (_, true) => "  (a link)\n".to_string(),
                _ => format!("  {}\n", size(f.size)),
            });
        }
    }
    if n > MOST {
        out.push_str(&format!("… and {} more. Look into a single folder to see them.\n", n - MOST));
    }
    (if out.is_empty() { "The folder is empty.\n".into() } else { out }, n)
}

pub fn find(w: &Workspace, start: &Path, pattern: &str, cancel: &CancellationToken) -> Result<(String, usize)> {
    const MOST: usize = 300;
    let wild = pattern.contains(['*', '?', '[', '{']);
    let glob = if wild { Some(matcher(pattern)?) } else { None };
    let part = pattern.trim().replace('\\', "/").to_lowercase();
    let mut out = String::new();
    let mut n = 0;
    for f in walk(start, None, cancel) {
        let shown = w.show(&f.path);
        let fits = match &glob {
            Some(g) => !f.is_dir && g.is_match(&shown),
            None => shown.to_lowercase().contains(&part),
        };
        if fits {
            n += 1;
            if n <= MOST {
                out.push_str(&shown);
                out.push_str(if f.is_dir { "/\n" } else { "\n" });
            }
        }
    }
    if n > MOST {
        out.push_str(&format!("… and {} more.\n", n - MOST));
    }
    Ok((if out.is_empty() { format!("No file fits \"{pattern}\".") } else { out }, n))
}

pub struct Query<'a> {
    pub text: &'a str,
    pub regex: bool,
    pub ignore_case: bool,
    pub files: Option<&'a str>,
    pub context: usize,
    pub most: usize,
}

pub fn search(w: &Workspace, start: &Path, q: &Query, cancel: &CancellationToken) -> Result<(String, usize)> {
    let pattern = if q.regex { q.text.to_string() } else { regex::escape(q.text) };
    let regex = RegexBuilder::new(&pattern)
        .case_insensitive(q.ignore_case)
        .size_limit(4 << 20)
        .build()
        .map_err(|e| Failure::invalid(format!("The regular expression cannot be read: {e}")))?;
    let files = q.files.map(matcher).transpose()?;
    let mut out = String::new();
    let (mut hits, mut places, mut secret) = (0usize, 0usize, 0usize);
    let single = start.is_file().then(|| Found {
        path: start.to_path_buf(),
        is_dir: false,
        is_link: false,
        size: 0,
        written: None,
        created: None,
    });
    let all: Box<dyn Iterator<Item = Found>> = match single {
        Some(f) => Box::new(std::iter::once(f)),
        None => Box::new(walk(start, None, cancel)),
    };
    for f in all.filter(|f| !f.is_dir && !f.is_link && f.size <= MAX_FILE) {
        let shown = w.show(&f.path);
        if files.as_ref().is_some_and(|g| !g.is_match(&shown)) {
            continue;
        }
        if may_hold_secrets(&f.path) {
            secret += 1;
            continue;
        }
        let Ok(bytes) = std::fs::read(&f.path) else { continue };
        if bytes.iter().take(8_000).any(|b| *b == 0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let mut shown_to = 0;
        let mut any = false;
        for (i, line) in lines.iter().enumerate() {
            if !regex.is_match(line) {
                continue;
            }
            hits += 1;
            any = true;
            if hits > q.most {
                continue;
            }
            let from = i.saturating_sub(q.context).max(shown_to);
            let to = (i + q.context + 1).min(lines.len());
            for (k, l) in lines.iter().enumerate().take(to).skip(from) {
                let mark = if k == i || (q.context > 0 && regex.is_match(l)) { ':' } else { '-' };
                let l: String = l.chars().take(300).collect();
                out.push_str(&format!("{shown}{mark}{}{mark} {l}\n", k + 1));
            }
            shown_to = to;
        }
        places += any as usize;
    }
    if hits == 0 {
        out = format!("\"{}\" was not found.\n", q.text);
    } else if hits > q.most {
        out.push_str(&format!(
            "… {} more hits, {hits} in {places} files. Search for something more exact to see the rest.\n",
            hits - q.most
        ));
    }
    if secret > 0 {
        out.push_str(&format!("({secret} files that may hold passwords were left out.)\n"));
    }
    Ok((out, hits))
}
