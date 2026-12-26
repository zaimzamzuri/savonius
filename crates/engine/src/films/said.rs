//! What models are asked about a film: what can be seen in its scenes, and its lines in another language. The stills and the
//! words may go wherever those of its chat may.

use super::{Film, Lines, Opened};
use crate::desk::Desk;
use crate::gateway::Order;
use crate::router::Job;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use domain::chat::{ChatRequest, Message, Part};
use domain::task::{Complexity, TaskKind};
use domain::tokens::estimate_text;
use film::lines::shown;
use film::{Cut, ffmpeg, run};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use tools::{Failure, Result};

/// Lines that are translated at once. With many more small models begin to lose some.
const LINES: usize = 40;

/// "12: Hello" for each line, whatever a model puts around it.
fn numbered(text: &str, most: usize) -> BTreeMap<usize, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches(['-', '*', '#', ' ']);
        let digits = line.find(|c: char| !c.is_ascii_digit()).unwrap_or(line.len());
        let Some(n) = line[..digits].parse::<usize>().ok().filter(|n| (1..=most).contains(n)) else { continue };
        let said = line[digits..].trim_start_matches(['*', ':', '.', ')', '|', ' ']).trim();
        if !said.is_empty() {
            out.entry(n).or_insert_with(|| said.to_string());
        }
    }
    out
}

/// The lines of the film that nobody has written in this language yet, with what is said in them.
fn missing(cut: &Cut, o: &Opened, language: &str) -> Vec<(String, String)> {
    let files = o.files();
    let mut spoken: Vec<String> = files.iter().filter_map(|f| f.spoken.as_ref()).map(|s| s.language.clone()).collect();
    spoken.sort();
    spoken.dedup();
    let mut asked = vec![language.to_string()];
    asked.extend(spoken);
    let mut out: Vec<(String, String)> = Vec::new();
    for line in shown(cut, &files, &asked) {
        let said = line.says[1..].iter().find(|s| !s.trim().is_empty());
        if let Some(said) = said.filter(|_| line.says[0].trim().is_empty())
            && !out.iter().any(|(name, _)| *name == line.line)
        {
            // What is left of a line after a cut is not all of it, and the rest may come back.
            let whole = film::lines::line_of(&line.line, &files).and_then(|(f, n)| Some(f.spoken.as_ref()?.text(n)));
            out.push((line.line, whole.filter(|w| !w.is_empty()).unwrap_or_else(|| said.clone())));
        }
    }
    out
}

impl Desk {
    fn film_job(&self, film: &Film, kind: TaskKind) -> Result<Job> {
        let around = film.conversation_id.as_ref().map(|id| self.job_around(&self.chats.get(id)?)).transpose();
        let around = around.map_err(super::faulty)?.unwrap_or_default();
        Ok(Job { kind, complexity: Complexity::Low, ..around })
    }

    async fn ask_about_film(
        &self,
        film: &Film,
        kind: TaskKind,
        request: ChatRequest,
        cancel: &CancellationToken,
    ) -> Result<String> {
        let mut order = Order::new(request, self.film_job(film, kind)?, "film");
        order.conversation_id.clone_from(&film.conversation_id);
        order.quiet = true;
        order.wait = i64::from(self.settings.get().routing.max_wait_seconds) * 1_000;
        order.cancel = cancel.clone();
        let answer = self.gateway.ask(order, &|_| {}).await.map_err(|e| Failure::failed(e.message))?;
        Ok(answer.response.message.text().trim().to_string())
    }

    /// Has a model that can see pictures write down what each scene of a file shows. What it has seen is kept at once, so
    /// nothing is lost when somebody stops it.
    pub(super) async fn look_at_scenes(
        self: &Arc<Self>,
        film: &str,
        letter: &str,
        cancel: &CancellationToken,
        told: &(dyn Fn(f64) + Send + Sync),
    ) -> Result<()> {
        let opened = self.films.open(film)?;
        let facts = &opened.source(letter)?.facts;
        let blind: Vec<usize> = (0..facts.scenes.len()).filter(|n| facts.scenes[*n].seen.is_empty()).collect();
        let (ffmpeg_program, _) = self.films.media.cutter()?;
        let folder = self.films.folder(film, letter);
        let all = blind.len().max(1) as f64;
        for (done, rows) in blind.chunks(ffmpeg::ROWS).enumerate() {
            told((done * ffmpeg::ROWS) as f64 / all);
            let scenes: Vec<_> = rows.iter().map(|n| facts.scenes[*n].clone()).collect();
            let sheet = {
                let _turn = self.films.my_turn(cancel).await?;
                run::run(&ffmpeg_program, ffmpeg::sheet(&scenes), &folder, cancel, &|_| {}).await?;
                std::fs::read(folder.join(ffmpeg::SHEET)).map_err(|e| Failure::failed(e.to_string()))?
            };
            let mut question = Message::user(format!("Rows: {}", rows.len()));
            question.parts.push(Part::Image { mime: "image/jpeg".into(), data: STANDARD.encode(sheet) });
            let system = self.words().texts.fill("film_look", &[("rows", &rows.len().to_string())]);
            let request = ChatRequest {
                messages: vec![Message::system(system), question],
                max_output_tokens: Some(150 * rows.len() as u32 + 150),
                ..Default::default()
            };
            let answer = self.ask_about_film(&opened.film, TaskKind::Vision, request, cancel).await?;
            let seen = ffmpeg::read_seen(&answer, rows.len());
            if seen.iter().all(|s| s.0.is_empty()) {
                return Err(Failure::failed(
                    "The model did not say what it sees. Try another one that can see pictures.",
                ));
            }
            self.films.note(film, letter, |s| {
                for (scene, (text, focus)) in scenes.iter().zip(seen) {
                    let same = |other: &&mut film::cut::Scene| (other.from, other.to) == (scene.from, scene.to);
                    if let Some(old) = s.facts.scenes.iter_mut().find(same) {
                        (old.seen, old.focus) = (text, focus);
                    }
                }
            })?;
            self.films.hub.changed("films");
        }
        Ok(())
    }

    /// Writes the lines of the film in these languages, as far as they are missing. They are given back and not kept, so
    /// that they become one step with whatever they are for.
    pub(super) async fn translate_film(
        &self,
        film: &str,
        languages: &[String],
        cancel: &CancellationToken,
        told: &(dyn Fn(f64) + Send + Sync),
    ) -> Result<Lines> {
        let opened = self.films.open(film)?;
        let mut out = Lines::new();
        if !opened.sources.iter().any(|s| s.facts.spoken.is_some()) {
            return Err(Failure::invalid(
                "What is said is not written down yet, so there is nothing to translate. Write down the words first.",
            ));
        }
        for (at, language) in languages.iter().enumerate() {
            let missing = missing(&opened.cut, &opened, language);
            let batches = missing.len().div_ceil(LINES).max(1) as f64;
            let mut texts = BTreeMap::new();
            for (n, batch) in missing.chunks(LINES).enumerate() {
                told((at as f64 + n as f64 / batches) / languages.len() as f64);
                let mut left: Vec<&(String, String)> = batch.iter().collect();
                // A small model leaves one out now and then. It gets those once more.
                for _ in 0..2 {
                    let list: Vec<String> =
                        left.iter().enumerate().map(|(n, l)| format!("{}: {}", n + 1, l.1)).collect();
                    let list = list.join("\n");
                    let request = ChatRequest {
                        messages: vec![
                            Message::system(self.words().texts.fill("film_translate", &[("language", language)])),
                            Message::user(&list),
                        ],
                        max_output_tokens: Some(estimate_text(&list) * 4 + 300),
                        ..Default::default()
                    };
                    let answer = self.ask_about_film(&opened.film, TaskKind::Writing, request, cancel).await?;
                    let said = numbered(&answer, left.len());
                    let mut rest = Vec::new();
                    for (n, line) in left.into_iter().enumerate() {
                        match said.get(&(n + 1)) {
                            Some(text) => {
                                texts.insert(line.0.clone(), text.clone());
                            }
                            None => rest.push(line),
                        }
                    }
                    left = rest;
                    if left.is_empty() {
                        break;
                    }
                }
                if left.len() * 2 > batch.len() {
                    return Err(Failure::failed(format!(
                        "The model did not translate the lines into \"{language}\". Try another one."
                    )));
                }
            }
            out.insert(language.clone(), texts);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_lines_are_read_however_they_are_written() {
        let text = "Here you are:\n1: Helo\n**2:** Apa khabar?\n- 3. Selamat 5 pagi\n3: again\n7: too many\n4:\n";
        let read = numbered(text, 4);
        let all: Vec<(usize, &str)> = read.iter().map(|(n, t)| (*n, t.as_str())).collect();
        assert_eq!(all, [(1, "Helo"), (2, "Apa khabar?"), (3, "Selamat 5 pagi")]);
    }
}
