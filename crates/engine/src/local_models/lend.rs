//! What makes pictures and sounds needs the same room as the models that answer. It gets it for one job at a time, and the
//! models come back when somebody asks them something.

use super::files::Download;
use super::view::download_view;
use super::{LocalModels, Standing, faulty, stopped};
use crate::settings::Voice as Wishes;
use domain::ids::is_plain;
use local::fit::Need;
use local::huggingface::Remote;
use local::media::{MediaModel, Part, Workshop};
use local::small::{Does, SmallModel};
use local::tuning::Tuning;
use serde_json::Value;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::MutexGuard;
use tokio_util::sync::CancellationToken;
use tools::{Failure, Result};

/// No model is loaded as long as somebody has this.
pub(crate) struct Lent<'a> {
    of: &'a LocalModels,
    _gate: MutexGuard<'a, ()>,
}

impl Drop for Lent<'_> {
    fn drop(&mut self) {
        let mut s = self.of.state();
        s.lent = None;
        s.left_at = Some(Instant::now());
    }
}

impl LocalModels {
    pub fn workshop(&self) -> &Workshop {
        &self.workshop
    }

    /// The models for pictures and sounds that have all of their files here.
    pub fn makers(&self) -> std::collections::HashSet<String> {
        self.state().makers.clone()
    }

    /// Waits until nothing else is loaded or tried out, and then makes room on the card. `what`: "the picture".
    pub(crate) async fn lend(self: &Arc<Self>, need: u64, what: &str, cancel: &CancellationToken) -> Result<Lent<'_>> {
        let work = async {
            let gate = self.gate.lock().await;
            self.state().lent = Some(what.to_string());
            let lent = Lent { of: self, _gate: gate };
            self.hush(|h| h.card).await;
            let need = Need { all: need, core: need, experts: false, read: 0 };
            // With less than that the program puts parts of its model aside, so it is tried in any case.
            self.make_room(need, &Tuning::default(), true, true, &|_| {}).await?;
            Ok(lent)
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(stopped()),
            _ = self.closed.cancelled() => Err(stopped()),
            out = work => out,
        }
    }

    /// If these files belong to what makes pictures and sounds: a name for them, the state of their page, and the files.
    pub(super) fn parts_for(&self, wish: &super::Wish) -> Option<(String, String, Vec<Remote>)> {
        let mut found: Vec<(&MediaModel, &Part)> = Vec::new();
        for path in &wish.files {
            let all = self.workshop.models.iter().flat_map(|m| m.parts.iter().map(move |p| (m, p)));
            found.push(all.into_iter().find(|(_, p)| p.repo == wish.repo && p.path == *path)?);
        }
        let (model, part) = *found.first()?;
        let name = if part.what.is_empty() { model.name.clone() } else { format!("{}: {}", model.name, part.what) };
        Some((name, part.revision.clone(), found.iter().map(|(_, p)| p.file()).collect()))
    }

    /// Brings every file of such a model that is not here yet. The page shows how they come in.
    pub async fn bring_maker(self: &Arc<Self>, id: &str) -> Result<()> {
        let model = self.workshop.model(id).ok_or_else(|| Failure::invalid("There is no such model."))?;
        let folder = self.folder();
        for part in model.parts.iter().filter(|p| !p.is_here(&folder)) {
            let its =
                |d: &super::files::Download| d.repo == part.repo && d.files.iter().any(|f| f.file.path == part.path);
            match self.downloads()?.into_iter().find(its) {
                Some(d) if d.state == "waiting" => {}
                Some(d) => self.resume_download(&d.id)?,
                None => {
                    let wish = super::Wish { repo: part.repo.clone(), files: vec![part.path.clone()] };
                    self.order(&wish).await?;
                }
            }
        }
        Ok(())
    }

    /// Deletes the files of such a model. What another one here needs as well, or what also answers in the chat, stays.
    pub async fn drop_maker(self: &Arc<Self>, id: &str) -> Result<()> {
        let model = self.workshop.model(id).ok_or_else(|| Failure::invalid("There is no such model."))?;
        let makers = self.makers();
        let needed = |p: &&Part| {
            let mut others = self.workshop.models.iter().filter(|m| m.id != id && makers.contains(&m.id));
            p.answers || others.any(|m| m.parts.iter().any(|o| o.place() == p.place()))
        };
        let gone: Vec<String> = model.parts.iter().filter(|p| !needed(p)).map(Part::place).collect();
        for d in self.downloads()? {
            if d.files.iter().any(|f| gone.contains(&format!("{}/{}", d.repo, f.file.path))) && is_plain(&d.id) {
                self.give_up_download(&d.id).await?;
            }
        }
        let folder = self.folder();
        let work =
            tokio::task::spawn_blocking(move || gone.iter().try_for_each(|p| super::files::take_away(&folder, p)));
        work.await.map_err(|e| Failure::failed(e.to_string()))??;
        self.look().await;
        Ok(())
    }

    /// The setting under which something of the app is remembered.
    pub(crate) fn noted<T: serde::de::DeserializeOwned>(&self, key: &str) -> Option<T> {
        self.db.setting::<T>(key).unwrap_or_else(|e| {
            tracing::error!("{key}: {e}");
            None
        })
    }
    pub(crate) fn note<T: serde::Serialize>(&self, key: &str, value: &T) -> Result<()> {
        self.db.set_setting(key, value).map_err(faulty)
    }
}

impl LocalModels {
    /// The small model that would do this now, and whether it is here.
    pub(crate) fn small_one(&self, does: Does, how: &Wishes) -> Option<(SmallModel, bool)> {
        let model = self.small_model(does, how)?.clone();
        let ready = matches!(self.state().standing, Standing::Ready(_));
        let here = ready && self.state().small.contains(&model.id);
        Some((model, here))
    }

    /// Everything that is on its way, each with the places of its files below the folder for models.
    pub(crate) fn coming(&self) -> Vec<Value> {
        let all = self.downloads().unwrap_or_default();
        let s = self.state();
        let one = |d: &Download| {
            let mut out = download_view(d, s.active.as_ref());
            out["places"] = d.files.iter().map(|f| format!("{}/{}", d.repo, f.file.path)).collect();
            out
        };
        all.iter().map(one).collect()
    }
}
