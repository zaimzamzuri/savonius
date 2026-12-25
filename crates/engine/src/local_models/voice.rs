//! What listens, and what reads aloud. Each is a small model in a program of its own, beside the ones that answer. It starts
//! when somebody wants to speak or to hear an answer, and ends after a while without work. What is said is written down
//! nowhere here: not in the books, not in the log.

use super::view::download_view;
use super::{Engine, LocalModels, SETTLES, Standing, Wish, lock, patience, stopped};
use crate::settings::Voice as Wishes;
use domain::redact::Redactor;
use local::fit::Need;
use local::machine::{GIB, Machine};
use local::size_words;
use local::tuning::Tuning;
use local::voice::{Does, Voice, VoiceModel};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tools::{Failure, FailureKind, Result};

/// One of them, while it is in memory.
pub(super) struct Helper {
    does: Does,
    id: String,
    /// The file of the model, below the folder for models.
    pub(super) place: String,
    /// It works on the graphics card.
    pub(super) card: bool,
    voice: Voice,
    /// It works on one thing at a time.
    turn: tokio::sync::Mutex<()>,
    used_at: Mutex<Instant>,
    redactor: Arc<Redactor>,
}

impl Helper {
    fn used(&self) {
        *lock(&self.used_at) = Instant::now();
    }
    pub(super) fn is_idle(&self, since: Duration) -> bool {
        self.turn.try_lock().is_ok() && lock(&self.used_at).elapsed() >= since
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.redactor.forget(&self.voice.running.key);
    }
}

impl LocalModels {
    /// The one that is wished for, as soon as it is here. Until then, or without a choice: the first one that is here, or else
    /// the one that the app suggests.
    fn voice_model(&self, does: Does, how: &Wishes) -> Option<&VoiceModel> {
        let wish = match does {
            Does::Listen => &how.listens,
            Does::Read => &how.reads,
        };
        let here = self.state().voices.clone();
        let kind = || self.voices.iter().filter(|v| v.does == does);
        let chosen = kind().find(|v| v.id == *wish);
        let first = || kind().find(|v| here.contains(&v.id)).or(chosen).or_else(|| kind().next());
        chosen.filter(|v| here.contains(&v.id)).or_else(first)
    }

    /// Gives what listens or reads aloud, and starts it first if it has to be.
    async fn helper(self: &Arc<Self>, does: Does, how: &Wishes) -> Result<Arc<Helper>> {
        let at = does as usize;
        let _alone = self.wakes[at].lock().await;
        let model = self.voice_model(does, how).ok_or_else(|| Failure::failed("There is no model for speech."))?;
        let now = self.state().helpers[at].clone();
        if let Some(helper) = now.filter(|h| h.id == model.id && h.voice.running.alive()) {
            helper.used();
            return Ok(helper);
        }
        self.not_now()?;
        let (engine, folder) = (self.engine()?, self.folder());
        if !model.is_here(&folder) {
            let words = format!("{} is not here yet. One click in Settings, on the page Voice, brings it.", model.name);
            return Err(Failure::new(FailureKind::NotFound, words));
        }
        // The one that was chosen before.
        self.hush(|h| h.does == does).await;
        // Whoever comes to the card first is loaded first, and the other one sees what is left.
        let _gate = if model.card { Some(self.turn_to_load().await?) } else { None };
        self.room_for_voice(model, &engine).await?;
        let voice = Voice::start(&engine.program, model, &folder, patience(model.size()), &self.closed).await?;
        self.redactor.learn(&voice.running.key);
        tracing::info!("{} is in memory after {:.1} s", model.name, voice.running.loading);
        let [place, _] = model.places();
        let helper = Arc::new(Helper {
            does,
            id: model.id.clone(),
            place,
            card: model.card,
            voice,
            turn: Default::default(),
            used_at: Mutex::new(Instant::now()),
            redactor: self.redactor.clone(),
        });
        {
            let mut s = self.state();
            // Optimize may have begun in the meantime. Nothing else may run beside it.
            if s.optimizing.is_none() {
                s.helpers[at] = Some(helper.clone());
                drop(s);
                self.hub.changed("local");
                return Ok(helper);
            }
        }
        helper.voice.running.stop().await;
        self.not_now()?;
        Err(stopped())
    }

    /// Waits until no other model is being loaded, but not for Optimize, which takes minutes.
    async fn turn_to_load(&self) -> Result<tokio::sync::MutexGuard<'_, ()>> {
        loop {
            self.not_now()?;
            if let Ok(gate) = self.gate.try_lock() {
                return Ok(gate);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// A model that has nothing to do may leave for it, but none that is writing an answer.
    async fn room_for_voice(self: &Arc<Self>, model: &VoiceModel, engine: &Engine) -> Result<()> {
        let need = Need { all: model.memory, core: model.memory, experts: false };
        if !model.card {
            let processor = Tuning { card_layers: Some(0), ..Default::default() };
            return self.make_room(need, &processor, false, false, &|_| {}).await.map(|_| ());
        }
        if !engine.card || !fits(model, &self.machine(false).await) {
            return Err(Failure::failed(format!(
                "{} needs a graphics card with {} to spare. Choose another voice in Settings, on the page Voice.",
                model.name,
                size_words(model.memory)
            )));
        }
        loop {
            let free = self.make_room(need, &Tuning::default(), false, false, &|_| {}).await?.card_free();
            if free >= model.memory {
                return Ok(());
            }
            if self.state().left_at.is_none_or(|at| at.elapsed() >= SETTLES) {
                return Err(Failure::failed(format!(
                    "There is not enough free memory on the graphics card: {} needs about {}, and {} are free right now. Close other programs that use the card, or choose another voice in Settings.",
                    model.name,
                    size_words(model.memory),
                    size_words(free)
                )));
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }

    /// Takes those out of the memory that are named. True if there were some.
    pub(super) async fn hush(&self, leaves: impl Fn(&Helper) -> bool) -> bool {
        let gone: Vec<Arc<Helper>> = self.state().helpers.iter_mut().filter_map(|h| h.take_if(|h| leaves(h))).collect();
        for helper in &gone {
            helper.voice.running.stop().await;
        }
        if gone.is_empty() {
            return false;
        }
        self.state().left_at = Some(Instant::now());
        self.hub.changed("local");
        true
    }

    /// Whether what listens or reads aloud runs from this file.
    pub(super) fn speaks_from(&self, place: &str) -> bool {
        self.state().helpers.iter().flatten().any(|h| h.place == place)
    }

    /// Gets it ready, so that the first words need not wait for it.
    pub async fn wake_voice(self: &Arc<Self>, does: Does, how: &Wishes) -> Result<()> {
        self.helper(does, how).await.map(|_| ())
    }

    /// Writes down what somebody says. Nothing comes back for noise and for silence.
    pub async fn hear(self: &Arc<Self>, sound: &[u8], how: &Wishes) -> Result<String> {
        let helper = self.helper(Does::Listen, how).await?;
        let _turn = helper.turn.lock().await;
        let knows = self.voices.iter().any(|v| v.id == helper.id && v.languages.contains(&how.language));
        let out = helper.voice.hear(sound, if knows { &how.language } else { "" }).await;
        self.done_with(&helper, out).await
    }

    /// Reads one or two sentences aloud, as a WAV file.
    pub async fn say(self: &Arc<Self>, text: &str, how: &Wishes) -> Result<Vec<u8>> {
        let helper = self.helper(Does::Read, how).await?;
        let _turn = helper.turn.lock().await;
        let model = self.voices.iter().find(|v| v.id == helper.id);
        let speaker = model.and_then(|m| m.speaker(&how.speaker)).map(|s| s.id.as_str());
        let speed = how.speed.clamp(SLOWEST, FASTEST);
        let speed = if model.is_some_and(|m| m.speed) { speed } else { 1.0 };
        let out = helper.voice.say(text, speaker.unwrap_or_default(), speed).await;
        self.done_with(&helper, out).await
    }

    async fn done_with<T>(&self, helper: &Arc<Helper>, out: Result<T>) -> Result<T> {
        helper.used();
        // Once its memory was not enough, llama.cpp answers everything with an error until it is started again.
        if out.as_ref().is_err_and(|e| e.kind == FailureKind::Failed) {
            self.hush(|h| std::ptr::eq(h, Arc::as_ptr(helper))).await;
        }
        out.map_err(|e| self.not_now().err().unwrap_or(e))
    }

    /// One click: whatever these models still lack is brought here, llama.cpp as well. The page shows how it goes on.
    pub async fn set_up_voice(self: &Arc<Self>, ids: &[String]) -> Result<()> {
        let folder = self.folder();
        for id in ids {
            let model = self.voices.iter().find(|v| v.id == *id);
            let model = model.ok_or_else(|| Failure::invalid("There is no such model for speech."))?;
            if model.is_here(&folder) {
                continue;
            }
            match self.downloads()?.into_iter().find(|d| d.repo == model.repo) {
                Some(d) if d.state == "waiting" => {}
                Some(d) => self.resume_download(&d.id)?,
                None => {
                    let files = model.files.iter().map(|f| f.path.clone()).collect();
                    self.order(&Wish { repo: model.repo.clone(), files }).await?;
                }
            }
        }
        let missing = {
            let s = self.state();
            s.work.is_none() && !matches!(s.standing, Standing::Ready(_))
        };
        if missing { self.install() } else { Ok(()) }
    }

    /// What there is for speech, what of it is here, and which of it is used.
    pub async fn voice_view(&self, how: &Wishes) -> Value {
        let ready = matches!(self.state().standing, Standing::Ready(_));
        let machine = self.machine(false).await;
        let used = [Does::Listen, Does::Read].map(|does| self.voice_model(does, how).map(|m| m.id.clone()));
        let downloads = self.downloads().unwrap_or_default();
        let s = self.state();
        let models = self.voices.iter().map(|v| {
            let coming = downloads.iter().find(|d| d.repo == v.repo).map(|d| download_view(d, s.active.as_ref()));
            let [place, _] = v.places();
            // Under this name the page can delete it.
            let file = s.models.iter().find(|m| m.place() == place).map(|m| m.id.as_str());
            json!({
                "id": v.id, "does": v.does, "name": v.name, "about": v.about, "licence": v.licence, "size": v.size(),
                "page": format!("https://huggingface.co/{}", v.repo), "languages": v.languages, "speakers": v.speakers,
                "speed": v.speed, "card": v.card, "fits": fits(v, &machine), "here": s.voices.contains(&v.id), "file": file, "coming": coming,
            })
        });
        json!({
            "models": models.collect::<Vec<_>>(), "listens": used[0], "reads": used[1],
            "engine": if ready { json!({ "state": "ready" }) } else { self.engine_view(&s, &machine) },
        })
    }
}

/// Whoever wants to hear something says so just before the question, and then the voice stays beside the model that answers.
pub(super) const NEEDED: Duration = Duration::from_secs(60);

/// Whether this computer has what it needs. The screen and other windows keep some of the card.
fn fits(model: &VoiceModel, machine: &Machine) -> bool {
    !model.card || machine.card_memory() >= model.memory + GIB
}

pub(crate) const SLOWEST: f64 = 0.5;
pub(crate) const FASTEST: f64 = 2.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_models::tests::{Faces, SMALL, ask, awake, sample, shown, stand_in, until};
    use crate::local_models::{Goal, StandIn};
    use crate::testkit::Lab;
    use domain::clock::SystemClock;
    use local::huggingface::Remote;
    use local::library::below;
    use local::machine::{Card, Memory};
    use local::pretend::{BREAKS, SLOWLY, spoken};
    use local::sample::Sample;
    use local::voice::Speaker;
    use std::sync::atomic::Ordering;

    /// One with files of a few bytes in the place of a gigabyte.
    fn small(id: &str, does: Does, files: [&[u8]; 2]) -> VoiceModel {
        // The one that the pretend Hugging Face has, or one of its own for each.
        let repo = if files[0].len() > 9 { "maker/Small-GGUF".into() } else { format!("maker/{id}-GGUF") };
        let folder = local::sample::folder();
        let file = |path: String, bytes: &[u8]| {
            std::fs::write(folder.join("one"), bytes).unwrap();
            Remote { path, size: bytes.len() as u64, sha256: tools::hash_file(&folder.join("one")).unwrap() }
        };
        let files = [file(format!("{id}.gguf"), files[0]), file(format!("mmproj-{id}.gguf"), files[1])];
        std::fs::remove_dir_all(&folder).unwrap();
        let speaker = |id: &str| Speaker { id: id.into(), name: id.into() };
        VoiceModel {
            id: id.into(),
            does,
            name: format!("The {id}"),
            about: String::new(),
            repo,
            revision: "0123456789abcdef".into(),
            licence: "apache-2.0".into(),
            languages: vec!["en".into(), "ms".into()],
            files,
            memory: 9,
            card: false,
            speed: true,
            speakers: if does == Does::Read { vec![speaker("af_heart"), speaker("af_sky")] } else { vec![] },
        }
    }

    /// All kinds are here, and models that answer.
    async fn speaking(stand_in: StandIn) -> Lab {
        let two: [&[u8]; 2] = [b"one", b"two"];
        let large = VoiceModel { card: true, memory: 4 * GIB, ..small("large", Does::Read, two) };
        let voices = vec![small("listens", Does::Listen, two), small("reads", Does::Read, two), large];
        let lab = Lab::built(Arc::new(SystemClock), StandIn { voices: Some(voices.clone()), ..stand_in });
        let folder = lab.local.folder();
        for name in ["Small", "no-memory"] {
            sample(name).write(&folder.join(format!("maker/{name}-GGUF/{name}-Q4_K_M.gguf")));
        }
        for place in voices.iter().flat_map(VoiceModel::places) {
            let file = below(&folder, &place);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, if place.contains("mmproj") { "two" } else { "one" }).unwrap();
        }
        lab.local.look().await;
        lab
    }

    /// A computer without a graphics card and with so much free RAM, depending on how many models are in memory.
    fn computer(free: fn(usize) -> u64) -> StandIn {
        let machine =
            move |there: usize| Machine { memory: Memory { total: 32 * GIB, free: free(there) }, ..Default::default() };
        StandIn { machine: Some(Arc::new(machine)), ..stand_in(1) }
    }

    fn how(lab: &Lab) -> Wishes {
        lab.settings.get().voice.clone()
    }

    fn in_memory(lab: &Lab) -> usize {
        lab.local.state().helpers.iter().flatten().count()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn they_come_when_somebody_speaks_and_leave_again() {
        let lab = speaking(computer(|_| 16 * GIB)).await;
        assert_eq!(in_memory(&lab), 0);
        let hear = async |words: &str| lab.local.hear(&spoken(words), &how(&lab)).await.unwrap();
        assert_eq!(hear("Make it green.").await, "Make it green.");
        lab.settings.change(|s| s.voice.language = "ms".into()).unwrap();
        assert_eq!(hear("Jadikan hijau.").await, "Jadikan hijau. (ms)");
        lab.settings.change(|s| s.voice.language = "tlh".into()).unwrap();
        assert_eq!(hear("Hello").await, "Hello", "the model does not know that language, so it finds out itself");
        assert_eq!(in_memory(&lab), 1);

        let say = async |speaker: Option<&str>, speed: Option<f64>| {
            let mut how = how(&lab);
            how.speaker = speaker.map_or(how.speaker, str::to_string);
            how.speed = speed.unwrap_or(how.speed);
            lab.local.say("It is green.", &how).await.unwrap()
        };
        assert_eq!(say(None, None).await, spoken("af_heart 1: It is green."));
        lab.settings.change(|s| (s.voice.speaker, s.voice.speed) = ("af_sky".into(), 1.25)).unwrap();
        assert_eq!(say(None, None).await, spoken("af_sky 1.25: It is green."));
        assert_eq!(say(Some("af_heart"), Some(9.0)).await, spoken("af_heart 2: It is green."));
        assert_eq!(in_memory(&lab), 2);
        // One that broke is started again by the next sentence.
        let e = lab.local.say(BREAKS, &how(&lab)).await.unwrap_err();
        assert!(e.message.contains("answers with an error"), "{e:?}");
        assert_eq!(in_memory(&lab), 1);
        assert_eq!(say(None, None).await, spoken("af_sky 1.25: It is green."));
        assert!(lab.local.say("", &how(&lab)).await.is_err());
        assert_eq!(in_memory(&lab), 2, "a text that makes no sense is not its fault");
        let view = lab.local.voice_view(&how(&lab)).await;
        assert_eq!((view["listens"].as_str(), view["reads"].as_str()), (Some("listens"), Some("reads")), "{view}");
        assert!(view["engine"]["state"] == "ready" && view["models"][0]["here"] == true, "{view}");

        // Its key is a secret as long as it is good for something.
        let helper = lab.local.state().helpers[0].clone().unwrap();
        let key = helper.voice.running.key.clone();
        assert!(!lab.redactor.clean(&key).contains(&key));
        lab.local.tidy();
        assert_eq!(in_memory(&lab), 2, "they were needed a moment ago");
        // A computer that was just switched on does not know a time that long ago.
        if let Some(before) = Instant::now().checked_sub(Duration::from_secs(601)) {
            *lock(&helper.used_at) = before;
            drop(helper);
            lab.local.tidy();
            until("the one that listens leaves", || in_memory(&lab) == 1).await;
            until("its key is forgotten", || lab.redactor.clean(&key) == key).await;
            assert_eq!(hear("Hello again").await, "Hello again");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn nothing_speaks_while_optimize_measures() {
        let lab = speaking(computer(|_| 16 * GIB)).await;
        lab.local.hear(&spoken("Hello"), &how(&lab)).await.unwrap();
        lab.local.optimize(SMALL, Goal::Fastest).unwrap();
        until("it leaves the memory", || in_memory(&lab) == 0).await;
        let e = lab.local.hear(&spoken("Hello"), &how(&lab)).await.unwrap_err();
        assert!(e.message.contains("Optimize"), "{e:?}");
        lab.local.stop_optimizing();
        until("it stops", || !lab.local.at_work()).await;
        assert_eq!(lab.local.hear(&spoken("Hello"), &how(&lab)).await.unwrap(), "Hello");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn they_make_room_and_never_cut_off_an_answer() {
        // Room for one thing at a time, whatever it is.
        let lab = speaking(computer(|there| if there == 0 { 8 * GIB } else { GIB })).await;
        let (answer, heard) = tokio::join!(ask(&lab, SLOWLY, &[SMALL]), async {
            until("it writes", || lab.local.loaded(SMALL).is_some_and(|m| m.is_busy())).await;
            lab.local.say("Hello", &how(&lab)).await
        });
        let e = heard.unwrap_err();
        assert!(e.message.contains("not enough free memory"), "{e:?}");
        assert_eq!(answer.0.unwrap().response.message.text(), "This is small:q4_k_m.");

        lab.local.say("Hello", &how(&lab)).await.unwrap();
        assert_eq!((in_memory(&lab), awake(&lab).len()), (1, 0), "a model without work leaves");
        ask(&lab, "Hello", &[SMALL]).await.0.unwrap();
        assert_eq!((in_memory(&lab), awake(&lab).len()), (0, 1), "what read aloud leaves for the model that answers");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_voice_on_the_graphics_card_has_to_find_room_there() {
        let with = async |card: u64, free: fn(usize) -> u64| {
            let machine = move |there: usize| Machine {
                cards: vec![Card { memory: card * GIB, free: Some(free(there)), ..Default::default() }],
                memory: Memory { total: 32 * GIB, free: 16 * GIB },
                ..Default::default()
            };
            speaking(StandIn { machine: Some(Arc::new(machine)), ..stand_in(1) }).await
        };
        let large = |lab: &Lab| lab.local.voices.iter().find(|v| v.card).map(|v| v.memory);
        // Too small for it at any time.
        let lab = with(4, |_| 4 * GIB).await;
        assert_eq!(large(&lab), Some(4 * GIB));
        lab.settings.change(|s| s.voice.reads = "large".into()).unwrap();
        let e = lab.local.say("Hello", &how(&lab)).await.unwrap_err();
        assert!(e.message.contains("needs a graphics card with 4.0 GB"), "{e:?}");
        assert_eq!(lab.local.voice_view(&how(&lab)).await["models"][2]["fits"], false);

        // Large enough, and a model that answers takes most of it.
        let lab = with(12, |there| if there == 0 { 11 * GIB } else { 2 * GIB }).await;
        lab.settings.change(|s| s.voice.reads = "large".into()).unwrap();
        let (answer, heard) = tokio::join!(ask(&lab, SLOWLY, &[SMALL]), async {
            until("it writes", || lab.local.loaded(SMALL).is_some_and(|m| m.is_busy())).await;
            lab.local.say("Hello", &how(&lab)).await
        });
        assert!(heard.unwrap_err().message.contains("free memory on the graphics card"));
        answer.0.unwrap();
        lab.local.say("Hello", &how(&lab)).await.unwrap();
        assert_eq!((in_memory(&lab), awake(&lab).len()), (1, 0), "a model without work leaves");
        ask(&lab, "Hello", &[SMALL]).await.0.unwrap();
        assert_eq!((in_memory(&lab), awake(&lab).len()), (1, 1), "the model takes what is left of the card");
        // One that fails beside it is tried once more without it.
        ask(&lab, "Hello", &["no-memory:q4_k_m"]).await.0.unwrap_err();
        assert_eq!(in_memory(&lab), 0);

        // They are never loaded at the same time.
        let lab = with(12, |there| if there == 0 { 11 * GIB } else { 5 * GIB }).await;
        lab.settings.change(|s| s.voice.reads = "large".into()).unwrap();
        let wish = how(&lab);
        let (sound, (answer, heard)) = tokio::join!(lab.local.say("Hello", &wish), ask(&lab, "Hello", &[SMALL]));
        assert!(sound.is_ok() && answer.is_ok());
        assert_eq!(heard[0], "Small Q4_K_M is loaded as soon as another model is ready.");
        assert_eq!((in_memory(&lab), awake(&lab).len()), (1, 1));
        // A voice that nobody needed for a while leaves the whole card to the next model.
        lab.local.stop(SMALL);
        until("the model leaves", || awake(&lab).is_empty()).await;
        if let Some(before) = Instant::now().checked_sub(NEEDED) {
            *lock(&lab.local.state().helpers[1].as_ref().unwrap().used_at) = before;
            ask(&lab, "Hello", &[SMALL]).await.0.unwrap();
            assert_eq!((in_memory(&lab), awake(&lab).len()), (0, 1));
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_one_that_is_chosen_takes_over_when_it_is_here() {
        let lab = speaking(computer(|_| 16 * GIB)).await;
        let reads = async || lab.local.voice_view(&how(&lab)).await["reads"].as_str().unwrap().to_string();
        assert_eq!(reads().await, "reads");
        lab.settings.change(|s| s.voice.reads = "large".into()).unwrap();
        assert_eq!(reads().await, "large");
        let [file, _] = lab.local.voices[2].places().map(|p| below(&lab.local.folder(), &p));
        std::fs::rename(&file, file.with_extension("away")).unwrap();
        lab.local.look().await;
        assert_eq!(reads().await, "reads", "it is still on its way");
        std::fs::rename(file.with_extension("away"), &file).unwrap();
        lab.local.look().await;
        assert_eq!(reads().await, "large");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_click_brings_what_is_missing() {
        let model = Sample::model("Listener").text("tokenizer.chat_template", "<asr_text>").bytes();
        let sound = Sample::empty("clip").tensor("a.blk.0.attn_q.weight", 64).bytes();
        let listens = small("listens", Does::Listen, [&model, &sound]);
        let faces = Faces::start(vec![("listens.gguf", model), ("mmproj-listens.gguf", sound)]).await;
        let stand_in =
            StandIn { home: Some(faces.address.clone()), voices: Some(vec![listens]), ..computer(|_| 16 * GIB) };
        let lab = Lab::built(Arc::new(SystemClock), stand_in);
        let e = lab.local.hear(&spoken("Hello"), &how(&lab)).await.unwrap_err();
        assert!(e.kind == FailureKind::NotFound && e.message.contains("not here yet"), "{e:?}");
        assert!(lab.local.set_up_voice(&["nobody".into()]).await.is_err());

        let click = async || lab.local.set_up_voice(&["listens".into()]).await.unwrap();
        faces.open.store(false, Ordering::SeqCst);
        click().await;
        click().await;
        let d = lab.local.downloads().unwrap();
        assert_eq!((d.len(), d[0].name.as_str()), (1, "The listens"), "the second click changes nothing");
        let view = lab.local.voice_view(&how(&lab)).await;
        assert_eq!(
            (view["models"][0]["here"].as_bool(), view["models"][0]["coming"]["state"].as_str()),
            (Some(false), Some("loading"))
        );
        lab.local.stop_download(&d[0].id).unwrap();
        until("it stops", || lab.local.downloads().unwrap()[0].state == "stopped" && !lab.local.at_work()).await;
        faces.open.store(true, Ordering::SeqCst);
        click().await;
        until("it is here", || !lab.local.has_downloads() && !lab.local.at_work()).await;
        assert_eq!(lab.local.hear(&spoken("Make it green."), &how(&lab)).await.unwrap(), "Make it green.");

        // It is no model that answers, and the page says what it is for.
        assert!(!lab.local.is_ready());
        let id = lab.local.view().await["models"][0]["id"].as_str().unwrap().to_string();
        let there = shown(&lab, &id).await;
        assert_eq!((there["state"].as_str(), there["facts"]["part"].as_str()), (Some("ready"), Some("listener")));
        assert!(there["problem"].as_str().unwrap().contains("microphone"), "{there}");
        assert_eq!(lab.local.voice_view(&how(&lab)).await["models"][0]["file"], id.as_str());
        let files = lab.local.voices[0].places().map(|p| below(&lab.local.folder(), &p));
        assert!(files.iter().all(|f| f.exists()));
        lab.local.delete(&id).await.unwrap();
        assert!(!files.iter().any(|f| f.exists()), "both files are gone");
        let view = lab.local.voice_view(&how(&lab)).await;
        assert_eq!(
            (in_memory(&lab), &view["models"][0]["here"], &view["models"][0]["file"]),
            (0, &json!(false), &json!(null))
        );
    }
}
