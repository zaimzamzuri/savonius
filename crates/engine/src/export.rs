//! Every chat in a form that needs no app: a zip file with one text file for each chat, and its files beside it.

use crate::chats::{Conversation, KEPT};
use crate::desk::Desk;
use crate::skills::CALLED;
use domain::chat::Part;
use domain::clock::local_fields;
use std::collections::HashSet;
use std::sync::Arc;
use store::{Error, Result};

/// Writes a zip file piece by piece. Nothing in it is made smaller, which keeps this short and lets every system open it.
#[derive(Default)]
pub(crate) struct Zip {
    size: u64,
    list: Vec<u8>,
    count: u32,
}

const fn table() -> [u32; 256] {
    let mut out = [0; 256];
    let mut n = 0;
    while n < 256 {
        let (mut value, mut bit) = (n as u32, 0);
        while bit < 8 {
            value = if value & 1 == 1 { 0xedb8_8320 ^ (value >> 1) } else { value >> 1 };
            bit += 1;
        }
        out[n] = value;
        n += 1;
    }
    out
}
const TABLE: [u32; 256] = table();

fn checksum(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |sum, b| TABLE[((sum ^ u32::from(*b)) & 0xff) as usize] ^ (sum >> 8))
}

/// Numbers with their number of bytes, the small end first.
fn fields(all: &[(u64, usize)]) -> Vec<u8> {
    all.iter().flat_map(|(value, bytes)| value.to_le_bytes().into_iter().take(*bytes)).collect()
}

impl Zip {
    pub(crate) fn add(&mut self, name: &str, at: i64, content: &[u8]) -> Result<Vec<u8>> {
        let end = self.size + (content.len() + name.len() + 30) as u64;
        if self.count >= 65_000 || end > 0xf000_0000 || name.len() > 60_000 {
            return Err(Error::other("There is more than fits into one file. Make a backup instead: it has no limit."));
        }
        let [year, month, day, hour, minute, second] = local_fields(at).map(|v| v.max(0) as u64);
        let time = (hour << 11) | (minute << 5) | (second / 2);
        let date = (year.saturating_sub(1980).min(127) << 9) | (month << 5) | day;
        let size = content.len() as u64;
        // Bit 11: names are in UTF-8. Method 0: as it is.
        let about = fields(&[
            (20, 2),
            (1 << 11, 2),
            (0, 2),
            (time, 2),
            (date, 2),
            (checksum(content).into(), 4),
            (size, 4),
            (size, 4),
            (name.len() as u64, 2),
            (0, 2),
        ]);
        let mut out = fields(&[(0x0403_4b50, 4)]);
        out.extend(&about);
        out.extend(name.as_bytes());
        out.extend(content);
        self.list.extend(fields(&[(0x0201_4b50, 4), (20, 2)]));
        self.list.extend(&about);
        self.list.extend(fields(&[(0, 2), (0, 2), (0, 2), (0, 4), (self.size, 4)]));
        self.list.extend(name.as_bytes());
        self.size = end;
        self.count += 1;
        Ok(out)
    }

    pub(crate) fn end(&mut self) -> Vec<u8> {
        let count = u64::from(self.count);
        let mut out = std::mem::take(&mut self.list);
        let list = out.len() as u64;
        let last = [(0x0605_4b50, 4), (0, 2), (0, 2), (count, 2), (count, 2), (list, 4), (self.size, 4), (0, 2)];
        out.extend(fields(&last));
        out
    }
}

/// A title as the name of a file.
fn plain(title: &str) -> String {
    let words = title.replace(|c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c), " ");
    let short: String = words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    let short = short.trim_matches(['.', ' ']);
    if short.is_empty() { "Chat".into() } else { short.into() }
}

/// The pieces of the file, one chat at a time.
pub struct Chats {
    desk: Arc<Desk>,
    left: std::vec::IntoIter<Conversation>,
    zip: Zip,
    names: HashSet<String>,
    done: bool,
}

impl Chats {
    pub fn new(desk: Arc<Desk>) -> Result<Self> {
        let mut all = desk.chats.list(None, false, None, usize::MAX >> 1)?;
        all.extend(desk.chats.list(None, true, None, usize::MAX >> 1)?);
        all.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
        all.dedup_by(|a, b| a.id == b.id);
        Ok(Self { desk, left: all.into_iter(), zip: Zip::default(), names: HashSet::new(), done: false })
    }

    /// Windows sees no difference between large and small letters.
    fn name(&mut self, folder: &str, wanted: &str) -> String {
        let (stem, end) = match wanted.rsplit_once('.') {
            Some((stem, end)) if !stem.is_empty() && end.len() <= 8 => (stem, format!(".{end}")),
            _ => (wanted, String::new()),
        };
        let name = |n: u32| if n == 1 { format!("{folder}{stem}{end}") } else { format!("{folder}{stem} ({n}){end}") };
        let free = (1..).map(name).find(|n| !self.names.contains(&n.to_lowercase())).unwrap_or_default();
        self.names.insert(free.to_lowercase());
        free
    }

    fn chat(&mut self, c: &Conversation) -> Result<Vec<u8>> {
        let [year, month, day, ..] = local_fields(c.created_at);
        let wanted = format!("{year:04}-{month:02}-{day:02} {}.md", plain(&c.title));
        let name = self.name("", &wanted);
        let mut out = self.zip.add(&name, c.updated_at, self.desk.chats.as_markdown(&c.id)?.as_bytes())?;
        let folder = format!("{}/", name.trim_end_matches(".md"));
        for m in self.desk.chats.messages(&c.id, None, usize::MAX >> 1)? {
            for part in &m.message.parts {
                let data = match part {
                    Part::Text { .. } => continue,
                    Part::File { mime, .. } if mime == CALLED => continue,
                    Part::Image { data, .. } | Part::Audio { data, .. } | Part::File { data, .. } => data,
                };
                let Some(id) = data.strip_prefix(KEPT) else { continue };
                // A file that is no longer kept is still named in the text.
                if let (Ok(about), Ok(bytes)) = (self.desk.shelf.get(id), self.desk.shelf.bytes(id)) {
                    let name = self.name(&folder, &plain(&about.name));
                    out.extend(self.zip.add(&name, m.created_at, &bytes)?);
                }
            }
        }
        Ok(out)
    }
}

impl Iterator for Chats {
    type Item = Result<Vec<u8>>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let Some(chat) = self.left.next() else {
            self.done = true;
            return Some(Ok(self.zip.end()));
        };
        let piece = self.chat(&chat);
        self.done = piece.is_err();
        Some(piece)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chats::{ConversationInput, Origin};
    use crate::shelf::Owner;
    use crate::testkit::Lab;
    use domain::chat::Message;
    use domain::clock::ManualClock;

    #[test]
    fn the_checksum_is_the_one_every_program_uses() {
        assert_eq!(checksum(b"123456789"), 0xcbf4_3926);
        assert_eq!(checksum(b""), 0);
    }

    #[test]
    fn titles_become_names_that_every_system_takes() {
        assert_eq!(plain("a/b: \"what?\" <1>\n"), "a b what 1");
        assert_eq!(plain("..."), "Chat");
        assert_eq!(plain("Почему? 为什么"), "Почему 为什么");
    }

    /// Reads the file the way other programs do: from the list at its end.
    fn read(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
        let number = |at: usize, bytes: usize| {
            zip[at..at + bytes].iter().rev().fold(0usize, |sum, b| sum << 8 | usize::from(*b))
        };
        let end = zip.len() - 22;
        assert_eq!(number(end, 4), 0x0605_4b50);
        let mut at = number(end + 16, 4);
        let mut out = Vec::new();
        for _ in 0..number(end + 10, 2) {
            assert_eq!(number(at, 4), 0x0201_4b50);
            let (size, name) = (number(at + 24, 4), number(at + 28, 2));
            let text = String::from_utf8(zip[at + 46..at + 46 + name].to_vec()).unwrap();
            let start = number(at + 42, 4);
            assert_eq!(number(start, 4), 0x0403_4b50);
            assert_eq!(&zip[start + 30..start + 30 + name], text.as_bytes());
            let content = zip[start + 30 + name..start + 30 + name + size].to_vec();
            assert_eq!(number(at + 16, 4), checksum(&content) as usize);
            out.push((text, content));
            at += 46 + name;
        }
        assert_eq!(at, end);
        out
    }

    #[test]
    fn every_chat_is_in_it_with_its_files() {
        let clock = ManualClock::at_time("2026-06-01T10:00:00Z");
        let lab = Lab::at(clock.clone());
        let chat = |title: &str| {
            // Oldest first is the order in the file.
            clock.advance(1_000);
            let input = ConversationInput { title: Some(title.into()), ..Default::default() };
            lab.chats.create(&input).unwrap()
        };
        let first = chat("Plans: 2027?");
        let picture = lab.shelf.add(&Owner::default(), "plan.png", "image/png", &[1, 2, 3]).unwrap();
        let mut question = Message::user("What do you see?");
        question.parts.push(Part::Image { mime: "image/png".into(), data: format!("{KEPT}{}", picture.id) });
        question.parts.push(Part::File {
            name: "gone.txt".into(),
            mime: "text/plain".into(),
            data: format!("{KEPT}no"),
        });
        lab.chats.add(&first.id, &question, &Origin::default()).unwrap();
        chat("plans 2027");
        let archived = chat("old");
        let away = ConversationInput { archived: Some(true), ..Default::default() };
        lab.chats.change(&archived.id, &away).unwrap();

        let all: Vec<Vec<u8>> = Chats::new(lab.desk.clone()).unwrap().collect::<Result<_>>().unwrap();
        let files = read(&all.concat());
        let names: Vec<&str> = files.iter().map(|f| &f.0[11..]).collect();
        assert_eq!(names, ["Plans 2027.md", "Plans 2027/plan.png", "plans 2027 (2).md", "old.md"]);
        let text = String::from_utf8(files[0].1.clone()).unwrap();
        assert!(text.contains("What do you see?") && text.contains("gone.txt"), "{text}");
        assert_eq!(files[1].1, [1, 2, 3]);
    }

    #[test]
    fn nothing_yet_is_an_empty_file_and_not_a_broken_one() {
        let all: Vec<Vec<u8>> = Chats::new(Lab::empty().desk.clone()).unwrap().collect::<Result<_>>().unwrap();
        assert_eq!(read(&all.concat()), vec![]);
    }
}
