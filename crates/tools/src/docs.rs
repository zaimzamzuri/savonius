//! Gets the words out of documents.

use crate::files::GIVES_AWAY;
use crate::path::may_hold_secrets;
use crate::web::{html_text, unescape};
use crate::{Access, Ctx, Failure, Output, Plan, Result, files, text_of};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use zip::ZipArchive;

const MOST: u64 = 60 * 1024 * 1024;
/// A small file can unpack to an enormous one.
const MOST_UNPACKED: u64 = 80 * 1024 * 1024;

/// Web pages say how they are written, in the header or in the page.
pub fn decode(bytes: &[u8], content_type: &str) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.trim_start_matches('\u{feff}').to_string();
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2_000)]).to_ascii_lowercase();
    let says = |name: &str| {
        content_type.contains(name)
            || head.contains(&format!("charset={name}"))
            || head.contains(&format!("charset=\"{name}"))
    };
    if says("utf-8") || says("shift") || says("euc") || says("gb") || says("big5") {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    files::decode(bytes).unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
}

fn archive(bytes: Vec<u8>) -> Result<ZipArchive<Cursor<Vec<u8>>>> {
    ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| Failure::invalid("The document is damaged or protected with a password."))
}

/// The files of a zip file that are `wanted`, with their names as they stand there: nobody has looked yet whether these lead
/// somewhere else. At most so many files, and at most so many bytes together, because a small one can unpack to an enormous
/// one.
pub fn unpack(bytes: &[u8], files: usize, most: u64, wanted: impl Fn(&str) -> bool) -> Result<Vec<(String, Vec<u8>)>> {
    let broken = || Failure::invalid("This is no zip file, or it is damaged or protected with a password.");
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| broken())?;
    let (mut out, mut left) = (Vec::new(), most);
    for n in 0..zip.len() {
        let mut file = zip.by_index(n).map_err(|_| broken())?;
        let name = file.name().map_err(|_| broken())?.into_owned();
        if !file.is_file() || !wanted(&name) {
            continue;
        }
        let mut bytes = Vec::new();
        // What it says about its size does not have to be true.
        (&mut file).take(left + 1).read_to_end(&mut bytes).map_err(|_| broken())?;
        if out.len() == files || bytes.len() as u64 > left {
            let size = most >> 20;
            return Err(Failure::invalid(format!("There are more than {files} files in it, or more than {size} MB.")));
        }
        left -= bytes.len() as u64;
        out.push((name, bytes));
    }
    Ok(out)
}

fn entry(zip: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Option<String> {
    let file = zip.by_name(name).ok()?;
    let mut bytes = Vec::new();
    file.take(MOST_UNPACKED).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn parts(zip: &ZipArchive<Cursor<Vec<u8>>>, start: &str) -> Vec<String> {
    zip.file_names().flatten().filter(|n| n.starts_with(start) && n.ends_with(".xml")).map(|n| n.into_owned()).collect()
}

/// Walks through XML and gives every tag and every piece of text to `take`.
fn walk(xml: &str, mut take: impl FnMut(Piece)) {
    let mut rest = xml;
    while let Some(at) = rest.find('<') {
        if at > 0 {
            take(Piece::Text(&rest[..at]));
        }
        rest = &rest[at..];
        let Some(end) = rest.find('>') else { return };
        let tag = &rest[1..end];
        match tag.strip_prefix('/') {
            Some(name) => take(Piece::Close(name.trim())),
            None => {
                let name = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
                take(Piece::Open(name, tag));
            }
        }
        rest = &rest[end + 1..];
    }
}

enum Piece<'a> {
    Open(&'a str, &'a str),
    Close(&'a str),
    Text(&'a str),
}

/// The text inside `text_tags`, with a new line after each of `line_tags`.
fn words(xml: &str, text_tags: &[&str], line_tags: &[&str]) -> String {
    let mut out = String::new();
    let mut inside = 0usize;
    walk(xml, |piece| match piece {
        Piece::Open(name, tag) => {
            if text_tags.contains(&name) && !tag.ends_with('/') {
                inside += 1;
            } else if name.ends_with(":tab") {
                out.push('\t');
            } else if name.ends_with(":br") || name.ends_with(":line-break") {
                out.push('\n');
            } else if name == "text:s" {
                out.push(' ');
            }
        }
        Piece::Close(name) => {
            if text_tags.contains(&name) {
                inside = inside.saturating_sub(1);
            }
            if line_tags.contains(&name) && !out.ends_with("\n\n") {
                out.push('\n');
            }
        }
        Piece::Text(text) if inside > 0 => out.push_str(&unescape(text)),
        Piece::Text(_) => {}
    });
    out
}

fn sheet(xml: &str, shared: &[String]) -> String {
    let mut out = String::new();
    let (mut kind, mut value, mut on, mut column) = (String::new(), String::new(), false, 0usize);
    walk(xml, |piece| match piece {
        Piece::Open("c", tag) => {
            let part = |name: &str| {
                tag.split_once(&format!(" {name}=\"")).and_then(|(_, r)| r.split('"').next()).unwrap_or("")
            };
            kind = part("t").to_string();
            value.clear();
            // Empty cells are left out of the file, so the letters say where a value belongs.
            let place = part("r")
                .bytes()
                .take_while(u8::is_ascii_uppercase)
                .fold(0usize, |n, b| n * 26 + (b - b'A' + 1) as usize);
            while column + 1 < place.min(200) {
                out.push('\t');
                column += 1;
            }
        }
        Piece::Open("v" | "t", _) => on = true,
        Piece::Close("v" | "t") => on = false,
        Piece::Text(text) if on => value.push_str(text),
        Piece::Close("c") => {
            let text = if kind == "s" {
                value.parse::<usize>().ok().and_then(|i| shared.get(i).cloned()).unwrap_or_default()
            } else {
                unescape(&value)
            };
            out.push_str(&text.replace(['\t', '\n'], " "));
        }
        Piece::Close("row") => {
            out.truncate(out.trim_end_matches('\t').len());
            out.push('\n');
            column = 0;
        }
        _ => {}
    });
    out
}

fn number_in(name: &str) -> u32 {
    name.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

/// Every document as text. The ending says what it is, the content has to agree.
pub fn extract(name: &str, bytes: Vec<u8>) -> Result<String> {
    let ending = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let text = match ending.as_str() {
        "docx" | "docm" => {
            let mut zip = archive(bytes)?;
            let main = entry(&mut zip, "word/document.xml")
                .ok_or_else(|| Failure::invalid("This Word file has no text part."))?;
            words(&main, &["w:t"], &["w:p"])
        }
        "pptx" | "pptm" => {
            let mut zip = archive(bytes)?;
            let mut slides: BTreeMap<u32, String> = BTreeMap::new();
            for name in parts(&zip, "ppt/slides/slide") {
                if let Some(xml) = entry(&mut zip, &name) {
                    slides.insert(number_in(&name), words(&xml, &["a:t"], &["a:p"]));
                }
            }
            slides.into_iter().map(|(n, t)| format!("--- Slide {n} ---\n{t}\n")).collect()
        }
        "xlsx" | "xlsm" => {
            let mut zip = archive(bytes)?;
            let mut shared: Vec<String> = Vec::new();
            for item in entry(&mut zip, "xl/sharedStrings.xml").unwrap_or_default().split("<si").skip(1) {
                shared.push(words(&format!("<si{item}"), &["t"], &[]));
            }
            let titles: Vec<String> = entry(&mut zip, "xl/workbook.xml")
                .unwrap_or_default()
                .split("<sheet ")
                .skip(1)
                .filter_map(|s| s.split_once("name=\"").and_then(|(_, r)| r.split('"').next()).map(unescape))
                .collect();
            let mut names = parts(&zip, "xl/worksheets/sheet");
            names.sort_by_key(|n| number_in(n));
            let mut out = String::new();
            for (i, name) in names.iter().enumerate() {
                let title = titles.get(i).cloned().unwrap_or_else(|| format!("{}", i + 1));
                out.push_str(&format!(
                    "--- Sheet {title} ---\n{}\n",
                    sheet(&entry(&mut zip, name).unwrap_or_default(), &shared)
                ));
            }
            out
        }
        "odt" | "ods" | "odp" => {
            let mut zip = archive(bytes)?;
            let main =
                entry(&mut zip, "content.xml").ok_or_else(|| Failure::invalid("This document has no text part."))?;
            words(&main, &["text:p", "text:h"], &["text:p", "text:h"])
        }
        "pdf" => {
            // The reader is made for well-formed files. A broken one must not take the app with it.
            let read = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(&bytes));
            let text = match read {
                Ok(Ok(text)) => text,
                Ok(Err(e)) => return Err(Failure::invalid(format!("The PDF cannot be read: {e}"))),
                Err(_) => {
                    return Err(Failure::invalid(
                        "The PDF cannot be read: it is damaged or uses something this app does not know.",
                    ));
                }
            };
            if text.trim().is_empty() {
                return Err(Failure::invalid("The PDF has no text in it. It is probably scanned pictures of pages."));
            }
            text
        }
        "html" | "htm" | "xhtml" => html_text(&decode(&bytes, ""), None).1,
        "doc" | "xls" | "ppt" => {
            return Err(Failure::invalid("This is the old Office format. Save it as .docx, .xlsx or .pptx first."));
        }
        _ => files::decode(&bytes)
            .ok_or_else(|| Failure::invalid(format!("Files of the kind .{ending} cannot be read as text.")))?,
    };
    // Blank lines pile up in converted documents.
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines().map(str::trim_end) {
        blank = if line.is_empty() { blank + 1 } else { 0 };
        if blank < 2 {
            out.push_str(line);
            out.push('\n');
        }
    }
    Ok(out.trim().to_string())
}

pub fn plan(args: &Value, ctx: &Ctx) -> Result<Plan> {
    let w = ctx.workspace()?;
    let path = w.existing(text_of(args, "path"))?;
    let shown = w.show(&path);
    let mut plan = Plan::new(Access::Read, format!("Read {shown}"));
    if may_hold_secrets(&path) {
        plan.risk = Some(GIVES_AWAY.into());
    }
    plan.about = vec![shown];
    Ok(plan)
}

pub fn run(name: &str, args: &Value, ctx: &Ctx) -> Result<Output> {
    let w = ctx.workspace()?;
    let path = w.existing(text_of(args, "path"))?;
    let shown = w.show(&path);
    let meta = path.metadata().map_err(|e| Failure::failed(e.to_string()))?;
    if meta.is_dir() || meta.len() > MOST {
        return Err(Failure::invalid(format!("\"{shown}\" is a folder or too large to read.")));
    }
    let bytes = std::fs::read(&path).map_err(|e| Failure::failed(format!("\"{shown}\" could not be read: {e}")))?;
    let text = extract(&shown, bytes)?;
    let total = text.chars().count();
    if name == "search_document" {
        let query = text_of(args, "query").trim().to_lowercase();
        if query.is_empty() {
            return Err(Failure::invalid("The query is empty."));
        }
        let lines: Vec<&str> = text.lines().collect();
        let hits: Vec<usize> =
            lines.iter().enumerate().filter(|(_, l)| l.to_lowercase().contains(&query)).map(|(i, _)| i).collect();
        let mut out = String::new();
        for i in hits.iter().take(30) {
            let around = lines[i.saturating_sub(1)..(i + 2).min(lines.len())].join("\n");
            out.push_str(&format!("[line {}]\n{around}\n\n", i + 1));
        }
        if hits.is_empty() {
            out = format!("\"{query}\" is not in {shown}.");
        }
        return Ok(Output { untrusted: true, ..Output::new(format!("{} places in {shown}", hits.len()), out) });
    }
    let start = args["start"].as_u64().unwrap_or(0) as usize;
    let part: String = text.chars().skip(start).take(ctx.max_output * 3 / 4).collect();
    let end = start + part.chars().count();
    let more = if end < total {
        format!("\n\n[Characters {start} to {end} of {total}. Go on with start = {end}.]")
    } else {
        String::new()
    };
    Ok(Output {
        untrusted: true,
        ..Output::new(format!("{total} characters from {shown}"), format!("{shown}:\n{part}{more}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zipped(files: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn a_zip_file_gives_no_more_than_is_allowed() {
        let files = [("a/one.txt", "1"), ("a/two.txt", "22"), ("../out.txt", "x"), ("b/", "")];
        let bytes = zipped(&files);
        let get = |bytes: &[u8], files: usize, most: u64| unpack(bytes, files, most, |n| !n.starts_with("a/one"));
        let names: Vec<String> = get(&bytes, 9, 99).unwrap().into_iter().map(|f| f.0).collect();
        // Who writes them down has to look where the names lead. This only says what stands there.
        assert_eq!(names, ["a/two.txt", "../out.txt"]);
        assert_eq!(get(&bytes, 2, 3).unwrap()[0].1, b"22");
        assert!(get(&bytes, 1, 99).unwrap_err().message.contains("more than 1 files"));
        assert!(get(&bytes, 9, 2).is_err());
        assert!(get(b"PK or not", 9, 99).unwrap_err().message.contains("no zip file"));
        // A link could lead anywhere.
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.add_symlink("link", "/etc/passwd", zip::write::SimpleFileOptions::default()).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert!(unpack(&bytes, 9, 99, |_| true).unwrap().is_empty());
    }

    #[test]
    fn office_files() {
        let docx = zipped(&[(
            "word/document.xml",
            "<w:document><w:p><w:r><w:t>Hello</w:t></w:r><w:r><w:t xml:space=\"preserve\"> A &amp; B</w:t></w:r></w:p><w:p><w:r><w:t>Two</w:t><w:tab/><w:t>x</w:t></w:r></w:p></w:document>",
        )]);
        assert_eq!(extract("a.docx", docx).unwrap(), "Hello A & B\nTwo\tx");
        let xlsx = zipped(&[
            ("xl/workbook.xml", "<workbook><sheets><sheet name=\"Prices\" sheetId=\"1\"/></sheets></workbook>"),
            ("xl/sharedStrings.xml", "<sst><si><t>Tea</t></si><si><r><t>Cof</t></r><r><t>fee</t></r></si></sst>"),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><sheetData><row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"C1\"><v>4.5</v></c></row><row r=\"2\"><c r=\"A2\" t=\"s\"><v>1</v></c></row></sheetData></worksheet>",
            ),
        ]);
        assert_eq!(extract("a.xlsx", xlsx).unwrap(), "--- Sheet Prices ---\nTea\t\t4.5\nCoffee");
        let pptx = zipped(&[
            ("ppt/slides/slide10.xml", "<a:p><a:t>Ten</a:t></a:p>"),
            ("ppt/slides/slide2.xml", "<a:p><a:t>Two</a:t></a:p>"),
        ]);
        assert_eq!(extract("a.pptx", pptx).unwrap(), "--- Slide 2 ---\nTwo\n\n--- Slide 10 ---\nTen");
        let odt = zipped(&[(
            "content.xml",
            "<office:text><text:h>Top</text:h><text:p>One<text:s/>two</text:p></office:text>",
        )]);
        assert_eq!(extract("a.odt", odt).unwrap(), "Top\nOne two");
        assert!(extract("a.docx", b"not a zip".to_vec()).is_err());
    }

    #[test]
    fn a_small_pdf() {
        // Written by hand: one page, one font, two words.
        let content = "BT /F1 24 Tf 72 700 Td (Hello PDF) Tj ET";
        let parts = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut places = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            places.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{part}\nendobj\n", i + 1));
        }
        let table = pdf.len();
        pdf.push_str("xref\n0 6\n0000000000 65535 f \n");
        places.iter().for_each(|p| pdf.push_str(&format!("{p:010} 00000 n \n")));
        pdf.push_str(&format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{table}\n%%EOF"));
        assert_eq!(extract("a.pdf", pdf.into_bytes()).unwrap(), "Hello PDF");
        assert!(extract("a.pdf", b"%PDF-1.4 broken".to_vec()).is_err());
    }
}
