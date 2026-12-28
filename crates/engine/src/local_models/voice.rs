//! What listens, and what reads aloud. What is said is written down nowhere here: not in the books, not in the log.

use super::LocalModels;
use crate::settings::Voice as Wishes;
use local::small::Does;
use std::sync::Arc;
use tools::Result;

pub(crate) const SLOWEST: f64 = 0.5;
pub(crate) const FASTEST: f64 = 2.0;

impl LocalModels {
    /// Writes down what somebody says. Nothing comes back for noise and for silence.
    pub async fn hear(self: &Arc<Self>, sound: &[u8], how: &Wishes) -> Result<String> {
        let helper = self.helper(Does::Listen, how).await?;
        let _turn = helper.turn.lock().await;
        let knows = self.small.iter().any(|v| v.id == helper.id && v.languages.contains(&how.language));
        let out = helper.small.hear(sound, if knows { &how.language } else { "" }).await;
        self.done_with(&helper, out).await
    }

    /// Reads one or two sentences aloud, as a WAV file.
    pub async fn say(self: &Arc<Self>, text: &str, how: &Wishes) -> Result<Vec<u8>> {
        let helper = self.helper(Does::Read, how).await?;
        let _turn = helper.turn.lock().await;
        let model = self.small.iter().find(|v| v.id == helper.id);
        let speaker = model.and_then(|m| m.speaker(&how.speaker)).map(|s| s.id.as_str());
        let speed = how.speed.clamp(SLOWEST, FASTEST);
        let speed = if model.is_some_and(|m| m.speed) { speed } else { 1.0 };
        let out = helper.small.say(text, speaker.unwrap_or_default(), speed).await;
        self.done_with(&helper, out).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_models::small::NEEDED;
    use crate::local_models::tests::{Faces, SMALL, ask, awake, sample, shown, stand_in, until};
    use crate::local_models::{Goal, StandIn, lock};
    use crate::testkit::Lab;
    use domain::clock::SystemClock;
    use local::huggingface::Remote;
    use local::library::below;
    use local::machine::{Card, GIB, Machine, Memory};
    use local::pretend::{BREAKS, SLOWLY, spoken};
    use local::sample::Sample;
    use local::small::{SmallModel, Speaker};
    use serde_json::json;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    use tools::FailureKind;

    /// One with files of a few bytes in the place of a gigabyte.
    pub(crate) fn small(id: &str, does: Does, files: [&[u8]; 2]) -> SmallModel {
        // The one that the pretend Hugging Face has, or one of its own for each.
        let repo = if files[0].len() > 9 { "maker/Small-GGUF".into() } else { format!("maker/{id}-GGUF") };
        let folder = local::sample::folder();
        let file = |path: String, bytes: &[u8]| {
            std::fs::write(folder.join("one"), bytes).unwrap();
            Remote {
                path,
                size: bytes.len() as u64,
                sha256: tools::hash_file(&folder.join("one")).unwrap(),
                ..Default::default()
            }
        };
        let files = [file(format!("{id}.gguf"), files[0]), file(format!("mmproj-{id}.gguf"), files[1])];
        std::fs::remove_dir_all(&folder).unwrap();
        let speaker = |id: &str| Speaker { id: id.into(), name: id.into() };
        SmallModel {
            id: id.into(),
            does,
            name: format!("The {id}"),
            about: String::new(),
            repo,
            revision: "0123456789abcdef".into(),
            licence: "apache-2.0".into(),
            languages: vec!["en".into(), "ms".into()],
            files: files.into(),
            memory: 9,
            card: false,
            speed: true,
            speakers: if does == Does::Read { vec![speaker("af_heart"), speaker("af_sky")] } else { vec![] },
        }
    }

    /// All kinds are here, and models that answer.
    async fn speaking(stand_in: StandIn) -> Lab {
        let two: [&[u8]; 2] = [b"one", b"two"];
        let large = SmallModel { card: true, memory: 4 * GIB, ..small("large", Does::Read, two) };
        let voices = vec![small("listens", Does::Listen, two), small("reads", Does::Read, two), large];
        let lab = Lab::built(Arc::new(SystemClock), StandIn { small: Some(voices.clone()), ..stand_in });
        let folder = lab.local.folder();
        for name in ["Small", "no-memory"] {
            sample(name).write(&folder.join(format!("maker/{name}-GGUF/{name}-Q4_K_M.gguf")));
        }
        for place in voices.iter().flat_map(SmallModel::places) {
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
        let view = lab.local.small_view(&how(&lab)).await;
        assert_eq!((view["listens"].as_str(), view["reads"].as_str()), (Some("listens"), Some("reads")), "{view}");
        assert!(view["engine"]["state"] == "ready" && view["models"][0]["here"] == true, "{view}");

        // Its key is a secret as long as it is good for something.
        let helper = lab.local.state().helpers[0].clone().unwrap();
        let key = helper.small.running.key.clone();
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
        let large = |lab: &Lab| lab.local.small.iter().find(|v| v.card).map(|v| v.memory);
        // Too small for it at any time.
        let lab = with(4, |_| 4 * GIB).await;
        assert_eq!(large(&lab), Some(4 * GIB));
        lab.settings.change(|s| s.voice.reads = "large".into()).unwrap();
        let e = lab.local.say("Hello", &how(&lab)).await.unwrap_err();
        assert!(e.message.contains("needs graphics with 4.0 GB of memory"), "{e:?}");
        assert_eq!(lab.local.small_view(&how(&lab)).await["models"][2]["fits"], false);

        // Large enough, and a model that answers takes most of it.
        let lab = with(12, |there| if there == 0 { 11 * GIB } else { 2 * GIB }).await;
        lab.settings.change(|s| s.voice.reads = "large".into()).unwrap();
        let (answer, heard) = tokio::join!(ask(&lab, SLOWLY, &[SMALL]), async {
            until("it writes", || lab.local.loaded(SMALL).is_some_and(|m| m.is_busy())).await;
            lab.local.say("Hello", &how(&lab)).await
        });
        assert!(heard.unwrap_err().message.contains("not enough free graphics memory"));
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
        let reads = async || lab.local.small_view(&how(&lab)).await["reads"].as_str().unwrap().to_string();
        assert_eq!(reads().await, "reads");
        lab.settings.change(|s| s.voice.reads = "large".into()).unwrap();
        assert_eq!(reads().await, "large");
        let file = below(&lab.local.folder(), &lab.local.small[2].places()[0]);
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
            StandIn { home: Some(faces.address.clone()), small: Some(vec![listens]), ..computer(|_| 16 * GIB) };
        let lab = Lab::built(Arc::new(SystemClock), stand_in);
        let e = lab.local.hear(&spoken("Hello"), &how(&lab)).await.unwrap_err();
        assert!(e.kind == FailureKind::NotFound && e.message.contains("not here yet"), "{e:?}");
        assert!(lab.local.set_up_small(&["nobody".into()]).await.is_err());

        let click = async || lab.local.set_up_small(&["listens".into()]).await.unwrap();
        faces.open.store(false, Ordering::SeqCst);
        click().await;
        click().await;
        let d = lab.local.downloads().unwrap();
        assert_eq!((d.len(), d[0].name.as_str()), (1, "The listens"), "the second click changes nothing");
        let view = lab.local.small_view(&how(&lab)).await;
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
        assert_eq!(lab.local.small_view(&how(&lab)).await["models"][0]["file"], id.as_str());
        let files: Vec<_> = lab.local.small[0].places().iter().map(|p| below(&lab.local.folder(), p)).collect();
        assert!(files.iter().all(|f| f.exists()));
        lab.local.delete(&id).await.unwrap();
        assert!(!files.iter().any(|f| f.exists()), "both files are gone");
        let view = lab.local.small_view(&how(&lab)).await;
        assert_eq!(
            (in_memory(&lab), &view["models"][0]["here"], &view["models"][0]["file"]),
            (0, &json!(false), &json!(null))
        );
    }
}
