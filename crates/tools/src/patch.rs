//! Changes parts of a text by naming the old words and the new ones.

use serde::Deserialize;
use similar::TextDiff;

#[derive(Debug, Clone, Deserialize)]
pub struct Edit {
    pub old_text: String,
    pub new_text: String,
    #[serde(default)]
    pub replace_all: bool,
}

/// All edits or none. The error tells the model what is really in the file.
pub fn apply(text: &str, edits: &[Edit]) -> Result<String, String> {
    // Models write \n. A file with Windows line ends gets them back at the end; a mixed one is matched as it is.
    let windows = text.contains("\r\n") && text.matches('\n').count() == text.matches("\r\n").count();
    let mut now = if windows { text.replace("\r\n", "\n") } else { text.to_string() };
    for (i, edit) in edits.iter().enumerate() {
        let n = i + 1;
        let (old, new) = if windows {
            (edit.old_text.replace("\r\n", "\n"), edit.new_text.replace("\r\n", "\n"))
        } else {
            (edit.old_text.clone(), edit.new_text.clone())
        };
        if old.is_empty() {
            return Err(format!("Edit {n}: old_text is empty. To write a whole file use write_file."));
        }
        if old == new {
            return Err(format!("Edit {n}: old_text and new_text are the same."));
        }
        let hits = now.matches(&old).count();
        now = match hits {
            1 => now.replacen(&old, &new, 1),
            0 => match loose(&now, &old) {
                Some((start, end)) => format!("{}{new}{}", &now[..start], &now[end..]),
                None => return Err(format!("Edit {n}: old_text is not in the file. {}", nearest(&now, &old))),
            },
            _ if edit.replace_all => now.replace(&old, &new),
            _ => {
                let lines: Vec<String> =
                    now.match_indices(&old).take(5).map(|(at, _)| line_of(&now, at).to_string()).collect();
                return Err(format!(
                    "Edit {n}: old_text appears {hits} times (lines {}). Add the lines around it, or set replace_all.",
                    lines.join(", ")
                ));
            }
        };
    }
    if windows {
        now = now.replace('\n', "\r\n");
    }
    if now == text { Err("The edits change nothing.".into()) } else { Ok(now) }
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

/// The same lines apart from spaces at their ends, if there is exactly one such place.
fn loose(text: &str, old: &str) -> Option<(usize, usize)> {
    let wanted: Vec<&str> = old.trim_end_matches('\n').lines().map(str::trim_end).collect();
    if wanted.iter().all(|l| l.is_empty()) {
        return None;
    }
    let mut lines: Vec<(usize, &str)> = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        lines.push((at, line));
        at += line.len();
    }
    let mut found = None;
    for (i, window) in lines.windows(wanted.len()).enumerate() {
        if window.iter().zip(&wanted).all(|((_, have), want)| have.trim_end() == *want) {
            if found.is_some() {
                return None;
            }
            found = Some(i);
        }
    }
    let first = found?;
    let (last_at, last) = lines[first + wanted.len() - 1];
    // A line end belongs to the match only if the model wrote one.
    let end =
        if old.ends_with('\n') { last_at + last.len() } else { last_at + last.trim_end_matches(['\n', '\r']).len() };
    Some((lines[first].0, end))
}

/// Shows the place the model probably meant.
fn nearest(text: &str, old: &str) -> String {
    let wanted: Vec<&str> = old.lines().map(str::trim).filter(|l| l.len() > 3).collect();
    let lines: Vec<&str> = text.lines().collect();
    let mut best = (0usize, 0usize);
    // A place starts with one of the wanted lines, otherwise the hint begins too early.
    for (i, _) in lines.iter().enumerate().filter(|(_, l)| wanted.contains(&l.trim())) {
        let score = wanted
            .iter()
            .filter(|w| lines[i..(i + wanted.len() + 2).min(lines.len())].iter().any(|l| l.trim() == **w))
            .count();
        if score > best.0 {
            best = (score, i);
        }
    }
    if best.0 == 0 {
        return "Read the file again: it may have changed.".into();
    }
    let from = best.1.saturating_sub(1);
    let to = (best.1 + wanted.len() + 2).min(lines.len()).min(from + 20);
    format!("The nearest place is at line {}:\n{}", best.1 + 1, lines[from..to].join("\n"))
}

/// What changed, as people read it. Very long ones are cut, since nobody reads them in a dialog.
pub fn diff(before: &str, after: &str, name: &str) -> String {
    let whole = TextDiff::configure()
        .timeout(std::time::Duration::from_millis(800))
        .diff_lines(before, after)
        .unified_diff()
        .context_radius(3)
        .header(&format!("a/{name}"), &format!("b/{name}"))
        .to_string();
    crate::middle_cut(&whole, 40_000)
}

pub fn counts(before: &str, after: &str) -> (usize, usize) {
    let diff = TextDiff::configure().timeout(std::time::Duration::from_millis(800)).diff_lines(before, after);
    diff.iter_all_changes().fold((0, 0), |(plus, minus), c| match c.tag() {
        similar::ChangeTag::Insert => (plus + 1, minus),
        similar::ChangeTag::Delete => (plus, minus + 1),
        similar::ChangeTag::Equal => (plus, minus),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(old: &str, new: &str) -> Edit {
        Edit { old_text: old.into(), new_text: new.into(), replace_all: false }
    }

    const TEXT: &str = "fn a() {\n    one();\n}\n\nfn b() {\n    one();\n}\n";

    #[test]
    fn one_exact_place_is_changed() {
        assert_eq!(
            apply(TEXT, &[edit("fn a() {\n    one();", "fn a() {\n    two();")]).unwrap(),
            TEXT.replacen("one", "two", 1)
        );
        let both = Edit { replace_all: true, ..edit("one()", "two()") };
        assert_eq!(apply(TEXT, &[both]).unwrap(), TEXT.replace("one", "two"));
        assert_eq!(
            apply("abc", &[edit("a", "x"), edit("xb", "y")]).unwrap(),
            "yc",
            "each edit sees the ones before it"
        );
    }

    #[test]
    fn mistakes_explain_themselves() {
        let why = apply(TEXT, &[edit("    one();", "x")]).unwrap_err();
        assert!(why.contains("2 times (lines 2, 6)"), "{why}");
        let why = apply(TEXT, &[edit("fn b() {\n    three();", "x")]).unwrap_err();
        assert!(why.contains("line 5") && why.contains("fn b()"), "{why}");
        assert!(apply(TEXT, &[edit("", "x")]).is_err());
        assert!(apply(TEXT, &[edit("nothing like it", "x")]).unwrap_err().contains("Read the file again"));
        assert!(apply(TEXT, &[edit("fn a", "x"), edit("missing thing", "y")]).is_err(), "all or nothing");
    }

    #[test]
    fn line_ends_and_loose_spaces_survive() {
        let windows = "a\r\nb\r\nc\r\n";
        assert_eq!(apply(windows, &[edit("a\nb", "a\nx\nb")]).unwrap(), "a\r\nx\r\nb\r\nc\r\n");
        assert_eq!(apply("a  \nb\t\nc\n", &[edit("a\nb\n", "z\n")]).unwrap(), "z\nc\n");
        assert_eq!(apply("a  \nb\nc", &[edit("a\nb", "z")]).unwrap(), "z\nc");
        assert_eq!(apply("x\r\ny\n", &[edit("y", "z")]).unwrap(), "x\r\nz\n", "a mixed file keeps its mix");
    }

    #[test]
    fn a_diff_is_readable() {
        let d = diff("a\nb\nc\n", "a\nx\nc\n", "f.txt");
        assert!(d.contains("--- a/f.txt") && d.contains("-b") && d.contains("+x"), "{d}");
        assert_eq!(counts("a\nb\nc\n", "a\nx\ny\nc\n"), (2, 1));
    }
}
