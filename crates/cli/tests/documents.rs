//! The documents are read by people who trust them, so a machine checks what a machine can check.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// All pages, without the plan that may lie beside them.
fn pages() -> Vec<(PathBuf, String)> {
    let mut all = vec![];
    for folder in ["", "docs", "docs/decisions"] {
        for entry in std::fs::read_dir(root().join(folder)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "md") && !path.ends_with("PRD.md") {
                all.push((path.clone(), std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    assert!(all.len() > 20, "only {} pages found", all.len());
    all
}

/// The name GitHub gives to a heading in an address.
fn anchor(heading: &str) -> String {
    heading
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

#[test]
fn every_link_leads_somewhere() {
    let mut broken = vec![];
    for (path, text) in pages() {
        let links = text.match_indices("](").map(|(at, _)| text[at + 2..].split(')').next().unwrap());
        let pictures = ["src=\"", "srcset=\"", "href=\""]
            .into_iter()
            .flat_map(|mark| text.match_indices(mark).map(move |(at, _)| (mark, at)).collect::<Vec<_>>());
        let pictures = pictures.map(|(mark, at)| text[at + mark.len()..].split('"').next().unwrap());
        for link in links.chain(pictures).filter(|l| !l.contains("://") && !l.starts_with("mailto:")) {
            let (file, part) = link.split_once('#').unwrap_or((link, ""));
            let to = if file.is_empty() { path.clone() } else { path.parent().unwrap().join(file) };
            let there = to.exists()
                && (part.is_empty()
                    || std::fs::read_to_string(&to)
                        .unwrap_or_default()
                        .lines()
                        .any(|l| l.starts_with('#') && anchor(l.trim_start_matches('#')) == part));
            if !there {
                broken.push(format!("{}: {link}", path.file_name().unwrap().display()));
            }
        }
    }
    assert!(broken.is_empty(), "{broken:#?}");
}

#[test]
fn every_command_in_the_documents_exists() {
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_cli")).arg("help").output().unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    let slug = domain::brand::brand().slug.as_str();
    let mut seen = 0;
    for (path, text) in pages() {
        for (at, _) in text.match_indices(&format!("{slug} ")) {
            // Only what stands at the start of a line or in code: "`name word" or "\nname word".
            let before = text[..at].chars().next_back();
            if !matches!(before, Some('`' | '\n')) {
                continue;
            }
            let word: String = text[at + slug.len() + 1..].chars().take_while(|c| c.is_ascii_lowercase()).collect();
            seen += 1;
            assert!(
                help.lines().any(|l| l.split_whitespace().any(|w| w == word)),
                "{}: \"{slug} {word}\" is no command\n{help}",
                path.file_name().unwrap().display()
            );
        }
    }
    assert!(seen > 3, "only {seen} commands found");
}
