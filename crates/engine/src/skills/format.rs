//! Reads and writes SKILL.md: a head in YAML between two lines of "---", and below it the instructions in Markdown.
//!
//! It knows as much of YAML as such heads use. Files that were made for other programs often have small faults, such as a
//! colon in a text without quotes. Those programs overlook them, so this reader does, too.

/// One entry of the head, with the lines it was read from. What the app does not know stays as it is when the user changes
/// something else.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    /// Empty for blank lines and remarks.
    key: String,
    lines: String,
    value: Value,
}

#[derive(Debug, Clone, PartialEq)]
enum Value {
    Text(String),
    /// What stands indented below a key, or the entries of a list, which have no names.
    Rows(Vec<(String, String)>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    head: Vec<Entry>,
    /// The instructions.
    pub body: String,
}

impl Sheet {
    /// One without a head.
    pub fn of(body: &str) -> Self {
        Self { body: body.into(), ..Default::default() }
    }

    pub fn read(text: &str) -> Result<Self, String> {
        let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        let mut lines = text.split_inclusive('\n');
        if lines.next().is_none_or(|l| l.trim_end() != "---") {
            return Err("It has to begin with a line of ---, and then say its name and what it is for.".into());
        }
        let mut head = Vec::new();
        let ends = |l: &str| matches!(l.trim_end(), "---" | "...");
        loop {
            match lines.next() {
                Some(l) if ends(l) => break,
                Some(l) => head.push(l),
                None => return Err("The line of --- after its name and what it is for is missing.".into()),
            }
        }
        let body = lines.collect::<String>().trim().to_string();
        Ok(Self { head: entries(&head), body })
    }

    /// What stands behind a key. Empty: nothing does.
    pub fn text(&self, key: &str) -> &str {
        match self.head.iter().find(|e| e.key == key).map(|e| &e.value) {
            Some(Value::Text(t)) => t.trim(),
            _ => "",
        }
    }

    /// All of an entry in one line, also when it is a list.
    pub fn line(&self, key: &str) -> String {
        match self.head.iter().find(|e| e.key == key).map(|e| &e.value) {
            Some(Value::Rows(rows)) => {
                let row = |(k, v): &(String, String)| if k.is_empty() { v.clone() } else { format!("{k}: {v}") };
                rows.iter().map(row).collect::<Vec<_>>().join(", ")
            }
            Some(Value::Text(t)) => t.split_whitespace().collect::<Vec<_>>().join(" "),
            None => String::new(),
        }
    }

    /// Whether something is switched on there. YAML has more than one word for that.
    pub fn is_on(&self, key: &str) -> bool {
        ["true", "yes", "on"].contains(&self.text(key).to_ascii_lowercase().as_str())
    }

    /// Writes an entry anew. An empty one goes away.
    pub fn set(&mut self, key: &str, value: &str) {
        self.put(key, value.trim(), &scalar(value.trim()));
    }

    /// The same for something that is on or off. In quotes it would only be a word to other programs.
    pub fn switch(&mut self, key: &str, on: bool) {
        self.put(key, if on { "true" } else { "" }, "true");
    }

    fn put(&mut self, key: &str, value: &str, written: &str) {
        if self.text(key) == value && !value.is_empty() {
            return;
        }
        let at = self.head.iter().position(|e| e.key == key);
        if value.is_empty() {
            self.head.retain(|e| e.key != key);
            return;
        }
        let new = Entry { key: key.into(), lines: format!("{key}: {written}\n"), value: Value::Text(value.into()) };
        match at {
            Some(at) => self.head[at] = new,
            // The name comes first and what it is for right after it, as everybody writes it.
            None if key == "name" => self.head.insert(0, new),
            None => {
                let after_name = self.head.iter().position(|e| e.key == "name").map_or(0, |i| i + 1);
                self.head.insert(if key == "description" { after_name } else { self.head.len() }, new);
            }
        }
    }

    pub fn write(&self) -> String {
        let mut out = String::from("---\n");
        for e in &self.head {
            out.push_str(&e.lines);
            if !e.lines.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str("---\n");
        if !self.body.trim().is_empty() {
            out.push_str(&format!("\n{}\n", self.body.trim()));
        }
        out
    }
}

/// A text as YAML has it. Words that it would take for something else, such as "yes" or "12", need quotes.
fn scalar(text: &str) -> String {
    let word = text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let other = matches!(text, "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "y" | "n");
    if word && !other && text.starts_with(|c: char| c.is_ascii_lowercase()) {
        return text.into();
    }
    // Every text in JSON is one in YAML.
    serde_json::Value::from(text).to_string()
}

fn entries(lines: &[&str]) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let from = at;
        at += 1;
        let Some((key, rest)) = key_of(lines[from]) else {
            out.push(Entry { key: String::new(), lines: lines[from].into(), value: Value::Text(String::new()) });
            continue;
        };
        // What stands further in belongs to it. The entries of a list may also stand at the edge.
        let list = without_remark(rest).is_empty();
        let belongs = |l: &str| {
            l.trim().is_empty() || l.starts_with([' ', '\t']) || (list && (l.starts_with("- ") || l.trim_end() == "-"))
        };
        while at < lines.len() && belongs(lines[at]) {
            at += 1;
        }
        let value = value(rest, &lines[from + 1..at]);
        out.push(Entry { key: key.into(), lines: lines[from..at].concat(), value });
    }
    out
}

/// "name: pdf" is "name" and " pdf".
fn key_of(line: &str) -> Option<(&str, &str)> {
    let (key, rest) = line.split_once(':')?;
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    (!key.is_empty() && !key.starts_with('-') && key.chars().all(plain)).then_some((key, rest))
}

fn value(rest: &str, below: &[&str]) -> Value {
    let rest = rest.trim();
    if let Some(sign @ ('|' | '>')) = rest.chars().next()
        && without_remark(&rest[1..]).chars().all(|c| matches!(c, '+' | '-' | '1'..='9'))
    {
        return Value::Text(block(below, sign == '>'));
    }
    if without_remark(rest).is_empty() {
        return Value::Rows(below.iter().filter_map(|l| row(l)).collect());
    }
    if let Some(list) = without_remark(rest).strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
        let items = list.split(',').map(str::trim).filter(|i| !i.is_empty());
        return Value::Rows(items.map(|i| (String::new(), one(i))).collect());
    }
    let mut whole = rest.to_string();
    for line in below {
        let line = line.trim();
        match line {
            "" => whole.push('\n'),
            _ => {
                if !whole.ends_with('\n') {
                    whole.push(' ');
                }
                whole.push_str(line);
            }
        }
    }
    Value::Text(one(whole.trim_end()))
}

/// "  author: me", or "- one" in a list.
fn row(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if let Some(item) = line.strip_prefix("- ") {
        return Some((String::new(), one(item)));
    }
    key_of(line).map(|(key, rest)| (key.to_string(), one(rest)))
}

/// A text with or without quotes.
fn one(text: &str) -> String {
    let text = text.trim();
    let read = match text.chars().next() {
        Some('"') => double(&text[1..]),
        Some('\'') => single(&text[1..]),
        _ => None,
    };
    match read {
        // Something behind the last quote means that the quotes belong to the words.
        Some((inner, rest)) if without_remark(rest).is_empty() => inner,
        _ => without_remark(text).to_string(),
    }
}

/// Up to the quote that ends it, and what stands behind that.
fn single(text: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let (before, after) = rest.split_once('\'')?;
        out.push_str(before);
        match after.strip_prefix('\'') {
            Some(more) => {
                out.push('\'');
                rest = more;
            }
            None => return Some((out, after)),
        }
    }
}

fn double(text: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut signs = text.char_indices();
    while let Some((at, c)) = signs.next() {
        match c {
            '"' => return Some((out, &text[at + 1..])),
            '\\' => {
                let digits = match signs.next()?.1 {
                    'x' => 2,
                    'u' => 4,
                    'U' => 8,
                    sign => {
                        out.push(match sign {
                            'n' => '\n',
                            't' => '\t',
                            'r' => '\r',
                            other => other,
                        });
                        continue;
                    }
                };
                let code: String = signs.by_ref().take(digits).map(|(_, c)| c).collect();
                out.push(char::from_u32(u32::from_str_radix(&code, 16).ok()?)?);
            }
            c => out.push(c),
        }
    }
    None
}

/// A remark begins with a "#" behind a space.
fn without_remark(text: &str) -> &str {
    let text = text.trim();
    if text.starts_with('#') {
        return "";
    }
    match text.find(" #") {
        Some(at) => text[..at].trim_end(),
        None => text,
    }
}

/// Lines below a "|" or a ">". With ">" single line breaks are only there for the eye.
fn block(lines: &[&str], folded: bool) -> String {
    let edge = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let first = lines.iter().find(|l| !l.trim().is_empty()).map_or(0, |l| edge(l));
    let plain: Vec<&str> = lines.iter().map(|l| l[edge(l).min(first)..].trim_end()).collect();
    let mut out = String::new();
    for (i, line) in plain.iter().enumerate() {
        let goes_on = |l: &str| !l.is_empty() && !l.starts_with(' ');
        match i.checked_sub(1).map(|b| plain[b]) {
            None => {}
            Some(before) if folded && goes_on(before) && goes_on(line) => out.push(' '),
            // The first empty line only ends the paragraph.
            Some(before) if folded && goes_on(before) && line.is_empty() => continue,
            Some(_) => out.push('\n'),
        }
        out.push_str(line);
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(head: &str) -> Sheet {
        Sheet::read(&format!("---\n{head}---\n\n# Do it\n")).unwrap()
    }

    #[test]
    fn heads_as_people_write_them_are_understood() {
        for (head, what_for) in [
            ("description: Fills forms.\n", "Fills forms."),
            (
                "description:   \"With: a colon # and \\\"quotes\\\" \\u00e9\"  # a remark\n",
                "With: a colon # and \"quotes\" é",
            ),
            ("description: 'It''s here'\n", "It's here"),
            // Not right in YAML, and seen all the time.
            ("description: Use this when: the user asks\n", "Use this when: the user asks"),
            ("description: \"PDF\" and \"Word\" files\n", "\"PDF\" and \"Word\" files"),
            ("description: Issue#12 # a remark\n", "Issue#12"),
            ("description: >-\n  One line,\n  and more.\n\n  Then this.\nname: x\n", "One line, and more.\nThen this."),
            ("description: |\n  One line,\n    further in\n  and more.\n", "One line,\n  further in\nand more."),
            ("description: Goes on\n  in the next line.\n", "Goes on in the next line."),
            ("description: \"Goes on\n  in the next line.\"\n", "Goes on in the next line."),
            ("description:\n  - a list\n", ""),
            ("Description: Another key\n", ""),
        ] {
            assert_eq!(read(head).text("description"), what_for, "{head}");
        }
        let all = "\u{feff}---\r\nname: pdf\r\nmetadata:\r\n  author: me\r\n  version: \"1.0\"\r\nallowed-tools: [Read, \"Bash(git:*)\"]\r\n---\r\nRead it.\r\nThen write.\r\n";
        let sheet = Sheet::read(all).unwrap();
        assert_eq!((sheet.text("name"), sheet.body.as_str()), ("pdf", "Read it.\nThen write."));
        assert_eq!(sheet.line("metadata"), "author: me, version: 1.0");
        assert_eq!(sheet.line("allowed-tools"), "Read, Bash(git:*)");
        assert_eq!(read("allowed-tools:\n- Read\n- Write\nname: x\n").line("allowed-tools"), "Read, Write");
        assert_eq!(read("name:\nname2: a\n").text("name"), "");
    }

    #[test]
    fn without_a_head_it_is_no_skill() {
        assert!(Sheet::read("# Do it\n").unwrap_err().contains("begin with a line of ---"));
        assert!(Sheet::read("---\nname: x\n").unwrap_err().contains("is missing"));
        assert!(Sheet::read("").is_err());
        assert_eq!(Sheet::read("---\n---").unwrap(), Sheet::default());
    }

    #[test]
    fn what_the_app_does_not_know_stays_as_it_is() {
        let head = "# Mine\nname: pdf\ndescription: >\n  Old\n  words.\nmodel: opus  # fast\nmetadata:\n  a: 'b'\n\n";
        let mut sheet = read(head);
        // The same words once more are no change, however they were written.
        sheet.set("description", "Old words.");
        assert_eq!(sheet.write(), format!("---\n{head}---\n\n# Do it\n"));
        sheet.set("description", "New: \"words\"\nin two lines");
        sheet.set("name", "pdf-forms");
        sheet.set("license", "MIT");
        sheet.body = "Read it.".into();
        let new = "---\n# Mine\nname: pdf-forms\ndescription: \"New: \\\"words\\\"\\nin two lines\"\nmodel: opus  # fast\nmetadata:\n  a: 'b'\n\nlicense: \"MIT\"\n---\n\nRead it.\n";
        assert_eq!(sheet.write(), new);
        let again = Sheet::read(new).unwrap();
        assert_eq!(again.text("description"), "New: \"words\"\nin two lines");
        sheet.set("license", "");
        assert_eq!(sheet.text("license"), "");
        assert!(!sheet.write().contains("license"));
    }

    #[test]
    fn a_new_one_has_its_name_first_and_words_stay_words() {
        let mut sheet = Sheet { body: "Read it.".into(), ..Default::default() };
        sheet.set("compatibility", "Needs git");
        sheet.set("description", "Reads.");
        sheet.set("name", "yes");
        let text = "---\nname: \"yes\"\ndescription: \"Reads.\"\ncompatibility: \"Needs git\"\n---\n\nRead it.\n";
        assert_eq!(sheet.write(), text);
        for name in ["12", "1e5", "on", "null"] {
            sheet.set("name", name);
            assert!(sheet.write().contains(&format!("name: \"{name}\"\n")), "{name}");
        }
        sheet.set("name", "on-call");
        assert!(sheet.write().contains("name: on-call\n"));
        sheet.switch("quiet", true);
        assert!(sheet.write().contains("\nquiet: true\n") && sheet.is_on("quiet"));
        sheet.switch("quiet", false);
        assert!(!sheet.write().contains("quiet") && !sheet.is_on("quiet"));
        for on in ["true", "\"True\"", "yes", "on  # always"] {
            assert!(read(&format!("quiet: {on}\n")).is_on("quiet"), "{on}");
        }
        assert!(!read("quiet: false\n").is_on("quiet"));
    }
}
