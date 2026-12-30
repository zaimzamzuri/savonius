//! What comes from the internet: the programs that run models themselves, and the files of models. One thing after the other, only when the user has
//! asked for it, and all of it can be stopped and goes on later where it was.

use super::{Engine, LocalModels, Standing, engine_setting, faulty, stopped, whose};
use domain::ids::new_id;
use local::advice::Pick;
use local::fetch::{Word, enough_room, is_there, part_of};
use local::huggingface::{Found, Remote, Repo};
use local::library::below;
use local::machine::Machine;
use local::program::{Build, Builds, Installed, Runs};
use local::server::{self, Program};
use local::small::SmallModel;
use local::strata;
use local::{betelgeuse, mlx, openvino};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use store::{optional, params};
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

const MOVED: &str = "These files are not on the page of this model. Look at it again, and choose anew.";
/// The page hears of progress once in this time.
const BEAT: Duration = Duration::from_secs(1);

/// What the user wants to have: a page on Hugging Face, and which of its files.
#[derive(Debug, Clone, Deserialize)]
pub struct Wish {
    pub repo: String,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    #[serde(flatten)]
    pub file: Remote,
    /// It was here before, so it stays when this download is given up.
    pub before: bool,
}

/// A model that is to come.
#[derive(Debug, Clone, Serialize)]
pub struct Download {
    pub id: String,
    pub repo: String,
    pub revision: String,
    pub name: String,
    pub files: Vec<Part>,
    /// "waiting", "stopped" or "failed". The one that is at work waits too, until it is done.
    pub state: String,
    pub problem: Option<String>,
    pub created_at: i64,
}

impl Download {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.file.size).sum()
    }
    fn place(&self, file: &Part) -> String {
        format!("{}/{}", self.repo, file.file.path)
    }
}

/// How far something is. Shown on the page.
#[derive(Clone)]
pub struct Progress {
    pub done: Arc<AtomicU64>,
    last: Arc<Mutex<Option<Instant>>>,
    /// Why nothing comes at the moment.
    waits: Arc<Mutex<Option<String>>>,
}

impl Progress {
    pub(crate) fn new() -> Self {
        Self { done: Arc::default(), last: Arc::default(), waits: Arc::default() }
    }
    pub fn waits(&self) -> Option<String> {
        super::lock(&self.waits).clone()
    }
    /// True when it is time to tell the page.
    pub(crate) fn hear(&self, word: &Word) -> bool {
        let waited = match word {
            Word::There(done) => {
                self.done.store(*done, Ordering::Relaxed);
                super::lock(&self.waits).take().is_some()
            }
            Word::Waits(why) => super::lock(&self.waits).replace(why.message.clone()).as_ref() != Some(&why.message),
        };
        let mut last = super::lock(&self.last);
        let due = waited || last.is_none_or(|at| at.elapsed() >= BEAT);
        if due {
            *last = Some(Instant::now());
        }
        due
    }
}

/// The download that is at work.
pub struct Active {
    pub id: String,
    /// Its files, below the folder for models.
    pub places: Vec<String>,
    pub progress: Progress,
    pub begun: Instant,
    /// What was there when it began: only what came since then says how fast it is.
    pub at_first: Arc<AtomicU64>,
    cancel: CancellationToken,
}

/// The installation that is at work.
pub struct Work {
    pub name: String,
    pub size: u64,
    pub progress: Progress,
    pub(crate) cancel: CancellationToken,
}

/// The entry in the settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Noted {
    build: String,
    version: String,
    devices: Vec<String>,
}

impl LocalModels {
    // The programs ----------------------------------------------------------------------------------

    /// None: this program is not for this computer.
    pub(super) fn builds(&self, runs: Runs) -> Option<&Builds> {
        match runs {
            Runs::Llama => Some(&self.builds),
            Runs::Strata => self.strata.as_ref().map(|s| &s.program),
            Runs::Betelgeuse => self.betelgeuse.as_ref(),
            _ => self.other.as_ref().filter(|o| o.models.runs == runs).map(|o| &o.program),
        }
    }

    pub(super) fn root(&self, runs: Runs) -> PathBuf {
        self.data.join(match runs {
            Runs::Llama => "llama.cpp",
            Runs::Mlx => "mlx",
            Runs::OpenVino => "openvino",
            Runs::Strata => "strata",
            Runs::Betelgeuse => "betelgeuse",
        })
    }

    /// Where Strata keeps its engines and whatever it writes down.
    pub(super) fn strata_state(&self) -> PathBuf {
        self.root(Runs::Strata).join("state")
    }

    fn program_of(&self, runs: Runs, there: Installed) -> Result<Program> {
        match runs {
            Runs::Llama => {
                let own = Program { exe: there.program, ..Default::default() };
                Ok(self.stand_in.program.clone().unwrap_or(own))
            }
            Runs::Strata => match (&self.stand_in.strata, &self.strata) {
                (Some((_, server, _)), _) => Ok(server.clone()),
                (None, of) => strata::program(
                    &there,
                    &self.strata_state(),
                    of.as_ref().map(|s| s.feed.as_str()).unwrap_or_default(),
                ),
            },
            Runs::Betelgeuse => {
                Ok(self.stand_in.betelgeuse.as_ref().map_or_else(|| betelgeuse::program(there), |(_, p)| p.clone()))
            }
            _ if let Some((_, program)) = &self.stand_in.other => Ok(program.clone()),
            Runs::Mlx => mlx::program(&there),
            Runs::OpenVino => openvino::program(&there),
        }
    }

    pub(super) fn find_engine(&self, runs: Runs) -> Standing {
        let Some(builds) = self.builds(runs) else { return Standing::Missing };
        if let (Runs::Llama, Some(program), None) = (runs, &self.stand_in.program, &self.stand_in.builds) {
            return Standing::Ready(Engine {
                program: program.clone(),
                build: "pretend".into(),
                name: "Pretend".into(),
                card: true,
                devices: vec!["Pretend RTX (12 GB)".into()],
                mark: "pretend".into(),
            });
        }
        let noted = self.db.setting::<Noted>(engine_setting(runs)).unwrap_or_else(|e| {
            tracing::error!("which {} is there: {e}", runs.title());
            None
        });
        let Some(noted) = noted else { return Standing::Missing };
        let build = builds.builds.iter().find(|b| b.id == noted.build);
        match build.and_then(|b| builds.installed(&self.root(runs), b).map(|there| (b, there))) {
            Some((build, there)) => match self.program_of(runs, there) {
                Ok(program) => Standing::Ready(Engine {
                    program,
                    build: build.id.clone(),
                    name: build.name.clone(),
                    card: build.needs_card(),
                    devices: noted.devices,
                    mark: builds.name_of(build),
                }),
                Err(e) => {
                    tracing::error!("{}: {}", runs.title(), e.message);
                    Standing::Missing
                }
            },
            None if noted.version != builds.version => Standing::Old(noted.version),
            None => Standing::Missing,
        }
    }

    /// Brings one of the programs here. It goes on by itself, and the page shows how it stands.
    pub fn install(self: &Arc<Self>, runs: Runs) -> Result<()> {
        self.not_now()?;
        let title = runs.title();
        if self.builds(runs).is_none() {
            return Err(Failure::refused(whose(runs)));
        }
        let cancel = self.closed.child_token();
        {
            let mut s = self.state();
            let motor = s.motor_mut(runs);
            if motor.work.is_some() {
                return Err(Failure::refused(format!("{title} is already being installed.")));
            }
            motor.problem = None;
            let (name, progress) = (String::new(), Progress::new());
            motor.work = Some(Work { name, size: 0, progress, cancel: cancel.clone() });
        }
        self.publish();
        let me = self.clone();
        tokio::spawn(async move {
            let result = me.put_in_place(runs, &cancel).await;
            let standing = me.find_engine(runs);
            {
                let mut s = me.state();
                let motor = s.motor_mut(runs);
                motor.work = None;
                motor.standing = standing;
                if let Err(e) = result
                    && e.kind != FailureKind::Cancelled
                {
                    tracing::warn!("{title} was not installed: {}", e.message);
                    motor.problem = Some(e.message);
                }
            }
            me.publish();
        });
        Ok(())
    }

    /// Whether there is such a build of llama.cpp at all. Of the others the right one is always taken.
    pub fn knows_build(&self, id: &str) -> bool {
        self.builds.builds.iter().any(|b| b.id == id)
    }

    pub fn stop_installing(&self, runs: Runs) {
        if let Some(work) = &self.state().motor(runs).work {
            work.cancel.cancel();
        }
    }

    /// Takes the first build that really runs here. One for a graphics card also has to find the card.
    async fn put_in_place(self: &Arc<Self>, runs: Runs, cancel: &CancellationToken) -> Result<()> {
        let machine = self.machine(true).await;
        let title = runs.title();
        let mut last = Failure::failed(whose(runs));
        let Some(all) = self.builds(runs) else { return Err(last) };
        if let Some(why) = self.lacks(runs, &machine) {
            return Err(Failure::failed(why));
        }
        let wish = match runs {
            Runs::Llama => self.settings.get().local.build.clone(),
            _ => "auto".into(),
        };
        let builds: Vec<Build> = match wish.as_str() {
            "auto" => all.fitting(&machine).into_iter().cloned().collect(),
            id => all.builds.iter().filter(|b| b.id == id).cloned().collect(),
        };
        for build in builds {
            let progress = {
                let mut s = self.state();
                let Some(work) = &mut s.motor_mut(runs).work else { return Err(stopped()) };
                work.name.clone_from(&build.name);
                work.size = build.size();
                work.progress = Progress::new();
                work.progress.clone()
            };
            let told = |word: Word| {
                if progress.hear(&word) {
                    self.hub.changed("local");
                }
            };
            // When a download fails, the next build would fail in the same way.
            let there = all.install(&build, &self.root(runs), &self.fetch, cancel, &told).await?;
            match server::devices(&self.program_of(runs, there)?).await {
                // Strata only says which one it is. Whether it can work with the card its setup finds out.
                Ok(devices) if build.needs_card() && devices.is_empty() && runs != Runs::Strata => {
                    last = Failure::failed(match runs {
                        Runs::Llama => format!(
                            "llama.cpp runs, but it does not find the graphics card. A newer driver from the maker of the card usually helps. This was the build \"{}\".",
                            build.name
                        ),
                        Runs::Betelgeuse => "Betelgeuse runs, but it does not find the graphics card. A newer driver from NVIDIA usually helps. llama.cpp runs the same models.".into(),
                        _ => "MLX runs, but it does not find the graphics part of this Mac. A Mac that only exists in software can lack it. llama.cpp runs without it.".into(),
                    });
                }
                Ok(devices) => {
                    if cancel.is_cancelled() {
                        return Err(stopped());
                    }
                    // Nobody may still be reading the files of the one before.
                    self.retire_all().await;
                    let noted = Noted { build: build.id.clone(), version: all.version.clone(), devices };
                    self.db.set_setting(engine_setting(runs), &noted).map_err(faulty)?;
                    all.tidy(&self.root(runs), Some(&all.name_of(&build)));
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

    /// Why this program cannot come to this computer, if the user can change that.
    pub(super) fn lacks(&self, runs: Runs, machine: &Machine) -> Option<String> {
        let version = self.builds(runs)?.wants_macos(machine)?;
        Some(format!(
            "{} needs macOS {version} or newer. Every Mac with a chip by Apple can have it for free: open System Settings > General > Software Update.",
            runs.title()
        ))
    }

    /// Takes one of the programs away again. The models stay.
    pub async fn uninstall(self: &Arc<Self>, runs: Runs) -> Result<()> {
        self.not_now()?;
        if self.state().motor(runs).work.is_some() {
            return Err(Failure::refused(format!("{} is being installed right now. Stop that first.", runs.title())));
        }
        self.retire_all().await;
        let forget = "DELETE FROM settings WHERE key = ?1";
        self.db.write(|tx| Ok(tx.execute(forget, [engine_setting(runs)])?)).map_err(faulty)?;
        let (me, root) = (self.clone(), self.root(runs));
        let work = tokio::task::spawn_blocking(move || {
            if let Some(builds) = me.builds(runs) {
                builds.tidy(&root, None);
            }
            if runs == Runs::Strata {
                // Its engines go too. If it comes back, it gets them anew for the models that are there.
                let _ = std::fs::remove_dir_all(me.strata_state());
            }
            let _ = std::fs::remove_dir_all(root.join("downloads"));
        });
        let _ = work.await;
        let standing = self.find_engine(runs);
        {
            let mut s = self.state();
            let motor = s.motor_mut(runs);
            (motor.standing, motor.problem) = (standing, None);
        }
        self.publish();
        Ok(())
    }

    // Models ----------------------------------------------------------------------------------------

    /// `runs`: for which program.
    pub async fn search(&self, words: &str, runs: Runs) -> Result<Vec<Found>> {
        let kinds = match (runs, &self.other) {
            (Runs::Llama, _) => None,
            (_, Some(other)) if other.models.runs == runs => Some(&other.models),
            _ => return Err(Failure::refused(whose(runs))),
        };
        self.faces.search(words, kinds, &self.closed).await
    }

    pub async fn look_at(&self, repo: &str) -> Result<Repo> {
        self.faces.look(repo.trim(), self.other.as_ref().map(|o| &o.models), &self.closed).await
    }

    /// Writes down that a model is wanted, and begins if nothing else is on its way.
    pub async fn order(self: &Arc<Self>, wish: &Wish) -> Result<Download> {
        if wish.repo == strata::FOLDER {
            return self.order_from_strata(wish);
        }
        let helps = |p: &Pick| -> Vec<Remote> { p.eyes.iter().chain(&p.helper).cloned().collect() };
        let has = |p: &Pick, path: &String| p.files.iter().chain(&helps(p)).any(|f| f.path == *path);
        // The lists of this app name exact files. Everything else is looked up once more, so that nothing comes from the page.
        let pick = self.picks.iter().find(|p| p.repo == wish.repo && wish.files.iter().all(|f| has(p, f)));
        let of = |v: &SmallModel| wish.files.iter().all(|f| v.files.iter().any(|known| known.path == *f));
        let small = self.small.iter().find(|v| v.repo == wish.repo && of(v));
        let ours = self.parts_for(wish);
        let mut whole = None;
        let (revision, main, extras): (String, Vec<Remote>, Vec<Remote>) = match (pick, small, &ours) {
            (Some(p), ..) => (p.revision.clone(), p.files.clone(), helps(p)),
            (None, Some(v), _) => {
                let mut model = v.files.clone();
                let sound = model.split_off(1);
                (v.revision.clone(), model, sound)
            }
            (None, None, Some((_, revision, files))) => (revision.clone(), files.clone(), vec![]),
            (None, None, None) => {
                let page = self.look_at(&wish.repo).await?;
                if page.about.gated {
                    let why = "The owner of this model wants people to sign in first, so the app cannot bring it. Many models have copies by others that are open.";
                    return Err(Failure::refused(why));
                }
                let main: Vec<Remote> = page.variants.into_iter().flat_map(|v| v.files).collect();
                if let Some(other) = self.other.as_ref().filter(|o| o.models.runs == page.runs) {
                    // All of these files together are the model.
                    if wish.files.len() != main.len() {
                        return Err(Failure::invalid(MOVED));
                    }
                    let (name, label) = other.models.named(wish.repo.rsplit('/').next().unwrap_or_default());
                    whole = Some(format!("{name} {label}"));
                }
                (page.revision, main, page.eyes.into_iter().chain(page.helpers).map(|e| e.file).collect())
            }
        };
        let wanted = |f: &Remote| wish.files.contains(&f.path);
        let ours = ours.as_ref().map(|(name, ..)| name);
        let name = match pick.map(|p| &p.name).or(small.map(|v| &v.name)).or(ours).or(whole.as_ref()) {
            Some(name) => name.clone(),
            None => main.iter().find(|f| wanted(f)).map(|f| stem(&f.path)).unwrap_or_default(),
        };
        // The model itself comes last: once it is there, it has everything that belongs to it.
        let files: Vec<Remote> = extras.into_iter().chain(main).filter(wanted).collect();
        if files.is_empty() || files.len() != wish.files.len() || name.is_empty() {
            return Err(Failure::invalid(MOVED));
        }
        let folder = self.folder();
        let home = below(&folder, &wish.repo);
        let parts = files.into_iter().map(|file| Part { before: is_there(&below(&home, &file.path), file.size), file });
        let new = Download {
            id: new_id("down"),
            repo: wish.repo.clone(),
            revision,
            name,
            files: parts.collect(),
            state: "waiting".into(),
            problem: None,
            created_at: self.clock.now(),
        };
        if new.files.iter().all(|f| f.before) {
            return Err(Failure::invalid("This model is already here."));
        }
        self.wait_for(new)
    }

    /// Writes it down as wanted. It begins at once if nothing else is on its way.
    pub(super) fn wait_for(self: &Arc<Self>, new: Download) -> Result<Download> {
        let coming: Vec<String> = self.downloads()?.iter().flat_map(|d| d.files.iter().map(|f| d.place(f))).collect();
        if new.files.iter().any(|f| !f.before && coming.contains(&new.place(f))) {
            return Err(Failure::invalid("This model is already on its way."));
        }
        enough_room(&self.folder(), new.files.iter().filter(|f| !f.before).map(|f| f.file.size).sum())?;
        let list = serde_json::to_string(&new.files).map_err(|e| Failure::failed(e.to_string()))?;
        self.db
            .write(|tx| {
                tx.execute(
                    "INSERT INTO local_downloads(id, repo, revision, name, files_json, state, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![new.id, new.repo, new.revision, new.name, list, new.state, new.created_at],
                )?;
                Ok(())
            })
            .map_err(faulty)?;
        self.go_on();
        Ok(new)
    }

    /// The oldest first.
    pub fn downloads(&self) -> Result<Vec<Download>> {
        let read = self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT id, repo, revision, name, files_json, state, problem, created_at FROM local_downloads ORDER BY created_at, rowid",
            )?;
            let rows = s.query_map([], |r| {
                let files: String = r.get(4)?;
                Ok(Download {
                    id: r.get(0)?,
                    repo: r.get(1)?,
                    revision: r.get(2)?,
                    name: r.get(3)?,
                    files: serde_json::from_str(&files).unwrap_or_default(),
                    state: r.get(5)?,
                    problem: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        });
        read.map_err(faulty)
    }

    /// Begins with the next download, if none is at work.
    pub(super) fn go_on(self: &Arc<Self>) {
        if self.closed.is_cancelled() || self.state().active.is_some() {
            return;
        }
        let all = self.downloads().unwrap_or_else(|e| {
            tracing::error!("the downloads could not be read: {}", e.message);
            vec![]
        });
        let Some(next) = all.into_iter().find(|d| d.state == "waiting") else { return };
        let (progress, at_first, cancel) =
            (Progress::new(), Arc::new(AtomicU64::new(u64::MAX)), self.closed.child_token());
        {
            let mut s = self.state();
            if s.active.is_some() {
                return;
            }
            s.active = Some(Active {
                id: next.id.clone(),
                places: next.files.iter().map(|f| next.place(f)).collect(),
                progress: progress.clone(),
                begun: Instant::now(),
                at_first: at_first.clone(),
                cancel: cancel.clone(),
            });
        }
        self.publish();
        let me = self.clone();
        tokio::spawn(async move {
            let brought = match next.repo.as_str() {
                strata::FOLDER => me.bring_from_strata(&next, &progress, &at_first, &cancel).await,
                _ => me.bring_files(&next, &progress, &at_first, &cancel).await,
            };
            let written = match brought {
                Ok(()) => me.db.write(|tx| {
                    tx.execute("DELETE FROM local_downloads WHERE id = ?1", [&next.id])?;
                    Ok(())
                }),
                // The app is being closed, so it goes on after the next start.
                Err(_) if me.closed.is_cancelled() => return,
                Err(e) => {
                    let (state, problem) = match e.kind {
                        FailureKind::Cancelled => ("stopped", None),
                        FailureKind::Refused => {
                            let way = "Choose another model, or get the file there yourself and put it into the folder for models.";
                            ("failed", Some(format!("{} {way}", e.message)))
                        }
                        _ => ("failed", Some(e.message)),
                    };
                    if let Some(why) = &problem {
                        tracing::warn!("{} could not be downloaded: {why}", next.name);
                    }
                    let sql = "UPDATE local_downloads SET state = ?2, problem = ?3 WHERE id = ?1";
                    me.db.write(|tx| {
                        tx.execute(sql, params![next.id, state, problem])?;
                        Ok(())
                    })
                }
            };
            me.quietly(written);
            me.look().await;
            me.state().active = None;
            me.publish();
            me.go_on();
        });
    }

    async fn bring_files(
        &self,
        d: &Download,
        progress: &Progress,
        at_first: &AtomicU64,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let home = below(&self.folder(), &d.repo);
        let mut before = 0;
        for part in &d.files {
            let piece = self.faces.piece(&d.repo, &d.revision, &part.file)?;
            let told = |word: Word| {
                let word = match word {
                    Word::There(done) => {
                        // The first word is what was already there.
                        let _ =
                            at_first.compare_exchange(u64::MAX, before + done, Ordering::Relaxed, Ordering::Relaxed);
                        Word::There(before + done)
                    }
                    waits => waits,
                };
                if progress.hear(&word) {
                    self.hub.changed("local");
                }
            };
            self.fetch.file(&piece, &below(&home, &part.file.path), cancel, &told).await?;
            before += part.file.size;
        }
        tracing::info!("{} is here", d.name);
        Ok(())
    }

    fn download(&self, id: &str) -> Result<Download> {
        let gone = || Failure::new(FailureKind::NotFound, "This download is no longer in the list.");
        self.downloads()?.into_iter().find(|d| d.id == id).ok_or_else(gone)
    }

    /// What is there stays there, and it can go on later.
    pub fn stop_download(&self, id: &str) -> Result<()> {
        self.download(id)?;
        if let Some(active) = self.state().active.as_ref().filter(|a| a.id == id) {
            active.cancel.cancel();
            return Ok(());
        }
        self.set_download(id, "stopped")
    }

    pub fn resume_download(self: &Arc<Self>, id: &str) -> Result<()> {
        self.download(id)?;
        self.set_download(id, "waiting")?;
        self.go_on();
        Ok(())
    }

    fn set_download(&self, id: &str, state: &str) -> Result<()> {
        let sql = "UPDATE local_downloads SET state = ?2, problem = NULL WHERE id = ?1";
        self.db.write(|tx| Ok(tx.execute(sql, params![id, state])?)).map_err(faulty)?;
        self.hub.changed("local");
        Ok(())
    }

    /// Gives a download up, and takes away what it has brought so far.
    pub async fn give_up_download(self: &Arc<Self>, id: &str) -> Result<()> {
        let d = self.download(id)?;
        self.stop_download(id)?;
        let begun = Instant::now();
        while self.state().active.as_ref().is_some_and(|a| a.id == id) {
            if begun.elapsed() > Duration::from_secs(30) {
                return Err(Failure::failed("The download did not stop. Try again."));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let there = "SELECT 1 FROM local_downloads WHERE id = ?1";
        let there = self.db.read(|c| optional(c.query_row(there, [id], |r| r.get::<_, i64>(0)))).map_err(faulty)?;
        if there.is_none() {
            return Err(Failure::invalid("The download was finished in the meantime. Delete the model instead."));
        }
        let (folder, files) =
            (self.folder(), d.files.iter().filter(|f| !f.before).map(|f| d.place(f)).collect::<Vec<_>>());
        let offer = files.first().and_then(|f| self.strata.as_ref()?.at(f)).cloned();
        let work = tokio::task::spawn_blocking(move || match offer {
            Some(offer) => strata::remove(&folder, &offer),
            None => files.iter().try_for_each(|f| take_away(&folder, f)),
        });
        work.await.map_err(|e| Failure::failed(e.to_string()))??;
        self.db.write(|tx| Ok(tx.execute("DELETE FROM local_downloads WHERE id = ?1", [id])?)).map_err(faulty)?;
        self.look().await;
        self.go_on();
        Ok(())
    }

    /// Something is still to come into the folder for models.
    pub fn has_downloads(&self) -> bool {
        self.downloads().is_ok_and(|all| !all.is_empty())
    }
}

/// "sub/Qwen3.5-9B-Q4_K_M.gguf" is Qwen3.5-9B-Q4_K_M.
fn stem(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = name.get(..name.len().saturating_sub(5)).unwrap_or(name);
    local::gguf::split_name(name).map_or(stem, |(first, ..)| first).to_string()
}

/// Deletes a file and what there is of it so far, and then the folders that are empty now.
pub(super) fn take_away(folder: &Path, place: &str) -> Result<()> {
    let file = below(folder, place);
    for path in [part_of(&file), file.clone()] {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(Failure::failed(format!("{} could not be deleted: {e}.", path.display())));
            }
            _ => {}
        }
    }
    let mut above = file.parent();
    while let Some(place) = above.filter(|p| *p != folder && p.starts_with(folder)) {
        if std::fs::remove_dir(place).is_err() {
            break;
        }
        above = place.parent();
    }
    Ok(())
}
