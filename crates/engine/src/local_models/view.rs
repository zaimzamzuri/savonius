//! Everything the page My PCs shows about this computer, in one piece.

use super::files::{Active, Download};
use super::{LocalModels, Standing, State, Tuning, seen_by};
use crate::registry::THIS_PC;
use local::advice::advise;
use local::fit::{fit, rough};
use local::huggingface::usual;
use local::library::Model;
use local::machine::{self, Drive, DriveKind, GIB, Machine};
use local::openvino;
use local::program::Runs;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tools::Result;

/// A drive is worth naming when it has so much more room than the one that is used.
const MORE: u64 = 20 * GIB;

impl LocalModels {
    /// The files of a model on Hugging Face, and how each choice would fit here.
    pub async fn page_of(&self, repo: &str) -> Result<Value> {
        let page = self.look_at(repo).await?;
        let machine = seen_by(page.runs, &Tuning::default(), &self.machine(false).await);
        let mut out = json!(page);
        let shown = out["variants"].as_array_mut().into_iter().flatten();
        for (variant, known) in shown.zip(&page.variants) {
            variant["fit"] = json!(fit(rough(known.size), &machine));
        }
        out["usual"] = json!(usual(&page.variants).map(|v| &v.label));
        Ok(out)
    }

    pub async fn view(self: &Arc<Self>) -> Value {
        let machine = self.machine(false).await;
        let folder = self.folder();
        let place = folder.clone();
        let read = tokio::task::spawn_blocking(move || (machine::drives(), machine::room(&place)));
        let (drives, room) = read.await.unwrap_or_default();
        let downloads = self.downloads().unwrap_or_default();
        let local = self.settings.get().local.clone();
        let s = self.state();
        let models: Vec<Value> = s.models.iter().map(|m| self.model_view(&s, m, &machine)).collect();
        let picks = advise(self.picks.clone(), &machine).into_iter().map(|a| {
            let first = a.pick.files.first().map(|f| format!("{}/{}", a.pick.repo, f.path)).unwrap_or_default();
            let here = s.models.iter().any(|m| m.place() == first);
            let mut one = json!(a);
            one["here"] = json!(here);
            one["page"] = json!(format!("https://huggingface.co/{}", a.pick.repo));
            one
        });
        let more: Vec<Runs> =
            [Runs::Strata, Runs::Betelgeuse].into_iter().filter(|r| self.suits(&s, *r, &machine)).collect();
        let strata = if more.contains(&Runs::Strata) { self.strata_view(&s.models, &machine) } else { vec![] };
        let more: Vec<Value> = more.into_iter().map(|r| self.engine_view(&s, r, &machine)).collect();
        json!({
            "folder": {
                "path": folder, "usual": local.folder.is_empty(), "room": room,
                "better": better(&drives, &folder, room.unwrap_or(u64::MAX)),
            },
            "engine": self.engine_view(&s, Runs::Llama, &machine),
            // MLX on a Mac, OpenVINO on a PC with a chip by Intel. Null: this computer can have neither.
            "other": self.other.as_ref().map(|o| self.engine_view(&s, o.models.runs, &machine)),
            // The two that some computers can have besides. Those that this one cannot have are left out.
            "more": more,
            "strata": strata,
            "models": models,
            "picks": picks.collect::<Vec<_>>(),
            "downloads": downloads.iter().map(|d| download_view(d, s.active.as_ref())).collect::<Vec<_>>(),
            "optimizing": s.optimizing.as_ref().map(|o| json!({
                "id": o.id, "title": o.title, "goal": o.goal, "what": o.what, "tried": o.tried, "begun": o.begun, "until": o.until,
            })),
            "machine": machine,
            "drives": drives,
        })
    }

    /// This computer can have it, or has had it.
    fn suits(&self, s: &State, runs: Runs, machine: &Machine) -> bool {
        let can = self.builds(runs).is_some_and(|b| !b.fitting(machine).is_empty() || b.wants_macos(machine).is_some());
        can || !matches!(s.motor(runs).standing, Standing::Missing)
    }

    pub(super) fn engine_view(&self, s: &State, runs: Runs, machine: &Machine) -> Value {
        let (Some(all), motor) = (self.builds(runs), s.motor(runs)) else { return Value::Null };
        let fitting: Vec<&str> = all.fitting(machine).iter().map(|b| b.id.as_str()).collect();
        // Of the others the one that fits is taken, and there is nothing to choose.
        let choices = all.builds.iter().filter(|b| runs == Runs::Llama || Some(&b.id.as_str()) == fitting.first()).map(|b| {
            json!({ "id": b.id, "name": b.name, "size": b.size(), "card": b.needs_card(), "fits": fitting.contains(&b.id.as_str()) })
        });
        let (state, there, old) = match &motor.standing {
            Standing::Missing => ("missing", None, None),
            Standing::Old(version) => ("old", None, Some(version)),
            Standing::Ready(e) => {
                let mut there = json!({ "build": e.build, "name": e.name, "card": e.card, "devices": e.devices });
                if runs == Runs::OpenVino {
                    // It lists nothing itself, but it always takes the first graphics that it can work with.
                    let first = openvino::graphics(machine).next().map_or(&machine.processor.name, |c| &c.name);
                    there["devices"] = json!([first]);
                }
                if runs == Runs::Strata {
                    // Its setup finds the card. It takes one by NVIDIA before any other.
                    there["devices"] = json!(machine.cards.iter().map(|c| &c.name).collect::<Vec<_>>());
                }
                ("ready", Some(there), None)
            }
        };
        json!({
            "runs": runs, "state": state, "there": there, "old": old, "first": fitting.first(), "lacks": self.lacks(runs, machine),
            "version": all.version, "released": all.released, "licence": all.licence, "page": all.page,
            "choices": choices.collect::<Vec<_>>(),
            "work": motor.work.as_ref().map(|w| json!({
                "name": w.name, "size": w.size, "done": w.progress.done.load(Ordering::Relaxed), "waits": w.progress.waits(),
            })),
            "problem": motor.problem,
        })
    }

    fn model_view(&self, s: &State, m: &Model, machine: &Machine) -> Value {
        let kept = s.kept.get(m.place()).cloned().unwrap_or_default();
        let settings = self.settings_of(s, m, &kept);
        let need = kept.need(m, &settings);
        let by_size = fit(need, &seen_by(m.runs, &settings, machine));
        let offer = self.strata.as_ref().and_then(|s| s.at(m.place()));
        let fits = offer.map_or(by_size, |o| o.fit(by_size, machine));
        let state = match s.loaded.get(&m.id) {
            _ if s.starting.iter().any(|c| c.id == m.id) => "loading",
            Some(l) if l.is_busy() => "busy",
            Some(_) => "ready",
            None if s.leaving.contains(&m.id) => "leaving",
            // It is one of the small ones.
            None if s.helpers.iter().flatten().any(|h| h.place == m.place()) => "ready",
            None => "off",
        };
        let runner = self.runner(s, m, &kept.tuning);
        let engine = match &s.motor(runner).standing {
            Standing::Ready(e) => e.mark.as_str(),
            _ => "",
        };
        let coming = s.active.iter().any(|a| m.files.iter().any(|f| a.places.contains(f)));
        json!({
            "id": m.id, "route_id": format!("{THIS_PC}:{}", m.id), "title": m.title(), "name": m.name, "label": m.label,
            "place": m.place(), "size": m.size, "runs": m.runs, "runner": runner, "facts": m.facts, "eyes": m.eyes, "helpers": m.helpers,
            "state": state, "coming": coming, "problem": m.problem.as_ref().or(s.problems.get(&m.id)),
            "need": need, "fit": fits,
            "tuning": kept.tuning, "context": settings.context(&m.facts), "abilities": kept.able(), "ran": kept.ran_so(),
            "outcome": kept.outcome, "tuned_at": kept.tuned_at, "used_at": kept.used_at,
            // Another card, driver or llama.cpp may want other settings.
            "tuned_here": kept.tuned_for.as_ref().map(|mark| *mark == format!("{} | {engine}", machine.mark())),
        })
    }
}

/// Bytes a second, once there is something to go by.
fn speed(a: &Active, done: u64) -> Option<u64> {
    let (first, seconds) = (a.at_first.load(Ordering::Relaxed), a.begun.elapsed().as_secs_f64());
    (first <= done && seconds >= 2.0).then(|| ((done - first) as f64 / seconds) as u64)
}

pub(super) fn download_view(d: &Download, active: Option<&Active>) -> Value {
    let mut out = json!(d);
    out["size"] = json!(d.size());
    if let Some(a) = active.filter(|a| a.id == d.id) {
        let done = a.progress.done.load(Ordering::Relaxed);
        out["state"] = json!("loading");
        out["done"] = json!(done);
        out["speed"] = json!(speed(a, done));
        out["waits"] = json!(a.progress.waits());
    }
    out
}

/// A fast drive with clearly more room than the one with the folder for models.
fn better(drives: &[Drive], folder: &Path, room: u64) -> Option<String> {
    let here = drives.iter().find(|d| folder.starts_with(&d.path));
    let slow = here.is_some_and(|d| d.kind == DriveKind::Disk);
    let suits = |d: &&Drive| {
        d.kind != DriveKind::Disk
            && !folder.starts_with(&d.path)
            && d.free > MORE
            && (slow || d.free > room.saturating_add(MORE))
    };
    drives.iter().filter(suits).max_by_key(|d| d.free).map(|d| d.path.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_with_more_room_is_named() {
        let drive = |path: &str, free: u64, kind: DriveKind| Drive {
            path: path.into(),
            free: free * GIB,
            kind,
            ..Default::default()
        };
        let folder = Path::new(if cfg!(windows) { "C:\\data\\models" } else { "/c/data/models" });
        let names = if cfg!(windows) { ["C:\\", "E:\\", "F:\\"] } else { ["/c", "/e", "/f"] };
        let all = [
            drive(names[0], 49, DriveKind::Ssd),
            drive(names[1], 79, DriveKind::Ssd),
            drive(names[2], 203, DriveKind::Disk),
        ];
        assert_eq!(better(&all, folder, 49 * GIB).as_deref(), Some(names[1]));
        assert_eq!(better(&all, folder, 70 * GIB), None);
        let slow = [drive(names[0], 300, DriveKind::Disk), all[1].clone()];
        assert_eq!(better(&slow, folder, 300 * GIB).as_deref(), Some(names[1]));
    }
}
