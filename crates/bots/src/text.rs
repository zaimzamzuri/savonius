//! An answer, taken apart and put together again for a service. Whatever a model wrote, only the pieces below can come out
//! of it: no button that says yes for the user, no picture whose server would learn that the answer was read, and nobody
//! who is called by name.

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

#[derive(Debug, Clone, PartialEq)]
pub enum Span {
    Text(String),
    Code(String),
    Break,
    Bold(Vec<Span>),
    Italic(Vec<Span>),
    Struck(Vec<Span>),
    Link { to: String, inside: Vec<Span> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// A box in front of it, with or without a tick.
    pub done: Option<bool>,
    pub inside: Vec<Block>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    Left,
    Middle,
    Right,
}

pub type Cell = Vec<Span>;

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Words(Vec<Span>),
    Heading(u8, Vec<Span>),
    Code {
        language: String,
        text: String,
    },
    List {
        /// The first number. None: dots.
        from: Option<u64>,
        items: Vec<Item>,
    },
    Quote(Vec<Block>),
    Table {
        sides: Vec<Side>,
        head: Vec<Cell>,
        rows: Vec<Vec<Cell>>,
    },
    Line,
    /// Small words below the rest, such as which model wrote it.
    Foot(String),
}

/// Words as they are. No sign in them means anything.
pub fn words(text: &str) -> Block {
    let mut out = Vec::new();
    for (n, line) in text.trim_end().lines().enumerate() {
        if n > 0 {
            out.push(Span::Break);
        }
        out.push(Span::Text(line.into()));
    }
    Block::Words(out)
}

// Reading ----------------------------------------------------------------------------------------

/// Lists and quotes are kept in each other up to this depth, and so are bold and slanted words. What is deeper stands on the
/// last level: Telegram takes 16 of them, and a text that is nothing but brackets must not exhaust the program.
const DEEP: usize = 6;

/// Reads Markdown as the window does: a new line is a new line, and HTML is only text.
pub fn read(markdown: &str) -> Vec<Block> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut reader = Reader { events: Parser::new_ext(markdown, options), depth: 0, done: None };
    reader.blocks()
}

struct Reader<'a> {
    events: Parser<'a>,
    depth: usize,
    /// The box of the list item that is being read.
    done: Option<bool>,
}

fn push(out: &mut Vec<Span>, span: Span) {
    match (out.last_mut(), span) {
        // One word can come in several pieces.
        (Some(Span::Text(before)), Span::Text(more)) if !more.contains('\n') => before.push_str(&more),
        // HTML comes with its line ends.
        (_, Span::Text(text)) if text.contains('\n') => {
            for (n, line) in text.split('\n').enumerate() {
                if n > 0 {
                    out.push(Span::Break);
                }
                if !line.is_empty() {
                    push(out, Span::Text(line.into()));
                }
            }
        }
        (_, span) => out.push(span),
    }
}

impl<'a> Reader<'a> {
    /// Everything up to the end of what was just opened.
    fn blocks(&mut self) -> Vec<Block> {
        let mut out = Vec::new();
        // Words in a list may stand there without a paragraph of their own.
        let mut loose = Vec::new();
        // Lists and quotes that are too deep to be kept. Their end is not ours.
        let mut deeper = 0;
        while let Some(event) = self.events.next() {
            let block = match event {
                Event::End(_) if deeper == 0 => break,
                Event::End(_) => {
                    deeper -= 1;
                    None
                }
                Event::Start(Tag::List(_) | Tag::BlockQuote(_) | Tag::Item) if self.depth >= DEEP => {
                    deeper += 1;
                    None
                }
                Event::Start(Tag::Paragraph) => Some(Block::Words(self.spans())),
                Event::Start(Tag::HtmlBlock) => {
                    let mut spans = self.spans();
                    while spans.last() == Some(&Span::Break) {
                        spans.pop();
                    }
                    Some(Block::Words(spans))
                }
                Event::Start(Tag::Heading { level, .. }) => Some(Block::Heading(level as u8, self.spans())),
                Event::Start(Tag::CodeBlock(kind)) => Some(self.code(&kind)),
                Event::Start(Tag::List(from)) => Some(Block::List { from, items: self.items() }),
                Event::Start(Tag::BlockQuote(_)) => Some(Block::Quote(self.inside())),
                Event::Start(Tag::Table(sides)) => Some(self.table(&sides)),
                Event::Rule => Some(Block::Line),
                Event::Start(tag) => {
                    self.open(tag).into_iter().for_each(|s| push(&mut loose, s));
                    continue;
                }
                event => {
                    self.leaf(event).into_iter().for_each(|s| push(&mut loose, s));
                    continue;
                }
            };
            if !loose.is_empty() {
                out.push(Block::Words(std::mem::take(&mut loose)));
            }
            out.extend(block.filter(|b| !matches!(b, Block::Words(w) if w.is_empty())));
        }
        if !loose.is_empty() {
            out.push(Block::Words(loose));
        }
        out
    }

    fn inside(&mut self) -> Vec<Block> {
        self.depth += 1;
        let out = self.blocks();
        self.depth -= 1;
        out
    }

    fn items(&mut self) -> Vec<Item> {
        let around = self.done;
        let mut out = Vec::new();
        // Nothing but items stands in a list, so whatever begins here is one.
        while let Some(Event::Start(_)) = self.events.next() {
            self.done = None;
            let inside = self.inside();
            out.push(Item { done: self.done, inside });
        }
        self.done = around;
        out
    }

    fn code(&mut self, kind: &CodeBlockKind) -> Block {
        let language = match kind {
            CodeBlockKind::Fenced(info) => info.split([' ', ',', '{']).next().unwrap_or("").to_string(),
            CodeBlockKind::Indented => String::new(),
        };
        let mut text = String::new();
        while let Some(event) = self.events.next() {
            match event {
                Event::Text(t) => text.push_str(&t),
                Event::End(TagEnd::CodeBlock) => break,
                _ => {}
            }
        }
        Block::Code { language, text: text.trim_end_matches('\n').into() }
    }

    fn table(&mut self, sides: &[Alignment]) -> Block {
        let (mut head, mut rows) = (Vec::new(), Vec::new());
        while let Some(Event::Start(row)) = self.events.next() {
            let mut cells = Vec::new();
            while let Some(Event::Start(_)) = self.events.next() {
                cells.push(self.spans());
            }
            if matches!(row, Tag::TableHead) { head = cells } else { rows.push(cells) }
        }
        let side = |a: &Alignment| match a {
            Alignment::Center => Side::Middle,
            Alignment::Right => Side::Right,
            _ => Side::Left,
        };
        Block::Table { sides: sides.iter().map(side).collect(), head, rows }
    }

    /// The words up to the end of what was just opened.
    fn spans(&mut self) -> Vec<Span> {
        let mut out = Vec::new();
        let mut deeper = 0;
        while let Some(event) = self.events.next() {
            match event {
                Event::End(_) if deeper == 0 => break,
                Event::End(_) => deeper -= 1,
                Event::Start(_) if self.depth >= 2 * DEEP => deeper += 1,
                Event::Start(tag) => self.open(tag).into_iter().for_each(|s| push(&mut out, s)),
                event => self.leaf(event).into_iter().for_each(|s| push(&mut out, s)),
            }
        }
        out
    }

    /// Something around words, such as bold, with the words in it.
    fn open(&mut self, tag: Tag) -> Vec<Span> {
        self.depth += 1;
        let inside = self.spans();
        self.depth -= 1;
        vec![match tag {
            Tag::Strong => Span::Bold(inside),
            Tag::Emphasis => Span::Italic(inside),
            Tag::Strikethrough => Span::Struck(inside),
            Tag::Link { dest_url, .. } => Span::Link { to: dest_url.into_string(), inside },
            // To load it would tell a stranger that the answer was read.
            Tag::Image { dest_url, .. } => {
                let name = plain_spans(&inside);
                let name = format!("[{}]", if name.is_empty() { "picture" } else { &name });
                Span::Link { to: dest_url.into_string(), inside: vec![Span::Text(name)] }
            }
            _ => return inside,
        }]
    }

    fn leaf(&mut self, event: Event) -> Option<Span> {
        match event {
            Event::Code(text) => Some(Span::Code(text.into_string())),
            Event::SoftBreak | Event::HardBreak => Some(Span::Break),
            // The one piece of HTML that models like, for more than one line in a cell.
            Event::InlineHtml(t) | Event::Html(t)
                if t.to_ascii_lowercase().replace([' ', '/'], "").trim() == "<br>" =>
            {
                Some(Span::Break)
            }
            Event::Text(t) | Event::InlineHtml(t) | Event::Html(t) => Some(Span::Text(t.into_string())),
            Event::TaskListMarker(done) => {
                self.done = Some(done);
                None
            }
            _ => None,
        }
    }
}

// Telegram ---------------------------------------------------------------------------------------

/// What one of Telegram's rich messages holds: 32,768 characters and 500 blocks, says its documentation. A little less, so
/// that its way of counting does not matter.
const TELEGRAM: (f64, f64) = (30_000.0, 440.0);
/// More columns are not taken.
const COLUMNS: usize = 20;

/// Control characters have no picture and only make a service refuse the whole text.
pub(crate) fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn may_open(address: &str) -> bool {
    let address = address.to_ascii_lowercase();
    ["https://", "http://", "mailto:"].iter().any(|kind| address.starts_with(kind))
}

/// Words and the web addresses that stand in them as they are. The service's own search for such things is switched off: it
/// would also make commands out of folders, and call people.
fn with_addresses(text: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = ["https://", "http://"].iter().filter_map(|k| rest.find(k)).min() {
        let (before, from) = rest.split_at(at);
        let end = from.find(|c: char| c.is_whitespace() || "<>\"`|".contains(c)).unwrap_or(from.len());
        let mut address = from[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', ']', '}']);
        // A bracket at the end belongs to the address only if it was opened there.
        while address.ends_with(')') && address.matches(')').count() > address.matches('(').count() {
            address = &address[..address.len() - 1];
        }
        if !before.is_empty() {
            out.push((false, before));
        }
        out.push((address.len() > "https://".len(), address));
        rest = &from[address.len()..];
    }
    if !rest.is_empty() {
        out.push((false, rest));
    }
    out
}

fn html_spans(out: &mut String, spans: &[Span]) {
    let around = |out: &mut String, tag: &str, inside: &[Span]| {
        out.push_str(&format!("<{tag}>"));
        html_spans(out, inside);
        out.push_str(&format!("</{tag}>"));
    };
    for span in spans {
        match span {
            Span::Text(text) => {
                for (is_address, piece) in with_addresses(text) {
                    let piece = escaped(piece);
                    out.push_str(&if is_address { format!("<a href=\"{piece}\">{piece}</a>") } else { piece });
                }
            }
            Span::Code(text) => out.push_str(&format!("<code>{}</code>", escaped(text))),
            Span::Break => out.push_str("<br>"),
            Span::Bold(inside) => around(out, "b", inside),
            Span::Italic(inside) => around(out, "i", inside),
            Span::Struck(inside) => around(out, "s", inside),
            Span::Link { to, inside } if may_open(to) => {
                // A link in a link would end the first one.
                let name = plain_spans(inside);
                let name = if name.trim().is_empty() { to } else { &name };
                out.push_str(&format!("<a href=\"{}\">{}</a>", escaped(to), escaped(name)));
            }
            Span::Link { inside, .. } => html_spans(out, inside),
        }
    }
}

fn html_block(out: &mut String, block: &Block, alone: bool) {
    match block {
        Block::Words(spans) if alone => html_spans(out, spans),
        Block::Words(spans) => {
            out.push_str("<p>");
            html_spans(out, spans);
            out.push_str("</p>");
        }
        Block::Heading(level, spans) => {
            let level = (*level).clamp(1, 6);
            out.push_str(&format!("<h{level}>"));
            html_spans(out, spans);
            out.push_str(&format!("</h{level}>"));
        }
        Block::Code { language, text } => {
            let language: String =
                language.chars().filter(|c| c.is_ascii_alphanumeric() || "+#-_.".contains(*c)).take(30).collect();
            let text = escaped(text);
            out.push_str(&if language.is_empty() {
                format!("<pre>{text}</pre>")
            } else {
                format!("<pre><code class=\"language-{language}\">{text}</code></pre>")
            });
        }
        Block::List { from, items } => {
            let (open, close) = match from {
                Some(n) => (format!("<ol start=\"{n}\">"), "</ol>"),
                None => ("<ul>".into(), "</ul>"),
            };
            out.push_str(&open);
            for item in items {
                out.push_str("<li>");
                match item.done {
                    Some(true) => out.push_str("<input type=\"checkbox\" checked>"),
                    Some(false) => out.push_str("<input type=\"checkbox\">"),
                    None => {}
                }
                let alone = item.inside.len() == 1;
                item.inside.iter().for_each(|b| html_block(out, b, alone));
                out.push_str("</li>");
            }
            out.push_str(close);
        }
        Block::Quote(inside) => {
            out.push_str("<blockquote>");
            let alone = inside.len() == 1;
            inside.iter().for_each(|b| html_block(out, b, alone));
            out.push_str("</blockquote>");
        }
        Block::Table { sides, head, rows } => {
            out.push_str("<table bordered striped>");
            let mut row = |cells: &[Cell], tag: &str| {
                out.push_str("<tr>");
                for (n, cell) in cells.iter().enumerate().take(COLUMNS) {
                    let side = match sides.get(n) {
                        Some(Side::Middle) => " align=\"center\"",
                        Some(Side::Right) => " align=\"right\"",
                        _ => "",
                    };
                    out.push_str(&format!("<{tag}{side}>"));
                    html_spans(out, cell);
                    // What finds no column of its own stands in the last one.
                    for more in cells.iter().skip(COLUMNS).filter(|_| n + 1 == COLUMNS) {
                        out.push_str("<br>");
                        html_spans(out, more);
                    }
                    out.push_str(&format!("</{tag}>"));
                }
                out.push_str("</tr>");
            };
            if !head.is_empty() {
                row(head, "th");
            }
            rows.iter().for_each(|r| row(r, "td"));
            out.push_str("</table>");
        }
        Block::Line => out.push_str("<hr/>"),
        Block::Foot(text) => out.push_str(&format!("<footer>{}</footer>", escaped(text))),
    }
}

/// The text of a rich message for Telegram.
pub fn html(blocks: &[Block]) -> String {
    let mut out = String::new();
    blocks.iter().for_each(|b| html_block(&mut out, b, false));
    out
}

/// Whether the text is one that is written from right to left: its first letter says so.
pub fn from_the_right(blocks: &[Block]) -> bool {
    let right = |c: char| matches!(c as u32, 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x10800..=0x10fff | 0x1e800..=0x1efff);
    plain(blocks).chars().find(|c| c.is_alphabetic()).is_some_and(right)
}

/// How many of Telegram's blocks this is.
fn count(block: &Block) -> usize {
    1 + match block {
        Block::List { items, .. } => items.iter().map(|i| 1 + i.inside.iter().map(count).sum::<usize>()).sum(),
        Block::Quote(inside) => inside.iter().map(count).sum(),
        Block::Table { rows, .. } => rows.len() + 1,
        _ => 0,
    }
}

/// The messages this text needs at Telegram.
pub fn for_telegram(blocks: Vec<Block>) -> Vec<Vec<Block>> {
    split(blocks, &|b| {
        // Its signs count, not ours, so the words are counted.
        let signs = plain(std::slice::from_ref(b)).chars().count() + 2;
        (signs as f64 / TELEGRAM.0).max(count(b) as f64 / TELEGRAM.1)
    })
}

// Discord ----------------------------------------------------------------------------------------

/// One message holds 2,000 characters, says its documentation. Whatever it counts as one, there are never more of these.
const DISCORD: usize = 1_950;
/// A telephone shows about so many letters of code in a line. A wider table would fall apart.
const WIDE: usize = 44;

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

fn marked_text(out: &mut String, text: &str) {
    for (is_address, piece) in with_addresses(text) {
        if is_address {
            out.push_str(piece);
            continue;
        }
        let mut first = out.is_empty() || out.ends_with('\n');
        for (at, c) in piece.char_indices() {
            // "1." and "2)" at the beginning of a line would begin a list.
            let ends_number = matches!(c, '.' | ')') && at > 0 && {
                let line = &out[out.rfind('\n').map_or(0, |n| n + 1)..];
                !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit())
            };
            // With this sign in front, the next one is only a sign. "<" begins the name of a person or a channel.
            if "\\*_~`|<".contains(c) || (first && "#->+".contains(c)) || ends_number {
                out.push('\\');
            }
            if !c.is_control() || c == '\n' {
                out.push(c);
            }
            first = c == '\n' || (first && c == ' ');
        }
    }
}

fn marked_spans(spans: &[Span]) -> String {
    let mut out = String::new();
    for span in spans {
        let around = |sign: &str, inside: &[Span]| {
            let text = marked_spans(inside);
            if text.trim().is_empty() { text } else { format!("{sign}{text}{sign}") }
        };
        match span {
            Span::Text(text) => marked_text(&mut out, text),
            Span::Code(text) if text.contains('`') => out.push_str(&format!("`` {text} ``")),
            Span::Code(text) => out.push_str(&format!("`{text}`")),
            Span::Break => out.push('\n'),
            Span::Bold(inside) => out.push_str(&around("**", inside)),
            Span::Italic(inside) => out.push_str(&around("*", inside)),
            Span::Struck(inside) => out.push_str(&around("~~", inside)),
            Span::Link { to, inside } => {
                let name = plain_spans(inside);
                let to = to.replace(' ', "%20").replace('(', "%28").replace(')', "%29");
                if !may_open(&to) {
                    out.push_str(&marked_spans(inside));
                } else if name.trim().is_empty() || name == to {
                    out.push_str(&to);
                } else if name.contains("://") || name.contains(['[', ']']) {
                    // A name that looks like an address could lead somewhere else, so both are shown.
                    marked_text(&mut out, name.trim_matches(['[', ']']));
                    out.push_str(&format!(" ({to} )"));
                } else {
                    let mut safe = String::new();
                    marked_text(&mut safe, &name);
                    out.push_str(&format!("[{safe}]({to})"));
                }
            }
        }
    }
    out
}

/// A table as lines of letters that are all equally wide. None: it would be too wide for that.
fn drawn(sides: &[Side], head: &[Cell], rows: &[Vec<Cell>]) -> Option<Block> {
    let line = |cells: &[Cell]| cells.iter().map(|c| plain_spans(c).replace('\n', " ")).collect::<Vec<_>>();
    let all: Vec<Vec<String>> = std::iter::once(head).chain(rows.iter().map(Vec::as_slice)).map(line).collect();
    let columns = all.iter().map(Vec::len).max().unwrap_or(0);
    let width = |n: usize| all.iter().filter_map(|r| r.get(n)).map(|c| c.chars().count()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns).map(width).collect();
    if widths.iter().sum::<usize>() + 2 * columns.saturating_sub(1) > WIDE {
        return None;
    }
    let mut out = Vec::new();
    for (n, row) in all.iter().enumerate() {
        let cells = widths.iter().enumerate().map(|(i, width)| {
            let text = row.get(i).map_or("", String::as_str);
            match sides.get(i) {
                Some(Side::Right) => format!("{text:>width$}"),
                Some(Side::Middle) => format!("{text:^width$}"),
                _ => format!("{text:<width$}"),
            }
        });
        out.push(cells.collect::<Vec<_>>().join("  ").trim_end().to_string());
        if n == 0 {
            out.push(widths.iter().map(|w| "─".repeat(*w)).collect::<Vec<_>>().join("  "));
        }
    }
    Some(Block::Code { language: String::new(), text: out.join("\n") })
}

/// The same table as a list: each row with the names of its columns.
fn told(head: &[Cell], rows: &[Vec<Cell>]) -> Block {
    let item = |row: &Vec<Cell>| {
        let mut words = Vec::new();
        for (n, cell) in row.iter().enumerate().filter(|(_, c)| !c.is_empty()) {
            if !words.is_empty() {
                words.push(Span::Break);
            }
            let name = head.get(n).map(|h| plain_spans(h)).unwrap_or_default();
            if n == 0 {
                words.push(Span::Bold(cell.clone()));
            } else {
                if !name.is_empty() {
                    words.push(Span::Text(format!("{name}: ")));
                }
                words.extend(cell.iter().cloned());
            }
        }
        Item { done: None, inside: vec![Block::Words(words)] }
    };
    Block::List { from: None, items: rows.iter().map(item).collect() }
}

/// Discord knows no tables.
fn without_tables(blocks: Vec<Block>) -> Vec<Block> {
    let change = |b| match b {
        Block::Table { sides, head, rows } => drawn(&sides, &head, &rows).unwrap_or_else(|| told(&head, &rows)),
        Block::Quote(inside) => Block::Quote(without_tables(inside)),
        Block::List { from, items } => Block::List {
            from,
            items: items.into_iter().map(|i| Item { inside: without_tables(i.inside), ..i }).collect(),
        },
        b => b,
    };
    blocks.into_iter().map(change).collect()
}

fn marked_block(block: &Block) -> String {
    match block {
        Block::Words(spans) => marked_spans(spans),
        // It has three sizes.
        Block::Heading(level @ 1..=3, spans) => {
            format!("{} {}", "#".repeat(*level as usize), marked_spans(spans).replace('\n', " "))
        }
        Block::Heading(_, spans) => format!("**{}**", marked_spans(spans)),
        Block::Code { language, text } => {
            let language: String =
                language.chars().filter(|c| c.is_ascii_alphanumeric() || "+#-".contains(*c)).collect();
            // Three of these in the text would end it.
            format!("```{language}\n{}\n```", text.replace("```", "`\u{200b}`\u{200b}`"))
        }
        Block::List { from, items } => {
            let mut out = Vec::new();
            for (n, item) in items.iter().enumerate() {
                let sign = from.map_or("-".to_string(), |f| format!("{}.", f + n as u64));
                let done = match item.done {
                    Some(true) => "☑ ",
                    Some(false) => "☐ ",
                    None => "",
                };
                let inside = item.inside.iter().map(|b| match b {
                    // Code is shown exactly as it stands there, so it is not moved in.
                    Block::Code { .. } => marked_block(b),
                    b => marked_block(b).replace('\n', "\n  "),
                });
                // The first one stands behind the sign, the others below it.
                let inside = inside.collect::<Vec<_>>().join("\n  ").replace("\n  ```", "\n```");
                out.push(format!("{sign} {done}{inside}"));
            }
            out.join("\n")
        }
        Block::Quote(inside) => marked(inside).lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n"),
        Block::Table { .. } => without_tables(vec![block.clone()]).iter().map(marked_block).collect(),
        Block::Line => "───────".into(),
        Block::Foot(text) => {
            let mut out = String::new();
            marked_text(&mut out, text);
            format!("-# {out}")
        }
    }
}

/// The text of a message for Discord.
pub fn marked(blocks: &[Block]) -> String {
    blocks.iter().map(marked_block).collect::<Vec<_>>().join("\n\n")
}

/// The messages this text needs at Discord.
pub fn for_discord(blocks: Vec<Block>) -> Vec<Vec<Block>> {
    split(without_tables(blocks), &|b| (units(&marked_block(b)) + 2) as f64 / DISCORD as f64)
}

// Without any signs ------------------------------------------------------------------------------

fn plain_spans(spans: &[Span]) -> String {
    spans
        .iter()
        .map(|s| match s {
            Span::Text(t) | Span::Code(t) => t.clone(),
            Span::Break => "\n".into(),
            Span::Bold(i) | Span::Italic(i) | Span::Struck(i) | Span::Link { inside: i, .. } => plain_spans(i),
        })
        .collect()
}

/// Only the words.
pub fn plain(blocks: &[Block]) -> String {
    let one = |b: &Block| match b {
        Block::Words(s) | Block::Heading(_, s) => plain_spans(s),
        Block::Code { text, .. } | Block::Foot(text) => text.clone(),
        Block::List { from, items } => {
            let item = |(n, i): (usize, &Item)| {
                format!("{} {}", from.map_or("•".into(), |f| format!("{}.", f + n as u64)), plain(&i.inside))
            };
            items.iter().enumerate().map(item).collect::<Vec<_>>().join("\n")
        }
        Block::Quote(inside) => plain(inside),
        Block::Table { head, rows, .. } => {
            let row = |r: &Vec<Cell>| r.iter().map(|c| plain_spans(c)).collect::<Vec<_>>().join(" | ");
            std::iter::once(head).chain(rows).map(row).collect::<Vec<_>>().join("\n")
        }
        Block::Line => String::new(),
    };
    blocks.iter().map(one).collect::<Vec<_>>().join("\n\n")
}

// Into several messages --------------------------------------------------------------------------

/// Puts as much into each message as it holds. `share`: which part of one message a block needs.
fn split(blocks: Vec<Block>, share: &dyn Fn(&Block) -> f64) -> Vec<Vec<Block>> {
    let (mut out, mut now, mut full) = (Vec::new(), Vec::new(), 0.0);
    // The next one is the last one here.
    let mut left: Vec<Block> = blocks.into_iter().rev().collect();
    while let Some(block) = left.pop() {
        let needs = share(&block);
        if full + needs <= 1.0 {
            full += needs;
            now.push(block);
            continue;
        }
        // It stays whole if a message of its own is enough. But a long one does not leave the one before it nearly empty.
        if needs > 1.0 || full < 0.25 {
            match halves(&block) {
                Some((first, second)) => {
                    left.push(second);
                    left.push(first);
                    continue;
                }
                None if now.is_empty() => {
                    now.push(block);
                    full = 1.0;
                    continue;
                }
                None => {}
            }
        }
        left.push(block);
        out.push(std::mem::take(&mut now));
        full = 0.0;
    }
    if !now.is_empty() {
        out.push(now);
    }
    out
}

/// Cuts a text near its middle: between two lines if there are any, else between two sentences or two words.
fn cut(text: &str) -> Option<(String, String)> {
    let mut middle = text.len() / 2;
    while !text.is_char_boundary(middle) {
        middle -= 1;
    }
    if middle == 0 {
        return None;
    }
    let (first, second) = text.split_at(middle);
    for sign in ["\n", ". ", " "] {
        let before = first.rfind(sign).map(|at| at + sign.len());
        let after = second.find(sign).map(|at| middle + at + sign.len());
        let near = [before, after].into_iter().flatten().filter(|at| *at > 0 && *at < text.len());
        // Not so far off that nothing is won by it.
        let near = near.filter(|at| at.abs_diff(middle) < text.len() / 3).min_by_key(|at| at.abs_diff(middle));
        if let Some(at) = near {
            return Some((text[..at].trim_end_matches('\n').into(), text[at..].into()));
        }
    }
    Some((first.into(), second.into()))
}

fn halves_of_spans(spans: &[Span]) -> Option<(Vec<Span>, Vec<Span>)> {
    let length = |s: &Span| plain_spans(std::slice::from_ref(s)).len();
    let all: usize = spans.iter().map(length).sum();
    let (mut before, mut at) = (0, 0);
    while at + 1 < spans.len() && before + length(&spans[at]) <= all / 2 {
        before += length(&spans[at]);
        at += 1;
    }
    let (first, rest) = (&spans[..at], &spans[at..]);
    // Most of it may stand in one long piece. Then that one is cut.
    if rest.first().is_some_and(|s| length(s) > all / 2) {
        type Around = fn(Vec<Span>) -> Span;
        let inner = |inside: &[Span], around: Around| halves_of_spans(inside).map(|(a, b)| (around(a), around(b)));
        let cut = match &rest[0] {
            Span::Text(text) => cut(text).map(|(a, b)| (Span::Text(a), Span::Text(b))),
            Span::Code(text) => cut(text).map(|(a, b)| (Span::Code(a), Span::Code(b))),
            Span::Bold(inside) => inner(inside, Span::Bold),
            Span::Italic(inside) => inner(inside, Span::Italic),
            Span::Struck(inside) => inner(inside, Span::Struck),
            Span::Break | Span::Link { .. } => None,
        };
        if let Some((a, b)) = cut {
            let first = first.iter().cloned().chain([a]).collect();
            return Some((first, std::iter::once(b).chain(rest[1..].iter().cloned()).collect()));
        }
    }
    let at = at.max(1);
    (at < spans.len()).then(|| (spans[..at].to_vec(), spans[at..].to_vec()))
}

fn halves(block: &Block) -> Option<(Block, Block)> {
    let middle = |n: usize| (n > 1).then_some(n / 2);
    Some(match block {
        Block::Words(spans) => halves_of_spans(spans).map(|(a, b)| (Block::Words(a), Block::Words(b)))?,
        Block::Heading(_, spans) => halves_of_spans(spans).map(|(a, b)| (Block::Words(a), Block::Words(b)))?,
        Block::Code { language, text } => {
            let code = |text| Block::Code { language: language.clone(), text };
            cut(text).map(|(a, b)| (code(a), code(b)))?
        }
        Block::List { from, items } => match middle(items.len()) {
            Some(at) => (
                Block::List { from: *from, items: items[..at].to_vec() },
                Block::List { from: from.map(|f| f + at as u64), items: items[at..].to_vec() },
            ),
            // One long item goes on in a list of its own.
            None => {
                let item = items.first()?;
                let (Block::Quote(first), Block::Quote(second)) = halves(&Block::Quote(item.inside.clone()))? else {
                    return None;
                };
                let list = |from, done, inside| Block::List { from, items: vec![Item { done, inside }] };
                (list(*from, item.done, first), list(None, None, second))
            }
        },
        Block::Quote(inside) => match middle(inside.len()) {
            Some(at) => (Block::Quote(inside[..at].to_vec()), Block::Quote(inside[at..].to_vec())),
            None => halves(inside.first()?).map(|(a, b)| (Block::Quote(vec![a]), Block::Quote(vec![b])))?,
        },
        Block::Table { sides, head, rows } => {
            let at = middle(rows.len())?;
            let table =
                |rows: &[Vec<Cell>]| Block::Table { sides: sides.clone(), head: head.clone(), rows: rows.to_vec() };
            (table(&rows[..at]), table(&rows[at..]))
        }
        Block::Foot(text) => cut(text).map(|(a, b)| (Block::Foot(a), Block::Foot(b)))?,
        Block::Line => return None,
    })
}
