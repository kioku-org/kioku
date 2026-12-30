//! Read only package-local OOXML parts. Relationship targets never reach
//! the filesystem or network, and the total read budget includes repeats.
use anyhow::{ensure, Context, Result};
use quick_xml::{
    events::{BytesStart, Event},
    Reader,
};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};
use zip::ZipArchive;

struct Deck<'a> {
    archive: ZipArchive<Cursor<&'a [u8]>>,
    remaining: u64,
}

impl Deck<'_> {
    fn part(&mut self, name: &str) -> Result<String> {
        let mut text = String::new();
        let file = self.archive.by_name(name)?;
        file.take(self.remaining + 1).read_to_string(&mut text)?;
        self.remaining = self
            .remaining
            .checked_sub(text.len() as u64)
            .context("presentation exceeds read limit")?;
        Ok(text)
    }
}

fn attr(node: &BytesStart<'_>, key: &str) -> Result<String> {
    let attribute = node
        .try_get_attribute(key)?
        .context("missing presentation attribute")?;
    Ok(quick_xml::escape::unescape(std::str::from_utf8(&attribute.value)?)?.into_owned())
}

fn relations(xml: &str) -> Result<HashMap<String, String>> {
    let mut xml = Reader::from_str(xml);
    let mut links = HashMap::new();
    loop {
        match xml.read_event()? {
            Event::Start(e) | Event::Empty(e)
                if e.local_name().as_ref() == b"Relationship"
                    && e.try_get_attribute("TargetMode")?.is_none() =>
            {
                links.insert(attr(&e, "Id")?, attr(&e, "Target")?);
            }
            Event::Eof => return Ok(links),
            _ => (),
        }
    }
}

/// Preserve presentation order, which can differ from slide filenames.
fn slide_order(xml: &str, links: &HashMap<String, String>) -> Result<Vec<String>> {
    let mut xml = Reader::from_str(xml);
    let mut slides = Vec::new();
    loop {
        match xml.read_event()? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"sldId" => {
                let target = links.get(&attr(&e, "r:id")?).context("unknown slide")?;
                let file = target
                    .trim_start_matches("/ppt/")
                    .strip_prefix("slides/")
                    .context("unexpected slide location")?;
                ensure!(!file.contains('/'), "invalid slide path");
                slides.push(file.to_owned());
            }
            Event::Eof => return Ok(slides),
            _ => (),
        }
    }
}

#[derive(PartialEq, Eq)]
enum Part {
    Slide,
    Notes,
    Chart,
}

fn extract_lines(xml: &str, part: Part) -> Result<Vec<String>> {
    let mut reader = Reader::from_str(xml);
    let mut lines = Vec::new();
    let mut text = String::new();
    let mut in_text = false;
    let mut in_row = false;
    let mut selected = part == Part::Slide;
    loop {
        match reader.read_event()? {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"ph" if part == Part::Notes => {
                    selected = attr(&e, "type").is_ok_and(|t| t == "body")
                }
                b"title" if part == Part::Chart => selected = true,
                b"tr" => in_row = true,
                b"t" => in_text = true,
                _ => (),
            },
            Event::Text(e) if selected && in_text => text.push_str(&e.unescape()?),
            Event::CData(e) if selected && in_text => text.push_str(std::str::from_utf8(&e)?),
            Event::End(e) => match e.local_name().as_ref() {
                b"t" => in_text = false,
                b"sp" if part == Part::Notes => selected = false,
                b"title" if part == Part::Chart => selected = false,
                b"tc" => text.push('\t'),
                b"p" if in_row => (),
                b"p" | b"tr" => {
                    in_row = false;
                    if !text.trim().is_empty() {
                        lines.push(text.trim_end().to_owned());
                    }
                    text.clear();
                }
                _ => (),
            },
            Event::Eof => return Ok(lines),
            _ => (),
        }
    }
}

pub fn extract_text_from_bytes(data: &[u8]) -> Result<String> {
    let mut deck = Deck {
        archive: ZipArchive::new(Cursor::new(data))?,
        remaining: 100 * 1024 * 1024,
    };
    let links = relations(&deck.part("ppt/_rels/presentation.xml.rels")?)?;
    let slides = slide_order(&deck.part("ppt/presentation.xml")?, &links)?;
    let mut lines = Vec::new();
    for (index, file) in slides.iter().enumerate() {
        lines.push(format!("--- Slide {} ---", index + 1));
        lines.extend(extract_lines(
            &deck.part(&format!("ppt/slides/{file}"))?,
            Part::Slide,
        )?);
        let rels = format!("ppt/slides/_rels/{file}.rels");
        if matches!(
            deck.archive.by_name(&rels),
            Err(zip::result::ZipError::FileNotFound)
        ) {
            continue;
        }
        let links = relations(&deck.part(&rels)?)?;
        let mut targets: Vec<_> = links.values().collect();
        targets.sort();
        for target in targets {
            let path = target.trim_start_matches("../").trim_start_matches("/ppt/");
            let (part, label) = if path.starts_with("notesSlides/") {
                (Part::Notes, "Notes")
            } else if path.starts_with("charts/") {
                (Part::Chart, "Chart")
            } else {
                continue;
            };
            let text = extract_lines(&deck.part(&format!("ppt/{path}"))?, part)?.join("\n");
            if !text.is_empty() {
                lines.push(format!("[{label}: {text}]"));
            }
        }
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_text_and_tables_in_order() {
        let text =
            extract_text_from_bytes(include_bytes!("../../tests/fixtures/sample.pptx")).unwrap();
        assert_eq!(text, "--- Slide 1 ---\nTest Presentation\nFirst bullet point\nSecond bullet point\n--- Slide 2 ---\nName\tValue\nFoo\tBar");
    }

    #[test]
    fn reads_only_chart_title_and_speaker_notes() {
        let chart = "<title><p><t>Revenue &amp; costs</t></p></title><p><t>ignore</t></p>";
        assert_eq!(
            extract_lines(chart, Part::Chart).unwrap(),
            ["Revenue & costs"]
        );
        let notes = r#"<sp><ph type="body"/><p><t>Speaker notes</t></p></sp><sp><ph type="sldNum"/><p><t>2</t></p></sp>"#;
        assert_eq!(
            extract_lines(notes, Part::Notes).unwrap(),
            ["Speaker notes"]
        );
    }
}
