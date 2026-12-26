//! What goes on for a film in the background: getting a file ready for cutting, writing down its words, looking at its
//! scenes, translating its lines, and making the finished video.

use super::{Films, Found, Lines, Source, WAVE, stamp, stopped};
use crate::desk::Desk;
use film::ffmpeg::{self, Quality, Render};
use film::lines::line_of;
use film::{Kind, Spoken, Wish, Word, apply, loud, run};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tools::path::{explain, good_name};
use tools::{Failure, FailureKind, Result};

/// The window hears of progress no more often than this.
const BEAT: Duration = Duration::from_millis(400);
/// Making the clips takes so much of the whole time, and joining them the rest.
const CLIPS: f64 = 0.92;
const DONE: &str = "done.mp4";

/// The finished video, as somebody wants it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Export {
    pub folder: String,
    pub name: String,
    pub quality: Quality,
}

/// Something that takes a while.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Task {
    /// The small copy that the window plays, the pauses and the scenes.
    Prepare {
        file: String,
    },
    /// What is said, with the time of every word.
    Words {
        file: String,
        language: String,
    },
    /// What can be seen in the scenes.
    Look {
        file: String,
    },
    /// Subtitles in a language that nobody speaks in it. They are shown as soon as they are there.
    Translate {
        language: String,
    },
    Export(Export),
}

impl Task {
    /// The same work, whatever else was asked for with it.
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Words { file: a, .. }, Self::Words { file: b, .. }) => a == b,
            (Self::Export(_), Self::Export(_)) => true,
            (a, b) => a == b,
        }
    }
}

struct Job {
    id: u64,
    film: String,
    task: Task,
    /// From 0 to 1.
    share: f64,
    told: Instant,
    cancel: CancellationToken,
    done: watch::Receiver<Option<Result<()>>>,
}

/// An address under which the window plays the files of a film.
pub(super) struct Ticket {
    pub key: String,
    pub film: String,
    pub device: Option<String>,
}

#[derive(Default)]
pub(super) struct State {
    jobs: Vec<Job>,
    count: u64,
    /// Why the last work of each kind has come to nothing.
    problems: Vec<(String, Task, String)>,
    pub tickets: Vec<Ticket>,
}

impl State {
    /// What goes on for a film and what went wrong, for the window.
    pub fn shown(&self, film: &str) -> (Vec<Value>, Vec<Value>) {
        let work = self.jobs.iter().filter(|j| j.film == film).map(|j| {
            let mut out = json!(j.task);
            (out["id"], out["share"]) = (json!(j.id), json!(j.share));
            out
        });
        let problems = self.problems.iter().filter(|p| p.0 == film).map(|(_, task, why)| {
            let mut out = json!(task);
            out["why"] = json!(why);
            out
        });
        (work.collect(), problems.collect())
    }
}

/// For whoever waits until something has ended.
pub struct Waits {
    done: watch::Receiver<Option<Result<()>>>,
    /// Set for the one who has begun it.
    cancel: Option<CancellationToken>,
}

impl Waits {
    /// Whoever has begun something and no longer waits for it stops it as well.
    pub async fn end(mut self, cancel: &CancellationToken) -> Result<()> {
        loop {
            let ended = self.done.borrow_and_update().clone();
            if let Some(ended) = ended {
                return ended;
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    if let Some(mine) = &self.cancel {
                        mine.cancel();
                    }
                    return Err(stopped());
                }
                changed = self.done.changed() => if changed.is_err() {
                    return Err(stopped());
                },
            }
        }
    }
}

impl Desk {
    /// Adds a file to a film and gets it ready.
    pub async fn add_to_film(self: &Arc<Self>, film: &str, from: &Found, who: &str) -> Result<(String, String)> {
        let (letter, said) = self.films.add(film, from, who).await?;
        if !self.films.has_copy(film, &letter)? {
            self.film_work(film, Task::Prepare { file: letter.clone() })?;
        }
        Ok((letter, said))
    }

    /// Where a finished video goes if nobody says otherwise: where the last one went, into the project of its chat, or to the
    /// user's other videos.
    pub fn folder_for_videos(&self, film: &str) -> Result<PathBuf> {
        let last = PathBuf::from(&self.settings.get().films.folder);
        if last.is_absolute() && last.is_dir() {
            return Ok(last);
        }
        let chat = self.films.get(film)?.conversation_id.and_then(|id| self.chats.get(&id).ok());
        let project = chat.and_then(|c| c.project_id).and_then(|id| self.projects.get(&id).ok());
        if let Some(folder) = project.map(|p| PathBuf::from(p.root)).filter(|f| f.is_dir()) {
            return Ok(folder);
        }
        let home = std::env::home_dir().unwrap_or_default();
        let videos = home.join(if cfg!(target_os = "macos") { "Movies" } else { "Videos" });
        Ok(if videos.is_dir() { videos } else { home })
    }

    /// Begins with something, or joins whoever has begun already.
    pub fn film_work(self: &Arc<Self>, film: &str, task: Task) -> Result<Waits> {
        let films = &self.films;
        films.get(film)?;
        if let Task::Export(e) = &task {
            e.quality.check().map_err(Failure::invalid)?;
        }
        let (say, done) = watch::channel(None);
        let cancel = films.closed.child_token();
        let id = {
            let mut s = films.state();
            if let Some(job) = s.jobs.iter().find(|j| j.film == film && j.task.is(&task)) {
                return Ok(Waits { done: job.done.clone(), cancel: None });
            }
            s.problems.retain(|p| p.0 != film || !p.1.is(&task));
            s.count += 1;
            let id = s.count;
            s.jobs.push(Job {
                id,
                film: film.into(),
                task: task.clone(),
                share: 0.0,
                told: Instant::now(),
                cancel: cancel.clone(),
                done: done.clone(),
            });
            id
        };
        films.hub.changed("films");
        let (desk, film, mine) = (self.clone(), film.to_string(), cancel.clone());
        tokio::spawn(async move {
            let ended = desk.do_film_work(&film, &task, id, &mine).await;
            {
                let mut s = desk.films.state();
                s.jobs.retain(|j| j.id != id);
                if let Err(e) = &ended
                    && e.kind != FailureKind::Cancelled
                {
                    tracing::warn!("work on a video came to nothing: {}", e.message);
                    s.problems.push((film, task, e.message.clone()));
                }
            }
            let _ = say.send(Some(ended));
            desk.films.hub.changed("films");
        });
        Ok(Waits { done, cancel: Some(cancel) })
    }

    async fn do_film_work(
        self: &Arc<Self>,
        film: &str,
        task: &Task,
        id: u64,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let films = &self.films;
        let told = |share: f64| films.stands(id, share);
        match task {
            Task::Prepare { file } => films.prepare(film, file, cancel, &told).await,
            Task::Words { file, language } => {
                self.film_is_ready(film, file, cancel).await?;
                let ums = self.words().ums.of(language).to_vec();
                films.write_words(film, file, language, &ums, cancel, &told).await
            }
            Task::Look { file } => {
                self.film_is_ready(film, file, cancel).await?;
                self.look_at_scenes(film, file, cancel, &told).await
            }
            Task::Translate { language } => {
                let lines = self.translate_film(film, std::slice::from_ref(language), cancel, &told).await?;
                films.show_language(film, language, &lines)
            }
            Task::Export(wish) => {
                self.film_is_as_seen(film, cancel).await?;
                films.export(film, wish, cancel, &told).await
            }
        }
    }

    /// Comes back when a file can be cut, listened to and looked at.
    pub(super) async fn film_is_ready(
        self: &Arc<Self>,
        film: &str,
        letter: &str,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if self.films.has_copy(film, letter)? {
            return Ok(());
        }
        self.film_work(film, Task::Prepare { file: letter.into() })?.end(cancel).await
    }

    /// Nobody gets a video that they have not seen: where another file has taken the place of one, they look first.
    async fn film_is_as_seen(self: &Arc<Self>, film: &str, cancel: &CancellationToken) -> Result<()> {
        let opened = self.films.open(film)?;
        let mut others = vec![];
        for s in opened.sources.iter().filter(|s| opened.cut.uses(&s.facts.letter) && !self.films.is_same(s)) {
            self.film_is_ready(film, &s.facts.letter, cancel).await?;
            others.push(s.facts.name.as_str());
        }
        if others.is_empty() {
            return Ok(());
        }
        let names = others.join(", ");
        Err(Failure::failed(format!(
            "Another file lies in the place of {names} now, and it was read anew. Look at the video once more, then make it."
        )))
    }
}

/// "What: a film?" becomes "What a film".
fn file_name(name: &str) -> String {
    let bare: String =
        name.chars().map(|c| if c.is_control() || "/\\:<>\"|?*".contains(c) { ' ' } else { c }).collect();
    let bare: String = bare.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(100).collect();
    let bare = bare.trim_end_matches(['.', ' ']);
    let bare = bare.strip_suffix(".mp4").or(bare.strip_suffix(".MP4")).unwrap_or(bare).trim_end_matches(['.', ' ']);
    if bare.is_empty() || !good_name(bare) { "Video".into() } else { bare.into() }
}

/// Moves a finished video to where the user wants it, under a name that is still free there.
fn put_in_place(from: &Path, folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    let mut n = 1;
    let to = loop {
        let path = folder.join(if n == 1 { format!("{name}.mp4") } else { format!("{name} {n}.mp4") });
        // Whoever makes the file holds the name, so nothing is ever written over.
        match std::fs::File::create_new(&path) {
            Ok(_) => break path,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 10_000 => n += 1,
            Err(e) => return Err(e),
        }
    };
    // On another drive it can only be copied.
    let moved = std::fs::rename(from, &to).or_else(|_| std::fs::copy(from, &to).map(|_| ()));
    if let Err(e) = moved {
        let _ = std::fs::remove_file(&to);
        return Err(e);
    }
    Ok(to)
}

/// Says no before the work, and not after it.
fn can_write(folder: &Path) -> Result<()> {
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(Failure::invalid(format!("There is no folder \"{}\". Pick another one.", folder.display())));
    }
    let trial = folder.join(format!("{}.tmp", domain::ids::new_id("trial")));
    let shown = folder.to_string_lossy();
    std::fs::File::create_new(&trial).map_err(|e| Failure::failed(explain(&e, &trial, &shown)))?;
    let _ = std::fs::remove_file(&trial);
    Ok(())
}

type Told<'a> = &'a (dyn Fn(f64) + Send + Sync);

impl Films {
    /// Notes how far it is, and tells the window now and then.
    fn stands(&self, id: u64, share: f64) {
        let due = {
            let mut s = self.state();
            let Some(job) = s.jobs.iter_mut().find(|j| j.id == id) else { return };
            job.share = share.clamp(0.0, 1.0);
            let due = job.told.elapsed() >= BEAT;
            if due {
                job.told = Instant::now();
            }
            due
        };
        if due {
            self.hub.changed("cutting");
        }
    }

    pub fn stop(&self, film: &str, work: u64) {
        if let Some(job) = self.state().jobs.iter().find(|j| j.film == film && j.id == work) {
            job.cancel.cancel();
        }
    }
    pub(super) fn stop_all_of(&self, film: &str) {
        self.state().jobs.iter().filter(|j| j.film == film).for_each(|j| j.cancel.cancel());
    }

    /// Something is being done for a film.
    pub fn is_at_work(&self) -> bool {
        !self.state().jobs.is_empty()
    }
    pub fn close(&self) {
        self.closed.cancel();
    }

    pub(super) fn has_copy(&self, film: &str, letter: &str) -> Result<bool> {
        let opened = self.open(film)?;
        let source = opened.source(letter)?;
        Ok(self.is_same(source) && self.is_here(film, source))
    }

    pub(super) async fn my_turn(&self, cancel: &CancellationToken) -> Result<tokio::sync::MutexGuard<'_, ()>> {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(stopped()),
            turn = self.turn.lock() => Ok(turn),
        }
    }

    /// An empty folder for one piece of work. It is cleared away when the app starts.
    fn work_in(&self, film: &str, what: &str) -> Result<PathBuf> {
        let folder = self.media.at_work_in().join(format!("{film}-{what}"));
        let _ = std::fs::remove_dir_all(&folder);
        let own = |e| Failure::failed(explain(&e, &folder, "The folder for it"));
        std::fs::create_dir_all(&folder).map_err(own)?;
        Ok(folder)
    }

    async fn prepare(&self, film: &str, letter: &str, cancel: &CancellationToken, told: Told<'_>) -> Result<()> {
        let done = self.get_ready(film, letter, cancel, told).await;
        if let Err(e) = &done
            && e.kind != FailureKind::Cancelled
        {
            self.note(film, letter, |s| (s.ready, s.problem) = (false, Some(e.message.clone())))?;
        }
        done
    }

    async fn get_ready(&self, film: &str, letter: &str, cancel: &CancellationToken, told: Told<'_>) -> Result<()> {
        let _turn = self.my_turn(cancel).await?;
        let opened = self.open(film)?;
        let source = opened.source(letter)?;
        let path = self.path_of(source)?;
        let (ffmpeg, _) = self.media.cutter()?;
        let now = stamp(&path).map_err(|e| Failure::failed(format!("{} cannot be read: {e}", source.facts.name)))?;
        let mut facts = source.facts.clone();
        if now != source.stamp {
            // Whatever is known about the old one does not hold for this one.
            facts = self.look_into(&path, &facts.name).await?;
            facts.letter = letter.into();
        }
        let folder = self.folder(film, letter);
        let own = |e| Failure::failed(explain(&e, &folder, "The folder for the video"));
        std::fs::create_dir_all(&folder).map_err(own)?;
        let long = facts.long.max(1) as f64;
        run::run(&ffmpeg, ffmpeg::prepare(&path, &facts), &folder, cancel, &|t| told(t as f64 / long)).await?;
        let (place, sound) = (folder.clone(), facts.sound && facts.kind != Kind::Picture);
        let heard = tokio::task::spawn_blocking(move || {
            if !sound {
                return Ok(loud::Loud::default());
            }
            let heard = loud::listen(BufReader::new(std::fs::File::open(place.join(ffmpeg::SOUND))?))?;
            std::fs::write(place.join(WAVE), &heard.wave)?;
            Ok(heard)
        });
        let heard = heard.await.map_err(|e| Failure::failed(e.to_string()))?.map_err(own)?;
        facts.quiet = heard.quiet;
        if facts.kind == Kind::Video {
            let changes = std::fs::read_to_string(folder.join(ffmpeg::SCENES)).unwrap_or_default();
            let mut scenes = ffmpeg::read_scenes(&changes, facts.long);
            // The copy may only have been gone. Then nobody has to look at the same pictures again.
            for new in &mut scenes {
                if let Some(old) = facts.scenes.iter().find(|s| (s.from, s.to) == (new.from, new.to)) {
                    new.clone_from(old);
                }
            }
            facts.scenes = scenes;
        }
        self.note(film, letter, |s| {
            // Its words may have been written down in the meantime.
            let spoken = if s.stamp == now { s.facts.spoken.take() } else { None };
            s.facts = facts;
            s.facts.spoken = s.facts.spoken.take().or(spoken);
            (s.stamp, s.ready, s.problem) = (now, true, None);
        })
    }

    async fn write_words(
        &self,
        film: &str,
        letter: &str,
        language: &str,
        ums: &[String],
        cancel: &CancellationToken,
        told: Told<'_>,
    ) -> Result<()> {
        let opened = self.open(film)?;
        let facts = &opened.source(letter)?.facts;
        if !facts.sound {
            return Err(Failure::invalid(format!("Nothing is heard in {}, so there are no words.", facts.name)));
        }
        let work = self.work_in(film, "words")?;
        let sound = self.folder(film, letter).join(ffmpeg::SOUND);
        let heard = self.media.write_words(&sound, &facts.quiet, language, &work, cancel, told).await;
        let _ = std::fs::remove_dir_all(&work);
        let words = heard?.into_iter().map(|w| Word { from: w.from, to: w.to, text: w.text, um: false }).collect();
        let spoken = Spoken::new(language, words, &facts.quiet, facts.long, ums);
        // The lines are counted anew, so what was written for the old ones would stand under others.
        let mine = |line: &str| line_of(line, &opened.files()).is_some_and(|(f, _)| f.letter == letter);
        if facts.spoken.is_some() && opened.cut.says.values().flat_map(|all| all.keys()).any(|l| mine(l)) {
            self.change(film, "you", &Lines::new(), |o| {
                let mut cut = o.cut.clone();
                cut.says.values_mut().for_each(|all| all.retain(|line, _| !mine(line)));
                cut.says.retain(|_, all| !all.is_empty());
                Ok((cut, vec![format!("Wrote the words of {} down again", facts.name)]))
            })?;
        }
        self.note(film, letter, |s| s.facts.spoken = Some(spoken))
    }

    /// Puts a language that is there now under the film.
    fn show_language(&self, film: &str, language: &str, lines: &Lines) -> Result<()> {
        self.change(film, "you", lines, |o| {
            let mut show = o.cut.subtitles.show.clone();
            if !show.iter().any(|l| l == language) {
                show.push(language.into());
            }
            apply(&o.cut, &o.files(), &[Wish { act: "subtitles".into(), languages: Some(show), ..Default::default() }])
        })?;
        Ok(())
    }

    async fn export(&self, film: &str, wish: &Export, cancel: &CancellationToken, told: Told<'_>) -> Result<()> {
        let folder = PathBuf::from(wish.folder.trim());
        can_write(&folder)?;
        let _turn = self.my_turn(cancel).await?;
        let work = self.work_in(film, "made")?;
        let made = self.make(film, wish, &work, cancel, told).await;
        let name = file_name(&wish.name);
        let own = |e: std::io::Error| Failure::failed(explain(&e, &folder.join(&name), &format!("{name}.mp4")));
        let made = made.and_then(|()| put_in_place(&work.join(DONE), &folder, &name).map_err(own));
        let _ = std::fs::remove_dir_all(&work);
        self.update(film, "made", Some(&made?.to_string_lossy()))
    }

    /// Makes the video in a folder of the app. FFmpeg does not have to be allowed to write anywhere else for that.
    async fn make(
        &self,
        film: &str,
        wish: &Export,
        work: &Path,
        cancel: &CancellationToken,
        told: Told<'_>,
    ) -> Result<()> {
        let opened = self.open(film)?;
        let (files, mut cut) = (opened.files(), opened.cut);
        cut.tidy(&files);
        if cut.clips.is_empty() {
            return Err(Failure::invalid("There is nothing in the video yet."));
        }
        let path = |s: &Source| if cut.uses(&s.facts.letter) { self.path_of(s) } else { Ok(PathBuf::new()) };
        let paths = opened.sources.iter().map(path).collect::<Result<Vec<PathBuf>>>()?;
        let (ffmpeg, _) = self.media.cutter()?;
        let render = Render { cut: &cut, files: &files, paths: &paths, quality: &wish.quality };
        let own = |e| Failure::failed(explain(&e, work, "The folder for the video"));
        std::fs::write(work.join(ffmpeg::TITLES), render.titles()).map_err(own)?;
        let (all, starts, pictures) = (cut.long() as f64, cut.starts(), render.pictures());
        for (n, clip) in cut.clips.iter().enumerate().filter(|(n, _)| pictures[*n].1 > 0) {
            let told = |t: i64| told((starts[n] + t.min(clip.long())) as f64 / all * CLIPS);
            let args = render.clip(n).map_err(Failure::invalid)?;
            run::run(&ffmpeg, args, work, cancel, &told).await?;
        }
        std::fs::write(work.join(ffmpeg::PARTS), render.parts()).map_err(own)?;
        let args = render.finish(&opened.film.title, Path::new(DONE)).map_err(Failure::invalid)?;
        run::run(&ffmpeg, args, work, cancel, &|t| told(CLIPS + t as f64 / all * (1.0 - CLIPS))).await?;
        if work.join(DONE).is_file() { Ok(()) } else { Err(Failure::failed("FFmpeg made no video.")) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_gets_a_name_that_every_system_takes() {
        for (name, file) in [
            ("What: a film?", "What a film"),
            ("  Holiday.mp4 ", "Holiday"),
            ("...", "Video"),
            ("con", "Video"),
            ("", "Video"),
            ("Kucing 猫", "Kucing 猫"),
        ] {
            assert_eq!(file_name(name), file);
        }
    }

    #[test]
    fn nothing_is_ever_written_over() {
        let folder = local::sample::folder();
        let made = folder.join("made.mp4");
        std::fs::write(folder.join("Film.mp4"), "of the user").unwrap();
        for n in ["Film 2.mp4", "Film 3.mp4"] {
            std::fs::write(&made, "new").unwrap();
            assert_eq!(put_in_place(&made, &folder, "Film").unwrap(), folder.join(n));
        }
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
        assert_eq!((read("Film.mp4").as_str(), read("Film 3.mp4").as_str()), ("of the user", "new"));
        assert!(put_in_place(&folder.join("gone.mp4"), &folder, "Other").is_err());
        assert!(!folder.join("Other.mp4").exists(), "nothing empty is left behind");
        assert!(can_write(&folder).is_ok() && can_write(Path::new("not/whole")).is_err());
        assert!(can_write(&folder.join("missing")).is_err());
    }
}
