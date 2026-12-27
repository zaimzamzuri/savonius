//! Pictures, videos, music, sounds and texts read aloud, all made on this computer: what is to be made, one after the other,
//! and the gallery of what has come out. How a program is told what to do stands in the crate `local`.

mod aloud;
mod asked;
mod engines;
mod flows;
mod listen;
#[cfg(test)]
pub(crate) mod tests;

pub use asked::Maker;
pub use engines::Side;
pub use flows::{Keep, Source, address as comfy_address};
pub use local::media::Makes;

use crate::hub::Hub;
use crate::local_models::LocalModels;
use crate::pcs::Pcs;
use crate::settings::Shared;
use crate::shelf::{Owner, Shelf, kind_of};
use domain::clock::SharedClock;
use domain::ids::{new_id, random_fraction};
use domain::task::MediaStatus;
use engines::Standing;
use local::fetch::Fetch;
use local::media::{self, LONGEST, MediaModel, Order, PREVIEW, Stand};
use local::server::Program;
use local::wav;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, UNIX_EPOCH};
use store::{Db, optional, params};
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

/// The page hears of progress no more often than this.
const BEAT: Duration = Duration::from_millis(400);
/// Letters in the name of a file.
const NAME: usize = 48;
/// More than anybody wants to wait for.
const MOST_WAITING: i64 = 100;
const CLOSED: &str = "The app was closed before this was ready.";

/// How a file ends, and what is in it.
type Made = (String, Vec<u8>);

/// What somebody wants to have made.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wish {
    pub makes: Makes,
    /// None: the one that is usually taken for it.
    #[serde(default)]
    pub model: Option<String>,
    pub words: String,
    #[serde(default)]
    pub values: Map<String, Value>,
    /// None: another one each time. The same words, values and seed make the same again.
    #[serde(default)]
    pub seed: Option<u32>,
    /// The picture that a video begins with, by the id of its file.
    #[serde(default)]
    pub first: Option<String>,
    #[serde(skip)]
    pub conversation_id: Option<String>,
    #[serde(skip)]
    pub run_id: Option<String>,
}

/// Something that was made, or that is still to be made.
#[derive(Debug, Clone, Serialize)]
pub struct Piece {
    pub id: String,
    pub makes: Makes,
    pub model: String,
    pub model_name: String,
    pub words: String,
    pub values: Map<String, Value>,
    pub seed: u32,
    pub first_id: Option<String>,
    pub status: MediaStatus,
    pub problem: Option<String>,
    pub artifact_id: Option<String>,
    pub seconds: Option<f64>,
    pub conversation_id: Option<String>,
    pub run_id: Option<String>,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// Of its file.
    pub name: Option<String>,
    pub mime: Option<String>,
    pub size: Option<i64>,
}

/// Which pieces somebody wants to see. The newest come first.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub makes: Option<Makes>,
    /// Only what has come out, and what was made before this piece.
    pub before: Option<String>,
    pub conversation: Option<String>,
    pub limit: Option<usize>,
}

/// What is being made right now.
struct Now {
    id: String,
    stand: Stand,
    folder: PathBuf,
    cancel: CancellationToken,
    told: Instant,
}

#[derive(Default)]
struct State {
    now: Option<Now>,
    standing: [Standing; Side::ALL.len()],
    /// Installations that are under way.
    work: [Option<crate::local_models::Work>; Side::ALL.len()],
    problems: [Option<String>; Side::ALL.len()],
}

pub struct Media {
    db: Arc<Db>,
    clock: SharedClock,
    settings: Shared,
    hub: Arc<Hub>,
    shelf: Shelf,
    local: Arc<LocalModels>,
    pcs: Arc<Pcs>,
    /// The app's own folder.
    data: PathBuf,
    fetch: Fetch,
    user_agent: String,
    /// The workflows of the user's own ComfyUI that were taken over.
    flows: Mutex<Vec<Arc<flows::Held>>>,
    /// Runs instead of all of these programs in tests.
    stand_in: Option<Program>,
    state: Mutex<State>,
    /// One program is brought after the other.
    installing: tokio::sync::Mutex<()>,
    /// Goes up whenever something has ended.
    ended: tokio::sync::watch::Sender<u64>,
    closed: CancellationToken,
}

const COLUMNS: &str = "m.id, m.makes, m.model, m.model_name, m.words, m.values_json, m.seed, m.first_id, m.status, m.problem, m.artifact_id, m.seconds, m.conversation_id, m.run_id, m.created_at, m.started_at, m.finished_at, a.name, a.mime_type, a.file_size FROM media m LEFT JOIN artifacts a ON a.id = m.artifact_id";

fn read(r: &store::rusqlite::Row) -> store::rusqlite::Result<Piece> {
    let (makes, status, values): (String, String, String) = (r.get(1)?, r.get(8)?, r.get(5)?);
    Ok(Piece {
        id: r.get(0)?,
        makes: serde_json::from_value(json!(makes)).unwrap_or(Makes::Picture),
        model: r.get(2)?,
        model_name: r.get(3)?,
        words: r.get(4)?,
        values: serde_json::from_str(&values).unwrap_or_default(),
        seed: r.get(6)?,
        first_id: r.get(7)?,
        status: status.parse().unwrap_or(MediaStatus::Failed),
        problem: r.get(9)?,
        artifact_id: r.get(10)?,
        seconds: r.get(11)?,
        conversation_id: r.get(12)?,
        run_id: r.get(13)?,
        created_at: r.get(14)?,
        started_at: r.get(15)?,
        finished_at: r.get(16)?,
        name: r.get(17)?,
        mime: r.get(18)?,
        size: r.get(19)?,
    })
}

fn faulty(e: store::Error) -> Failure {
    Failure::failed(e.to_string())
}

fn stopped() -> Failure {
    Failure::new(FailureKind::Cancelled, "Stopped.")
}

/// "A red fox, sitting!" becomes "a-red-fox-sitting".
fn name_for(words: &str, makes: Makes, ending: &str) -> String {
    let mut out = String::new();
    for word in words.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        if out.chars().count() + word.chars().count() >= NAME {
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.push_str(word);
    }
    let name = if out.is_empty() { makes.word() } else { &out };
    format!("{name}.{ending}")
}

impl Media {
    pub fn new(
        db: Arc<Db>,
        clock: SharedClock,
        settings: Shared,
        hub: Arc<Hub>,
        shelf: Shelf,
        local: Arc<LocalModels>,
        pcs: Arc<Pcs>,
        data: PathBuf,
        user_agent: &str,
        stand_in: Option<Program>,
    ) -> store::Result<Self> {
        let mut fetch = Fetch::new(user_agent).map_err(store::Error::Other)?;
        if stand_in.is_some() {
            fetch = fetch.hasty();
        }
        // Whatever an app that is gone was working on. Nothing of it begins by itself when the user only opens the app.
        let now = clock.now();
        db.write(|tx| {
            let end = "UPDATE media SET status = ?2, problem = ?3, finished_at = ?4 WHERE status = ?1";
            tx.execute(end, params![MediaStatus::Working.as_str(), MediaStatus::Failed.as_str(), CLOSED, now])?;
            tx.execute(end, params![MediaStatus::Waiting.as_str(), MediaStatus::Stopped.as_str(), CLOSED, now])?;
            Ok(())
        })?;
        let flows = Mutex::new(flows::load(&db)?);
        let out = Self {
            db,
            clock,
            settings,
            hub,
            shelf,
            local,
            pcs,
            data,
            fetch,
            user_agent: user_agent.into(),
            flows,
            stand_in,
            state: Mutex::default(),
            installing: Default::default(),
            ended: Default::default(),
            closed: CancellationToken::new(),
        };
        let _ = std::fs::remove_dir_all(out.at_work_in());
        let standing = Side::ALL.map(|side| out.find_engine(side));
        out.state().standing = standing;
        Ok(out)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Each piece has a folder of its own in here while it is made. Whatever lies there when the app starts is cleared away.
    pub(crate) fn at_work_in(&self) -> PathBuf {
        self.data.join("making")
    }

    // What is asked for -----------------------------------------------------------------------------

    /// The model that makes this, if nobody names one: the one that the user has chosen, or else the first that is here.
    fn usual(&self, makes: Makes) -> Option<MediaModel> {
        let here = self.local.makers();
        let chosen = self.settings.get().media.models.get(makes.word()).cloned().unwrap_or_default();
        let own = self.local.workshop().models.iter().filter(|m| m.makes == makes && here.contains(&m.id));
        let mut all: Vec<MediaModel> = own.cloned().chain(self.flow_models(makes)).collect();
        let at = all.iter().position(|m| m.id == chosen).unwrap_or(0);
        (at < all.len()).then(|| all.swap_remove(at))
    }

    /// What the page and the tools know about this kind, also before anything of it is here.
    fn usual_or_suggested(&self, makes: Makes) -> Option<MediaModel> {
        self.usual(makes).or_else(|| self.local.workshop().models.iter().find(|m| m.makes == makes).cloned())
    }

    /// Whether something of this kind can be made here and now.
    pub fn is_ready(&self, makes: Makes) -> bool {
        match makes {
            Makes::Speech => self.reader(None).is_ok(),
            makes => self.usual(makes).is_some_and(|m| self.runs(&m).is_ok()),
        }
    }

    /// The program for this model is here. A workflow needs none of ours.
    fn runs(&self, model: &MediaModel) -> Result<()> {
        if self.flow(&model.id).is_some() { Ok(()) } else { self.engine(Side::of(model.makes)).map(drop) }
    }

    fn model(&self, makes: Makes, id: Option<&str>) -> Result<MediaModel> {
        let missing = |name: &str| {
            let why = format!("{name} is not here yet. One click on the page Media brings it.");
            Failure::new(FailureKind::NotFound, why)
        };
        let Some(id) = id.filter(|id| !id.is_empty()) else {
            return self.usual(makes).ok_or_else(|| missing(&format!("A model for {}", makes.many())));
        };
        if let Some(held) = self.flow(id).filter(|h| h.flow.makes == makes) {
            return Ok(held.model.clone());
        }
        let model = self.local.workshop().model(id).filter(|m| m.makes == makes);
        let model =
            model.ok_or_else(|| Failure::invalid(format!("There is no model \"{id}\" for {}.", makes.many())))?;
        if self.local.makers().contains(id) { Ok(model.clone()) } else { Err(missing(&model.name)) }
    }

    /// Writes down what is wanted, and begins if nothing else is being made.
    pub async fn make(self: &Arc<Self>, wish: &Wish) -> Result<Piece> {
        let words = wish.words.trim();
        if words.is_empty() {
            return Err(Failure::invalid(match wish.makes {
                Makes::Speech => "Write the text that is to be read aloud.",
                _ => "Write what it should be.",
            }));
        }
        if wish.makes == Makes::Words {
            return Err(Failure::invalid("The words of a video are written down in the video editor."));
        }
        if words.chars().count() > LONGEST {
            return Err(Failure::invalid(format!("The words may have up to {LONGEST} letters.")));
        }
        let (model, model_name, values) = if wish.makes == Makes::Speech {
            let (model, name) = self.reader(wish.model.as_deref())?;
            (model, name, self.how_to_read(&wish.values)?)
        } else {
            let model = self.model(wish.makes, wish.model.as_deref());
            // Without its program nothing helps, so that comes first.
            match &model {
                Ok(model) => self.runs(model)?,
                Err(_) => drop(self.engine(Side::of(wish.makes))?),
            }
            let model = model?;
            if wish.first.is_some() && !model.begins {
                return Err(Failure::invalid(format!("{} cannot go on from a picture.", model.name)));
            }
            (model.id.clone(), model.name.clone(), model.values(&wish.values)?)
        };
        if let Some(first) = &wish.first {
            self.picture(first)?;
        }
        let waiting = self.count(MediaStatus::Waiting)?;
        if waiting >= MOST_WAITING {
            return Err(Failure::refused(format!("{waiting} are waiting already. Let some of them be made first.")));
        }
        let id = new_id("media");
        // Both programs take this as a whole number of 31 bits.
        let seed = wish.seed.unwrap_or_else(|| (random_fraction() * f64::from(i32::MAX)) as u32) & i32::MAX as u32;
        let values = serde_json::to_string(&values).map_err(|e| Failure::failed(e.to_string()))?;
        self.db
            .write(|tx| {
                tx.execute(
                    "INSERT INTO media(id, makes, model, model_name, words, values_json, seed, first_id, status, conversation_id, run_id, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![id, wish.makes.word(), model, model_name, words, values, seed, wish.first, MediaStatus::Waiting.as_str(), wish.conversation_id, wish.run_id, self.clock.now()],
                )?;
                Ok(())
            })
            .map_err(faulty)?;
        let piece = self.piece(&id)?;
        self.go_on();
        self.hub.changed("media");
        Ok(piece)
    }

    /// The bytes of a picture, and how a file with it ends.
    fn picture(&self, id: &str) -> Result<(Vec<u8>, &'static str)> {
        let gone = |_| Failure::new(FailureKind::NotFound, "The picture that it begins with is no longer here.");
        let file = self.shelf.get(id).map_err(gone)?;
        let ending = match file.mime.as_str() {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            _ => return Err(Failure::invalid("It can begin with a picture that is a PNG, JPEG or WebP file.")),
        };
        Ok((self.shelf.bytes(id).map_err(gone)?, ending))
    }

    fn count(&self, status: MediaStatus) -> Result<i64> {
        let sql = "SELECT count(*) FROM media WHERE status = ?1";
        self.db.read(|c| Ok(c.query_row(sql, [status.as_str()], |r| r.get(0))?)).map_err(faulty)
    }

    pub fn piece(&self, id: &str) -> Result<Piece> {
        let sql = format!("SELECT {COLUMNS} WHERE m.id = ?1");
        let found = self.db.read(|c| optional(c.prepare_cached(&sql)?.query_row([id], read))).map_err(faulty)?;
        found.ok_or_else(|| Failure::new(FailureKind::NotFound, "This is no longer in the gallery."))
    }

    fn pieces(&self, rest: &str, with: &[&dyn store::rusqlite::ToSql]) -> Result<Vec<Piece>> {
        let sql = format!("SELECT {COLUMNS} {rest}");
        let rows = self.db.read(|c| {
            let mut s = c.prepare_cached(&sql)?;
            Ok(s.query_map(with, read)?.collect::<std::result::Result<Vec<_>, _>>()?)
        });
        rows.map_err(faulty)
    }

    /// What has ended, the newest first.
    pub fn list(&self, filter: &Filter) -> Result<Vec<Piece>> {
        let limit = filter.limit.unwrap_or(60).clamp(1, 500) as i64;
        let makes = filter.makes.map(Makes::word);
        self.pieces(
            "WHERE m.status NOT IN ('WAITING', 'WORKING') AND (?1 IS NULL OR m.makes = ?1) AND (?2 IS NULL OR m.conversation_id = ?2)
               AND (?3 IS NULL OR m.rowid < (SELECT rowid FROM media WHERE id = ?3)) ORDER BY m.rowid DESC LIMIT ?4",
            &[&makes, &filter.conversation, &filter.before, &limit],
        )
    }

    /// What was made in a conversation or is still to come there, in the order in which it was asked for.
    pub fn of_conversation(&self, id: &str) -> Result<Vec<Piece>> {
        self.pieces("WHERE m.conversation_id = ?1 ORDER BY m.rowid", &[&id])
    }

    /// What is still to be made, the one that is at work first.
    pub fn waiting(&self) -> Result<Vec<Piece>> {
        self.pieces("WHERE m.status IN ('WORKING', 'WAITING') ORDER BY m.status = 'WAITING', m.rowid", &[])
    }

    // Making it -------------------------------------------------------------------------------------

    /// Begins with the next one, if nothing is being made.
    fn go_on(self: &Arc<Self>) {
        if self.closed.is_cancelled() || self.state().now.is_some() {
            return;
        }
        let next = self.pieces("WHERE m.status = 'WAITING' ORDER BY m.rowid LIMIT 1", &[]).unwrap_or_else(|e| {
            tracing::error!("what is to be made could not be read: {}", e.message);
            vec![]
        });
        let Some(piece) = next.into_iter().next() else { return };
        let cancel = self.closed.child_token();
        {
            let mut s = self.state();
            if s.now.is_some() {
                return;
            }
            s.now = Some(Now {
                id: piece.id.clone(),
                stand: Stand { what: "waiting", share: 0.0 },
                folder: self.at_work_in().join(&piece.id),
                cancel: cancel.clone(),
                told: Instant::now(),
            });
        }
        let me = self.clone();
        tokio::spawn(async move {
            // Somebody may have stopped it in this moment.
            if me.becomes(&piece.id, MediaStatus::Working, None, None) {
                me.hub.changed("media");
                let begun = Instant::now();
                let out = me.work(&piece, &cancel).await;
                if !me.closed.is_cancelled() {
                    me.write_down(&piece, out, begun.elapsed());
                }
            }
            me.state().now = None;
            me.hub.changed("media");
            me.ended.send_modify(|n| *n += 1);
            me.go_on();
        });
    }

    async fn work(self: &Arc<Self>, piece: &Piece, cancel: &CancellationToken) -> Result<Vec<Made>> {
        if let Some(held) = self.flow(&piece.model) {
            return self.at_comfy(piece, &held.flow, cancel).await;
        }
        let bytes = match piece.makes {
            Makes::Speech => self.read_aloud(piece, cancel).await?,
            _ => self.make_here(piece, cancel).await?,
        };
        Ok(vec![(piece.makes.ending().into(), bytes)])
    }

    async fn make_here(self: &Arc<Self>, piece: &Piece, cancel: &CancellationToken) -> Result<Vec<u8>> {
        let (side, folder) = (Side::of(piece.makes), self.at_work_in().join(&piece.id));
        let engine = self.engine(side)?;
        let model = self.model(piece.makes, Some(&piece.model))?;
        let first = piece.first_id.as_deref().map(|id| self.picture(id)).transpose()?;
        let _lent = self.local.lend(model.memory, &format!("the {}", piece.makes.word()), cancel).await?;
        let own = |e: std::io::Error| Failure::failed(tools::path::explain(&e, &folder, "The folder for it"));
        std::fs::create_dir_all(&folder).map_err(own)?;
        let first = first.map(|(bytes, ending)| (folder.join(format!("first.{ending}")), bytes));
        if let Some((path, bytes)) = &first {
            std::fs::write(path, bytes).map_err(own)?;
        }
        let models = self.local.folder();
        let order = Order {
            model: &model,
            backend: &engine.backend,
            device: engine.device,
            models: &models,
            work: &folder,
            words: &piece.words,
            values: &piece.values,
            seed: piece.seed,
            first: first.as_ref().map(|(path, _)| path.as_path()),
        };
        let title = &self.builds(side).title;
        let out = media::make(&engine.program, title, &order, cancel, &|stand| self.stands(&piece.id, stand)).await;
        let out = out.and_then(|path| std::fs::read(path).map_err(own));
        let _ = std::fs::remove_dir_all(&folder);
        out
    }

    /// Notes how far it is, and tells the page now and then.
    fn stands(&self, id: &str, stand: Stand) {
        let due = {
            let mut s = self.state();
            let Some(now) = s.now.as_mut().filter(|n| n.id == id) else { return };
            let due = now.stand.what != stand.what || now.told.elapsed() >= BEAT;
            now.stand = stand;
            if due {
                now.told = Instant::now();
            }
            due
        };
        if due {
            self.hub.changed("making");
        }
    }

    fn write_down(&self, piece: &Piece, out: Result<Vec<Made>>, took: Duration) {
        let flow = self.flow(&piece.model).is_some();
        let keep = |(ending, bytes): Made| {
            let name = name_for(&piece.words, piece.makes, &ending);
            let seconds = match piece.makes {
                Makes::Picture | Makes::Words => None,
                // What a value of a workflow means is only known there.
                Makes::Video if flow => None,
                Makes::Video => piece.values.get("seconds").and_then(Value::as_f64),
                _ => wav::seconds(&bytes),
            };
            // It belongs to no run and no project, so it is still here when the chat is deleted.
            let file = self.shelf.add(&Owner::default(), &name, &kind_of(&name, ""), &bytes).map_err(faulty)?;
            Ok((file.id, seconds))
        };
        let kept = out.and_then(|all| all.into_iter().map(keep).collect::<Result<Vec<_>>>());
        let kept = kept.and_then(|all| {
            let mut all = all.into_iter();
            let first = all.next().ok_or_else(|| Failure::failed("It ended without a result."))?;
            Ok((first, all.collect::<Vec<_>>()))
        });
        match kept {
            Ok(((file, seconds), more)) => {
                tracing::info!("{} made {} in {:.1} s", piece.model_name, piece.makes.one(), took.as_secs_f64());
                let done = self.becomes(&piece.id, MediaStatus::Done, None, Some((&file, seconds)));
                if !done {
                    let _ = self.shelf.remove(&file);
                }
                for (file, seconds) in more {
                    if !done || !self.beside(&piece.id, &file, seconds) {
                        let _ = self.shelf.remove(&file);
                    }
                }
            }
            Err(e) if e.kind == FailureKind::Cancelled => {
                self.becomes(&piece.id, MediaStatus::Stopped, None, None);
            }
            Err(e) => {
                tracing::warn!("{} was not made: {}", piece.makes.one(), e.message);
                self.becomes(&piece.id, MediaStatus::Failed, Some(&e.message), None);
            }
        }
    }

    /// A workflow can make several at once. Each of them is a piece of its own in the gallery.
    fn beside(&self, id: &str, file: &str, seconds: Option<f64>) -> bool {
        let sql = "INSERT INTO media(id, makes, model, model_name, words, values_json, seed, first_id, status, artifact_id, seconds, conversation_id, run_id, created_at, started_at, finished_at)
             SELECT ?2, makes, model, model_name, words, values_json, seed, first_id, status, ?3, ?4, conversation_id, run_id, created_at, started_at, finished_at FROM media WHERE id = ?1";
        let done = self.db.write(|tx| Ok(tx.execute(sql, params![id, new_id("media"), file, seconds])? == 1));
        done.unwrap_or_else(|e| {
            tracing::error!("a further result could not be written down: {e}");
            false
        })
    }

    /// False: it has ended already, or is gone.
    fn becomes(
        &self,
        id: &str,
        next: MediaStatus,
        problem: Option<&str>,
        file: Option<(&String, Option<f64>)>,
    ) -> bool {
        let now = self.clock.now();
        let (started, finished) = ((!next.is_final()).then_some(now), next.is_final().then_some(now));
        let done = self.db.write(|tx| {
            let sql = "SELECT status FROM media WHERE id = ?1";
            let status = optional(tx.query_row(sql, [id], |r| r.get::<_, String>(0)))?;
            let status = status.and_then(|s| s.parse::<MediaStatus>().ok());
            if !status.is_some_and(|s| s.may_become(next)) {
                return Ok(false);
            }
            tx.execute(
                "UPDATE media SET status = ?2, problem = ?3, artifact_id = ?4, seconds = ?5, started_at = coalesce(?6, started_at), finished_at = ?7 WHERE id = ?1",
                params![id, next.as_str(), problem, file.map(|f| f.0), file.and_then(|f| f.1), started, finished],
            )?;
            Ok(true)
        });
        done.unwrap_or_else(|e| {
            tracing::error!("what is being made could not be written down: {e}");
            false
        })
    }

    /// Stops it, whether it is being made or waits for that.
    pub fn stop(&self, id: &str) -> Result<()> {
        self.piece(id)?;
        if let Some(now) = self.state().now.as_ref().filter(|n| n.id == id) {
            now.cancel.cancel();
            return Ok(());
        }
        if self.becomes(id, MediaStatus::Stopped, None, None) {
            self.ended.send_modify(|n| *n += 1);
            self.hub.changed("media");
        }
        Ok(())
    }

    /// Takes it out of the gallery, and its file with it.
    pub fn delete(&self, id: &str) -> Result<()> {
        let piece = self.piece(id)?;
        if !piece.status.is_final() {
            return Err(Failure::refused("This is still to be made. Stop it first."));
        }
        if let Some(file) = &piece.artifact_id {
            self.shelf.remove(file).map_err(faulty)?;
        }
        self.db.write(|tx| Ok(tx.execute("DELETE FROM media WHERE id = ?1", [id])?)).map_err(faulty)?;
        self.hub.changed("media");
        Ok(())
    }

    /// Comes back when it has ended, however it did. Whoever stops waiting stops it as well.
    pub async fn wait(&self, id: &str, cancel: &CancellationToken) -> Result<Piece> {
        let mut ended = self.ended.subscribe();
        loop {
            ended.borrow_and_update();
            let piece = self.piece(id)?;
            if piece.status.is_final() {
                return Ok(piece);
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    self.stop(id)?;
                    return Err(stopped());
                }
                _ = self.closed.cancelled() => return Err(stopped()),
                _ = ended.changed() => {}
            }
        }
    }

    /// The picture as far as it is, while it is being made.
    pub fn preview(&self, id: &str) -> Option<Vec<u8>> {
        let path = self.state().now.as_ref().filter(|n| n.id == id)?.folder.join(PREVIEW);
        std::fs::read(path).ok().filter(|bytes| !bytes.is_empty())
    }

    // For the rest of the app -----------------------------------------------------------------------

    /// Something is being made or brought.
    pub fn is_at_work(&self) -> bool {
        let s = self.state();
        s.now.is_some() || s.work.iter().any(Option::is_some)
    }

    pub fn close(&self) {
        self.closed.cancel();
    }

    /// Everything the page shows apart from the gallery.
    pub async fn view(&self) -> Result<Value> {
        let machine = self.local.machine(false).await;
        let (shop, here) = (self.local.workshop(), self.local.makers());
        let folder = self.local.folder();
        let coming = self.local.coming();
        let models = shop.models.iter().map(|m| {
            let suggested = shop.suggested(m.makes, &machine).is_some_and(|s| s.id == m.id);
            let missing: u64 = m.parts.iter().filter(|p| !p.is_here(&folder)).map(|p| p.size).sum();
            let on_its_way = |place: &String| {
                coming.iter().find(|d| d["places"].as_array().is_some_and(|all| all.contains(&json!(place))))
            };
            let coming: Vec<&Value> = m.parts.iter().filter_map(|p| on_its_way(&p.place())).collect();
            json!({
                "id": m.id, "makes": m.makes, "name": m.name, "about": m.about, "licence": m.licence, "page": m.page,
                "size": m.size(), "missing": missing, "here": here.contains(&m.id), "coming": coming,
                "suits": m.suits(&machine), "card": m.card, "suggested": suggested, "begins": m.begins,
                "shapes": m.shapes, "dials": m.dials, "languages": m.languages,
                "used": self.usual(m.makes).is_some_and(|u| u.id == m.id),
            })
        });
        let flows = Makes::ALL.into_iter().flat_map(|makes| self.flow_models(makes)).map(|m| {
            json!({
                "id": m.id, "makes": m.makes, "name": m.name, "about": m.about, "licence": "", "page": "", "flow": true,
                "size": 0, "missing": 0, "here": true, "coming": [], "suits": true, "card": 0, "suggested": false,
                "begins": m.begins, "shapes": [], "dials": m.dials, "languages": [],
                "used": self.usual(m.makes).is_some_and(|u| u.id == m.id),
            })
        });
        let models: Vec<Value> = models.chain(flows).collect();
        let engines: Map<String, Value> =
            Side::ALL.iter().map(|side| (side.word().to_string(), self.engine_view(*side, &machine))).collect();
        let now = self.state().now.as_ref().map(|n| {
            let shown = std::fs::metadata(n.folder.join(PREVIEW)).and_then(|m| m.modified()).ok();
            let shown = shown.and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64);
            json!({ "id": n.id, "what": n.stand.what, "share": n.stand.share, "preview": shown })
        });
        let kinds = Makes::ALL.into_iter().chain([Makes::Words]);
        let ready: Map<String, Value> = kinds.map(|m| (m.word().to_string(), json!(self.is_ready(m)))).collect();
        Ok(json!({ "models": models, "engines": engines, "now": now, "waiting": self.waiting()?, "ready": ready }))
    }

    /// One click: whatever this model still lacks is brought here, its program as well.
    pub async fn set_up(self: &Arc<Self>, id: &str) -> Result<()> {
        let makes = self.local.workshop().model(id).map(|m| m.makes);
        let makes = makes.ok_or_else(|| Failure::invalid("There is no such model."))?;
        let side = Side::of(makes);
        self.check(side).await?;
        if self.engine(side).is_err() && self.state().work[side as usize].is_none() {
            self.install(side)?;
        }
        self.local.bring_maker(id).await
    }

    /// Deletes a model that makes something. What it has made stays.
    pub async fn delete_model(&self, id: &str) -> Result<()> {
        let used = self.waiting()?.iter().any(|p| p.model == id);
        if used {
            return Err(Failure::refused("Something is still to be made with this model. Stop that first."));
        }
        self.local.drop_maker(id).await?;
        self.hub.changed("media");
        Ok(())
    }
}
