//! The programs that do the work: which of their builds is here, bringing one, and taking it away again.

use super::{Media, faulty, stopped};
use crate::local_models::{Progress, Work};
use local::fetch::Word;
use local::machine::Machine;
use local::media::{Makes, backend_of, devices, runs};
use local::program::{Build, Builds, Installed};
use local::server::{self, Program};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

/// One program makes what can be seen, another one what can be heard, and the third one cuts videos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Pictures,
    Sounds,
    Films,
}

impl Side {
    pub const ALL: [Self; 3] = [Self::Pictures, Self::Sounds, Self::Films];

    pub fn of(makes: Makes) -> Self {
        if makes.is_heard() { Self::Sounds } else { Self::Pictures }
    }
    pub fn word(self) -> &'static str {
        match self {
            Self::Pictures => "pictures",
            Self::Sounds => "sounds",
            Self::Films => "films",
        }
    }
    /// The page of the window that brings it.
    fn page(self) -> &'static str {
        if self == Self::Films { "Video editor" } else { "Media" }
    }
    /// The setting that says which build is there.
    pub(crate) fn setting(self) -> String {
        format!("media.{}", self.word())
    }
}

/// A program that is here and ready.
#[derive(Clone)]
pub(super) struct Engine {
    pub(super) program: Program,
    pub(super) backend: String,
    pub(super) device: u32,
    build: String,
    name: String,
    devices: Vec<String>,
}

#[derive(Clone, Default)]
pub(super) enum Standing {
    #[default]
    Missing,
    /// It belongs to an earlier version of this app.
    Old(String),
    Ready(Engine),
}

/// What is written down about the build that is here.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Noted {
    build: String,
    version: String,
    devices: Vec<String>,
    /// The number of the best of them.
    device: u32,
}

impl Media {
    pub(super) fn builds(&self, side: Side) -> &Builds {
        let shop = self.local.workshop();
        match side {
            Side::Pictures => &shop.pictures,
            Side::Sounds => &shop.sounds,
            Side::Films => &shop.films,
        }
    }

    pub(super) fn root(&self, side: Side) -> PathBuf {
        self.data.join(&self.builds(side).title)
    }

    fn program_of(&self, there: Installed) -> Program {
        self.stand_in.clone().unwrap_or(Program { exe: there.program, ..Default::default() })
    }

    pub(super) fn find_engine(&self, side: Side) -> Standing {
        let Some(noted) = self.local.noted::<Noted>(&side.setting()) else { return Standing::Missing };
        let builds = self.builds(side);
        let build = builds.builds.iter().find(|b| b.id == noted.build);
        match build.and_then(|b| builds.installed(&self.root(side), b).map(|there| (b, there))) {
            Some((build, there)) => Standing::Ready(Engine {
                program: self.program_of(there),
                backend: backend_of(&build.id).into(),
                device: noted.device,
                build: build.id.clone(),
                name: build.name.clone(),
                devices: noted.devices,
            }),
            None if noted.version != builds.version => Standing::Old(noted.version),
            None => Standing::Missing,
        }
    }

    pub(super) fn engine(&self, side: Side) -> Result<Engine> {
        let s = self.state();
        let what = Failure::new;
        match &s.standing[side as usize] {
            Standing::Ready(engine) => Ok(engine.clone()),
            _ if s.work[side as usize].is_some() => {
                Err(Failure::failed("The program for it is being installed right now. Try again when that is done."))
            }
            Standing::Old(_) => Err(what(
                FailureKind::NotFound,
                format!(
                    "This version of the app needs a newer program for it. One click on the page {} brings it.",
                    side.page()
                ),
            )),
            Standing::Missing => Err(what(
                FailureKind::NotFound,
                format!("The program that makes it is not here yet. One click on the page {} brings it.", side.page()),
            )),
        }
    }

    /// Why this program cannot come to this computer, if the user can change that.
    fn lacks(&self, side: Side, machine: &Machine) -> Option<String> {
        let version = self.builds(side).wants_macos(machine)?;
        let what = match side {
            Side::Pictures => "Pictures and videos",
            Side::Sounds => "Music and sounds",
            Side::Films => "Cutting videos",
        };
        Some(format!(
            "{what} need macOS {version} or newer. Every Mac with a chip by Apple can have it for free: open System Settings > General > Software Update."
        ))
    }

    /// Nothing is brought here that could not be used afterwards.
    pub(super) async fn check(&self, side: Side) -> Result<()> {
        self.lacks(side, &self.local.machine(false).await).map_or(Ok(()), |why| Err(Failure::refused(why)))
    }

    /// Whether there is such a build at all.
    pub fn knows_build(&self, side: Side, id: &str) -> bool {
        self.builds(side).builds.iter().any(|b| b.id == id)
    }

    /// Brings one of the programs here. It goes on by itself, and the page shows how it stands.
    pub fn install(self: &Arc<Self>, side: Side) -> Result<()> {
        let (at, cancel) = (side as usize, self.closed.child_token());
        {
            let mut s = self.state();
            if s.work[at].is_some() {
                return Err(Failure::refused("It is already being installed."));
            }
            s.problems[at] = None;
            s.work[at] = Some(Work { name: String::new(), size: 0, progress: Progress::new(), cancel: cancel.clone() });
        }
        self.hub.changed("media");
        let me = self.clone();
        tokio::spawn(async move {
            let result = me.put_in_place(side, &cancel).await;
            let standing = me.find_engine(side);
            {
                let mut s = me.state();
                s.work[at] = None;
                s.standing[at] = standing;
                if let Err(e) = result
                    && e.kind != FailureKind::Cancelled
                {
                    tracing::warn!("{} was not installed: {}", me.builds(side).title, e.message);
                    s.problems[at] = Some(e.message);
                }
            }
            me.hub.changed("media");
        });
        Ok(())
    }

    pub fn stop_installing(&self, side: Side) {
        if let Some(work) = &self.state().work[side as usize] {
            work.cancel.cancel();
        }
    }

    /// Takes the first build that really runs here. One for a graphics card also has to find the card.
    async fn put_in_place(&self, side: Side, cancel: &CancellationToken) -> Result<()> {
        let _alone = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(stopped()),
            alone = self.installing.lock() => alone,
        };
        let machine = self.local.machine(true).await;
        if let Some(why) = self.lacks(side, &machine) {
            return Err(Failure::failed(why));
        }
        let (all, root) = (self.builds(side), self.root(side));
        let wish = self.settings.get().media.build(side).to_string();
        let builds: Vec<&Build> = match wish.as_str() {
            "auto" => all.fitting(&machine),
            id => all.builds.iter().filter(|b| b.id == id).collect(),
        };
        let title = &all.title;
        let mut last = Failure::failed(format!(
            "There is no {title} for this computer. It needs Windows on an Intel or AMD processor, or a Mac with an M1 or newer."
        ));
        for build in builds {
            let progress = {
                let mut s = self.state();
                let Some(work) = &mut s.work[side as usize] else { return Err(stopped()) };
                work.name.clone_from(&build.name);
                work.size = build.size();
                work.progress = Progress::new();
                work.progress.clone()
            };
            let told = |word: Word| {
                if progress.hear(&word) {
                    self.hub.changed("media");
                }
            };
            // When a download fails, the next build would fail in the same way.
            let there = all.install(build, &root, &self.fetch, cancel, &told).await?;
            let program = self.program_of(there);
            let found = match side {
                Side::Films => runs(&program, title).await.map(|()| (vec![], 0)),
                _ => devices(&program, title).await,
            };
            match found {
                Ok((found, _)) if build.needs_card() && found.is_empty() => {
                    last = Failure::failed(format!(
                        "{title} runs, but it does not find the graphics card. A newer driver from the maker of the card usually helps. This was the build \"{}\".",
                        build.name
                    ));
                }
                Ok((devices, device)) => {
                    if cancel.is_cancelled() {
                        return Err(stopped());
                    }
                    let noted = Noted { build: build.id.clone(), version: all.version.clone(), devices, device };
                    self.local.note(&side.setting(), &noted)?;
                    all.tidy(&root, Some(&all.name_of(build)));
                    tracing::info!("{title} {} is installed: {}, {:?}", noted.version, build.name, noted.devices);
                    return Ok(());
                }
                Err(e) => {
                    // Every build needs that part, so the next one would come for nothing.
                    let all_the_same = e.message.contains(server::RUNTIME);
                    last = Failure::failed(format!(
                        "{title} does not run here (the build \"{}\"). {}",
                        build.name, e.message
                    ));
                    if all_the_same {
                        break;
                    }
                }
            }
        }
        Err(last)
    }

    /// Takes a program away again. The models stay, and so does what was made.
    pub async fn uninstall(&self, side: Side) -> Result<()> {
        if self.state().work[side as usize].is_some() {
            return Err(Failure::refused("It is being installed right now. Stop that first."));
        }
        if self.waiting()?.iter().any(|p| p.makes != Makes::Speech && Side::of(p.makes) == side) {
            return Err(Failure::refused("Something is still to be made with it. Stop that first."));
        }
        let forget = "DELETE FROM settings WHERE key = ?1";
        self.db.write(|tx| Ok(tx.execute(forget, [side.setting()])?)).map_err(faulty)?;
        let (builds, root) = (self.builds(side).clone(), self.root(side));
        let work = tokio::task::spawn_blocking(move || {
            builds.tidy(&root, None);
            let _ = std::fs::remove_dir_all(root.join("downloads"));
        });
        let _ = work.await;
        let standing = self.find_engine(side);
        {
            let mut s = self.state();
            (s.standing[side as usize], s.problems[side as usize]) = (standing, None);
        }
        self.hub.changed("media");
        Ok(())
    }

    /// FFmpeg, and the program beside it that says what is in a file.
    pub(crate) fn cutter(&self) -> Result<(Program, Program)> {
        let ffmpeg = self.engine(Side::Films)?.program;
        if self.stand_in.is_some() {
            return Ok((ffmpeg.clone(), ffmpeg));
        }
        let name = format!("ffprobe{}", std::env::consts::EXE_SUFFIX);
        let probe = Program { exe: ffmpeg.exe.with_file_name(name), ..ffmpeg.clone() };
        Ok((ffmpeg, probe))
    }

    pub(super) fn engine_view(&self, side: Side, machine: &Machine) -> Value {
        let (all, at) = (self.builds(side), side as usize);
        let fitting: Vec<&str> = all.fitting(machine).iter().map(|b| b.id.as_str()).collect();
        let choices = all.builds.iter().map(|b| {
            json!({ "id": b.id, "name": b.name, "size": b.size(), "card": b.needs_card(), "fits": fitting.contains(&b.id.as_str()) })
        });
        let choices: Vec<Value> = choices.collect();
        let s = self.state();
        let (state, there, old) = match &s.standing[at] {
            Standing::Missing => ("missing", None, None),
            Standing::Old(version) => ("old", None, Some(version)),
            Standing::Ready(e) => {
                let there =
                    json!({ "build": e.build, "name": e.name, "card": e.backend != "cpu", "devices": e.devices });
                ("ready", Some(there), None)
            }
        };
        json!({
            "title": all.title, "lacks": self.lacks(side, machine), "state": state, "there": there, "old": old, "first": fitting.first(), "choices": choices,
            "version": all.version, "released": all.released, "licence": all.licence, "page": all.page,
            "work": s.work[at].as_ref().map(|w| json!({
                "name": w.name, "size": w.size, "done": w.progress.done.load(Ordering::Relaxed), "waits": w.progress.waits(),
            })),
            "problem": s.problems[at],
        })
    }
}
