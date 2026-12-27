//! Workflows of the user's own ComfyUI. Each one that was taken over is a model like the others: it stands in the form, waits in
//! the same line, and chats can order from it. The work itself is done by ComfyUI, which the user starts and looks after.

use super::{Made, Makes, Media, Piece, faulty, stopped};
use domain::ids::new_id;
use local::comfy::{self, Comfy, Flow, Run};
use local::media::{Dial, MediaModel, Stand};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use store::{Db, params};
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

/// Letters in the name of a workflow and of a value.
const NAME: usize = 60;
const MOST_VALUES: usize = 40;
const MOST_FLOWS: usize = 200;
/// Bytes of a workflow with everything about it.
const LARGEST: usize = 4 << 20;

pub(super) struct Held {
    pub(super) flow: Flow,
    pub(super) model: MediaModel,
}

/// Where a workflow comes from: something that ComfyUI has made before, or a file.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Source {
    pub run: Option<String>,
    pub graph: Option<Value>,
}

/// A workflow as the user wants to have it here.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keep {
    /// Set for one that is here already.
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub makes: Makes,
    pub graph: Value,
    pub words: String,
    #[serde(default)]
    pub seeds: Vec<String>,
    #[serde(default)]
    pub first: Option<String>,
    pub ending: String,
    #[serde(default)]
    pub dials: Vec<Dial>,
}

/// Nothing here may ever cost money, and what such a node does is paid by the piece.
fn costs_nothing(info: &BTreeMap<String, Value>) -> Result<()> {
    comfy::paid(info).map_or(Ok(()), |class| {
        Err(Failure::refused(format!(
            "This workflow uses \"{class}\", which has its work done by a paid service. Only workflows that run on your own computers can be used here."
        )))
    })
}

fn held(flow: Flow) -> Arc<Held> {
    let model = MediaModel {
        id: flow.id.clone(),
        makes: flow.makes,
        name: flow.name.clone(),
        about: "A workflow of your ComfyUI.".into(),
        licence: String::new(),
        page: String::new(),
        card: 0,
        memory: 0,
        family: String::new(),
        same_as: String::new(),
        fixed: vec![],
        shapes: vec![],
        begins: flow.first.is_some(),
        languages: vec![],
        parts: vec![],
        dials: flow.dials.clone(),
    };
    Arc::new(Held { flow, model })
}

pub(super) fn load(db: &Db) -> store::Result<Vec<Arc<Held>>> {
    let all = db.read(|c| {
        let mut s = c.prepare("SELECT flow_json FROM workflows ORDER BY rowid")?;
        Ok(s.query_map([], |r| r.get::<_, String>(0))?.collect::<std::result::Result<Vec<_>, _>>()?)
    })?;
    let read = |text: String| match serde_json::from_str(&text) {
        Ok(flow) => Some(held(flow)),
        Err(e) => {
            tracing::error!("a workflow could not be read: {e}");
            None
        }
    };
    Ok(all.into_iter().filter_map(read).collect())
}

/// Whoever types only "192.168.1.20:8188" means that.
pub fn address(text: &str) -> Result<String> {
    let text = text.trim().trim_end_matches('/');
    let text = match text {
        "" => comfy::USUAL.to_string(),
        text if text.contains("://") => text.to_string(),
        text => format!("http://{text}"),
    };
    let web = text.starts_with("http://") || text.starts_with("https://");
    if web && providers::is_home(&text) {
        return Ok(text);
    }
    Err(Failure::invalid(
        "ComfyUI has to run on this computer or on another one in your own network. Its address looks like http://192.168.1.20:8188.",
    ))
}

impl Media {
    fn flows(&self) -> Vec<Arc<Held>> {
        self.flows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(super) fn flow(&self, id: &str) -> Option<Arc<Held>> {
        self.flows().into_iter().find(|h| h.flow.id == id)
    }
    pub(super) fn flow_models(&self, makes: Makes) -> Vec<MediaModel> {
        self.flows().iter().filter(|h| h.flow.makes == makes).map(|h| h.model.clone()).collect()
    }

    fn comfy(&self) -> Result<Comfy> {
        Comfy::new(&self.user_agent, &address(&self.settings.get().media.comfy)?)
    }

    /// Whether ComfyUI is there right now.
    pub async fn comfy_view(&self) -> Value {
        let address = self.settings.get().media.comfy.clone();
        let about = match self.comfy() {
            Ok(comfy) => comfy.about().await,
            Err(e) => Err(e),
        };
        match about {
            Ok((version, card)) => json!({ "address": address, "here": true, "version": version, "card": card }),
            Err(e) => json!({ "address": address, "here": false, "problem": e.message }),
        }
    }

    pub async fn comfy_runs(&self) -> Result<Vec<Run>> {
        self.comfy()?.runs().await
    }

    /// What can be set in a workflow. Nothing is kept yet.
    pub async fn read_flow(&self, from: &Source) -> Result<Value> {
        let comfy = self.comfy()?;
        let (graph, out) = match (&from.run, &from.graph) {
            (Some(run), None) => comfy.run(run).await?,
            (None, Some(graph)) => (comfy::graph(graph)?, vec![]),
            _ => return Err(Failure::invalid("Choose a run or a file.")),
        };
        // A file can be read without ComfyUI. Then the limits and the choices are not known.
        let info = match comfy.info(&comfy::classes(&graph)).await {
            Ok(info) => info,
            Err(_) if from.run.is_none() => BTreeMap::new(),
            Err(e) => return Err(e),
        };
        costs_nothing(&info)?;
        let reading = comfy::read(&graph, &info, &out)?;
        // Without ComfyUI nobody can say what is missing.
        let lacks: Vec<String> = match info.is_empty() {
            true => vec![],
            false => comfy::classes(&graph).into_iter().filter(|c| !info.contains_key(c)).collect(),
        };
        Ok(json!({ "graph": graph, "reading": reading, "lacks": lacks }))
    }

    pub fn flow_view(&self, id: &str) -> Result<Value> {
        let held = self.flow(id).ok_or_else(|| Failure::new(FailureKind::NotFound, "This workflow is not here."))?;
        serde_json::to_value(&held.flow).map_err(|e| Failure::failed(e.to_string()))
    }

    /// Takes a workflow over, or changes one that is here.
    pub fn keep_flow(&self, wish: Keep) -> Result<String> {
        let name = wish.name.trim();
        if name.is_empty() || name.chars().count() > NAME {
            return Err(Failure::invalid(format!("The name may have up to {NAME} letters.")));
        }
        if !matches!(wish.makes, Makes::Picture | Makes::Video | Makes::Music | Makes::Sound) {
            return Err(Failure::invalid("A workflow makes a picture, a video, music or a sound."));
        }
        let ending = wish.ending.trim().to_ascii_lowercase();
        if ending.is_empty() || ending.len() > 5 || !ending.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Failure::invalid("The ending of the file is not known."));
        }
        if wish.dials.len() > MOST_VALUES {
            return Err(Failure::invalid(format!("Up to {MOST_VALUES} values can stand in the form.")));
        }
        // The tools of the models use these names as well.
        let mut taken: HashSet<&str> = ["words", "path"].into();
        for dial in &wish.dials {
            let plain = dial.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && dial.id.len() <= 64;
            if dial.id.is_empty() || !plain || !taken.insert(&dial.id) || dial.goes == wish.words {
                return Err(Failure::invalid(format!("The value \"{}\" cannot be used like that.", dial.name)));
            }
            if dial.name.trim().is_empty() || dial.name.chars().count() > NAME {
                return Err(Failure::invalid(format!("The name of a value may have up to {NAME} letters.")));
            }
        }
        let old = wish.id.as_deref().map(|id| self.flow(id).ok_or("This workflow is not here.")).transpose();
        let old = old.map_err(|why| Failure::new(FailureKind::NotFound, why))?;
        if old.is_none() && self.flows().len() >= MOST_FLOWS {
            return Err(Failure::refused(format!("There are {MOST_FLOWS} workflows already. Remove one first.")));
        }
        let flow = Flow {
            id: old.map_or_else(|| new_id("flow"), |h| h.flow.id.clone()),
            name: name.into(),
            makes: wish.makes,
            graph: comfy::graph(&wish.graph)?,
            words: wish.words,
            seeds: wish.seeds,
            first: wish.first,
            ending,
            dials: wish.dials,
        };
        flow.check()?;
        let text = serde_json::to_string(&flow).map_err(|e| Failure::failed(e.to_string()))?;
        if text.len() > LARGEST {
            return Err(Failure::invalid("This workflow is too large."));
        }
        let (id, now) = (flow.id.clone(), self.clock.now());
        let sql =
            "INSERT INTO workflows(id, name, makes, flow_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(id) DO UPDATE SET name = ?2, makes = ?3, flow_json = ?4, updated_at = ?5";
        self.db
            .write(|tx| Ok(tx.execute(sql, params![id, flow.name, flow.makes.word(), text, now])?))
            .map_err(faulty)?;
        self.look_at_flows()?;
        Ok(id)
    }

    /// Forgets a workflow. ComfyUI keeps its own, and what was made stays.
    pub fn drop_flow(&self, id: &str) -> Result<()> {
        if self.waiting()?.iter().any(|p| p.model == id) {
            return Err(Failure::refused("Something is still to be made with this workflow. Stop that first."));
        }
        self.db.write(|tx| Ok(tx.execute("DELETE FROM workflows WHERE id = ?1", [id])?)).map_err(faulty)?;
        self.look_at_flows()
    }

    fn look_at_flows(&self) -> Result<()> {
        let all = load(&self.db).map_err(faulty)?;
        *self.flows.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = all;
        self.hub.changed("media");
        Ok(())
    }

    /// Has ComfyUI make it.
    pub(super) async fn at_comfy(
        self: &Arc<Self>,
        piece: &Piece,
        flow: &Flow,
        cancel: &CancellationToken,
    ) -> Result<Vec<Made>> {
        let comfy = self.comfy()?;
        // No model has to leave the card for a ComfyUI that is not there.
        let classes = comfy::classes(&flow.graph);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(stopped()),
            info = comfy.info(&classes) => costs_nothing(&info?)?,
        };
        let first = piece.first_id.as_deref().map(|id| self.picture(id)).transpose()?;
        let first = first.map(|(bytes, ending)| (format!("{}.{ending}", piece.id), bytes));
        // On another PC it does not take anything away from the models here.
        let here = providers::is_near(comfy.address());
        let _lent = if here {
            // Nobody knows before how much a workflow takes, so it gets the whole card.
            let need = self.local.machine(false).await.card_memory();
            Some(self.local.lend(need, &format!("the {}", piece.makes.word()), cancel).await?)
        } else {
            None
        };
        let folder = self.at_work_in().join(&piece.id);
        std::fs::create_dir_all(&folder)
            .map_err(|e| Failure::failed(tools::path::explain(&e, &folder, "The folder for it")))?;
        let told = |stand: Stand| self.stands(&piece.id, stand);
        let first = first.as_ref().map(|(name, bytes)| (name.as_str(), bytes.as_slice()));
        let (words, values) = (&piece.words, &piece.values);
        let out = comfy.make(flow, words, values, piece.seed, first, &piece.id, &folder, cancel, &told).await;
        let _ = std::fs::remove_dir_all(&folder);
        // The next one of the same kind would only load everything again.
        let again = self.waiting().is_ok_and(|all| all.iter().any(|p| p.id != piece.id && p.model == piece.model));
        if here && !again {
            comfy.leave().await;
        }
        out
    }
}
