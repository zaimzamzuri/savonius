//! The same as tools for a model: it may have a picture or a sound made, and put it into the project.

use super::{Makes, Media, Wish};
use crate::toolbox::{Helper, Offer, Scope, Work};
use domain::task::MediaStatus;
use local::media::{Dial, Kind};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use tools::{Access, Category, Change, Failure, FailureKind, Output, Plan, SideEffect};

pub struct Maker(pub Arc<Media>);

/// A video on a slow card takes long, and others may stand in line before it.
const PATIENCE: u64 = 6 * 60 * 60 * 1_000;
/// Letters of the words in the one line that says what is done.
const SHOWN: usize = 80;

fn name(makes: Makes) -> String {
    format!("make_{}", makes.word())
}

fn which(tool: &str) -> tools::Result<Makes> {
    Makes::ALL.into_iter().find(|m| name(*m) == tool).ok_or_else(|| Failure::invalid("There is no such tool."))
}

/// What the tool does, and what its words are to say.
fn said(makes: Makes) -> (&'static str, &'static str) {
    match makes {
        Makes::Picture => (
            "Makes a picture from a description",
            "What the picture shows, in whole sentences: who or what, where, the light and the style. Words that are to stand in the picture go in quotation marks.",
        ),
        Makes::Video => (
            "Makes a short clip without sound from a description",
            "What happens in the clip from its beginning to its end, how it looks, and how the camera moves.",
        ),
        Makes::Music => (
            "Makes a piece of music or a song",
            "The style, the instruments, the mood and the speed, such as: calm piano with soft strings, slow, warm.",
        ),
        Makes::Sound => (
            "Makes a sound from a description, such as rain, footsteps or an engine",
            "What is heard, in English, such as: heavy rain on a tin roof, distant thunder.",
        ),
        // Nobody asks for this one. The tools of the video editor do it by themselves.
        Makes::Words => ("", ""),
        Makes::Speech => {
            ("Reads a text aloud into a sound file", "The text exactly as it is to be read, without Markdown.")
        }
    }
}

fn describe(dial: &Dial) -> Value {
    let mut out = json!({ "description": format!("{}. {}", dial.name, dial.note).trim() });
    match dial.kind {
        Kind::Whole | Kind::Number => {
            out["type"] = json!(if dial.kind == Kind::Whole { "integer" } else { "number" });
            for (name, value) in [("minimum", dial.least), ("maximum", dial.most)] {
                if let Some(value) = value {
                    out[name] = if value.fract() == 0.0 { json!(value as i64) } else { json!(value) };
                }
            }
        }
        Kind::Choice => (out["type"], out["enum"]) = (json!("string"), json!(dial.choices)),
        Kind::Text | Kind::Lines => out["type"] = json!("string"),
    }
    out
}

impl Media {
    /// All five tools, whether they can be used now or not.
    pub fn tools(&self) -> Vec<Offer> {
        Makes::ALL.into_iter().map(|makes| self.offer(makes, true)).collect()
    }

    /// How the file ends that comes out now.
    fn ending(&self, makes: Makes) -> String {
        let flow = self.usual(makes).and_then(|m| self.flow(&m.id));
        flow.map_or_else(|| makes.ending().into(), |held| held.flow.ending.clone())
    }

    fn offer(&self, makes: Makes, project: bool) -> Offer {
        let (does, words) = said(makes);
        let mut fields = Map::new();
        fields.insert("words".into(), json!({ "type": "string", "description": words }));
        for dial in self.usual_or_suggested(makes).iter().flat_map(|m| &m.dials).filter(|d| d.first) {
            fields.insert(dial.id.clone(), describe(dial));
        }
        if project {
            let about =
                format!("Only if the project needs it as a file: where to save it, ending in .{}.", self.ending(makes));
            fields.insert("path".into(), json!({ "type": "string", "description": about }));
        }
        Offer {
            name: name(makes),
            title: format!("Make {}", makes.one()),
            description: format!(
                "{does}, with a model on this computer. It may take minutes. The user sees the result below your answer by themselves, so do not write links or pictures for it."
            ),
            category: Category::Utilities,
            access: Access::Free,
            side_effect: SideEffect::ChangesFiles,
            timeout_ms: PATIENCE,
            idempotent: false,
            needs_project: false,
            returns: "How it went, and the seed with which the same comes out again.".into(),
            source: "built in".into(),
            input: json!({ "type": "object", "properties": fields, "required": ["words"], "additionalProperties": false }),
        }
    }
}

/// Where the file goes in the project, if it is to go there.
fn target(ending: &str, args: &Value, scope: &Scope) -> tools::Result<Option<(PathBuf, String)>> {
    let Some(path) = args["path"].as_str().map(str::trim).filter(|p| !p.is_empty()) else { return Ok(None) };
    let workspace = scope.workspace.as_ref();
    let workspace = workspace.ok_or_else(|| Failure::invalid("There is no project here, so leave out \"path\"."))?;
    let file = workspace.target(path)?;
    if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case(ending)) || file.is_dir() {
        return Err(Failure::invalid(format!("The name of the file has to end in .{ending}.")));
    }
    let shown = workspace.show(&file);
    Ok(Some((file, shown)))
}

impl Helper for Maker {
    fn offers(&self, scope: &Scope) -> Vec<Offer> {
        let ready = Makes::ALL.into_iter().filter(|m| self.0.is_ready(*m));
        ready.map(|makes| self.0.offer(makes, scope.workspace.is_some())).collect()
    }

    fn plan(&self, tool: &str, args: &Value, scope: &Scope) -> tools::Result<Plan> {
        let makes = which(tool)?;
        let words = args["words"].as_str().unwrap_or_default().trim();
        let short: String = words.chars().take(SHOWN).collect();
        let dots = if short.len() < words.len() { "…" } else { "" };
        let what = format!("Make {}: {}{dots}", makes.one(), short.replace('\n', " "));
        let Some((file, shown)) = target(&self.0.ending(makes), args, scope)? else {
            let mut plan = Plan::new(Access::Free, what);
            plan.details = args.clone();
            return Ok(plan);
        };
        let mut plan = Plan::new(Access::Write, format!("{what}, and save it as {shown}"));
        plan.details = args.clone();
        plan.details["path"] = json!(shown);
        plan.details["new"] = json!(!file.exists());
        plan.about = vec![shown];
        Ok(plan)
    }

    fn run<'a>(&'a self, tool: &'a str, args: &'a Value, _: &'a Plan, scope: &'a Scope) -> Work<'a> {
        Box::pin(async move {
            let makes = which(tool)?;
            let mut values = args.as_object().cloned().unwrap_or_default();
            values.retain(|name, _| name != "words" && name != "path");
            let wish = Wish {
                makes,
                model: None,
                words: args["words"].as_str().unwrap_or_default().into(),
                values,
                seed: None,
                first: None,
                conversation_id: scope.conversation_id.clone(),
                run_id: scope.run_id.clone(),
            };
            let piece = self.0.make(&wish).await?;
            let piece = self.0.wait(&piece.id, &scope.cancel).await?;
            let file = match (piece.status, &piece.artifact_id) {
                (MediaStatus::Done, Some(file)) => file.clone(),
                (MediaStatus::Failed, _) => return Err(Failure::failed(piece.problem.unwrap_or_default())),
                _ => return Err(Failure::new(FailureKind::Cancelled, "The user has stopped it.")),
            };
            let length = piece.seconds.map(|s| format!(", {s:.1} seconds")).unwrap_or_default();
            let summary = format!("Made {}{length}", makes.one());
            let mut text = format!(
                "It is done with {} (seed {}{length}). The user sees it below your answer, and in the gallery of the app.",
                piece.model_name, piece.seed
            );
            let mut out = Output::new(summary, "");
            out.data = json!({ "media": piece.id });
            // It took a while. The project may look different by now.
            let ending = piece.name.as_deref().and_then(|n| n.rsplit_once('.')).map_or(makes.ending(), |(_, e)| e);
            if let Some((path, shown)) = target(ending, args, scope)? {
                let own = |e: store::Error| Failure::failed(e.to_string());
                let bytes = self.0.shelf.bytes(&file).map_err(own)?;
                let old = std::fs::read(&path).ok();
                let kept = old.map(|old| {
                    let kept = self.0.shelf.add(&scope.owner(), &shown, "application/octet-stream", &old);
                    kept.map(|a| a.id).map_err(own)
                });
                let before = kept.transpose()?;
                tools::write_whole(&path, &shown, &bytes)?;
                text.push_str(&format!(" It is saved as {shown}."));
                out.data["path"] = json!(shown);
                out.changes = vec![Change { path: shown, before, after_hash: Some(tools::hash(&bytes)) }];
            }
            out.text = text;
            Ok(out)
        })
    }
}
