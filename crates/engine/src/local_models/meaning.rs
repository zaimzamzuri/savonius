//! What finds texts by their meaning. It runs beside everything else and on the processor alone, so nothing waits for it for
//! long, and nothing leaves the memory for it.

use super::LocalModels;
use crate::settings::Voice as Wishes;
use local::meaning::Numbers;
use local::program::Runs;
use local::small::Does;
use std::sync::Arc;
use tools::Result;

impl LocalModels {
    /// Whether everything is here that it needs.
    pub fn can_find(&self) -> bool {
        let s = self.state();
        let here = self.small.iter().any(|m| m.does == Does::Find && s.small.contains(&m.id));
        here && s.motor(Runs::Llama).is_ready()
    }

    /// The numbers of each of these texts, and the model that they come from.
    pub async fn numbers(self: &Arc<Self>, texts: &[String]) -> Result<(String, Vec<Numbers>)> {
        let helper = self.helper(Does::Find, &Wishes::default()).await?;
        let _turn = helper.turn.lock().await;
        let out = helper.small.numbers(texts).await;
        Ok((helper.id.clone(), self.done_with(&helper, out).await?))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::local_models::tests::{SMALL, ask, awake, sample, stand_in, until};
    use crate::local_models::{Goal, StandIn, lock};
    use crate::testkit::Lab;
    use domain::clock::SystemClock;
    use local::huggingface::Remote;
    use local::library::below;
    use local::machine::{GIB, Machine, Memory};
    use local::small::SmallModel;
    use std::time::{Duration, Instant};

    /// The model that finds, with a file of three bytes in the place of half a gigabyte.
    pub(crate) fn finder() -> SmallModel {
        let model = SmallModel::list().unwrap().into_iter().find(|m| m.does == Does::Find).unwrap();
        let file = Remote { path: "finder.gguf".into(), size: 3, ..Default::default() };
        SmallModel { files: vec![file], memory: 2 * GIB, ..model }
    }

    /// Puts the file there and has the app look.
    pub(crate) async fn bring(lab: &Lab) {
        let file = below(&lab.local.folder(), &finder().places()[0]);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "one").unwrap();
        lab.local.look().await;
    }

    /// A computer with so much free RAM, depending on how many models are in memory.
    pub(crate) fn with_finder(free: fn(usize) -> u64) -> StandIn {
        let machine =
            move |there: usize| Machine { memory: Memory { total: 32 * GIB, free: free(there) }, ..Default::default() };
        StandIn { machine: Some(Arc::new(machine)), small: Some(vec![finder()]), ..stand_in(1) }
    }

    fn texts(all: &[&str]) -> Vec<String> {
        all.iter().map(|t| t.to_string()).collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_comes_when_it_is_needed_and_leaves_again() {
        let lab = Lab::built(Arc::new(SystemClock), with_finder(|_| 16 * GIB));
        assert!(!lab.local.can_find());
        let e = lab.local.numbers(&texts(&["shop"])).await.unwrap_err();
        assert!(e.message.contains("page Brain brings it"), "{e:?}");
        bring(&lab).await;
        assert!(lab.local.can_find());
        let (model, numbers) = lab.local.numbers(&texts(&["shop", "a store", "tests"])).await.unwrap();
        assert_eq!((model, numbers.len()), (finder().id, 3));
        assert!(numbers[0].closeness(numbers[1].bytes()) > 0.9 && numbers[0].closeness(numbers[2].bytes()) < 0.1);
        let there = || lab.local.state().helpers[Does::Find as usize].clone();
        assert!(there().is_some() && lab.local.small_view(&Wishes::default()).await["finds"] == finder().id);
        if let Some(before) = Instant::now().checked_sub(Duration::from_secs(601)) {
            *lock(&there().unwrap().used_at) = before;
            lab.local.tidy();
            until("it leaves", || there().is_none()).await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn no_model_that_answers_leaves_for_it() {
        // Room for one thing at a time.
        let lab = Lab::built(Arc::new(SystemClock), with_finder(|there| if there == 0 { 8 * GIB } else { GIB }));
        sample("Small").write(&lab.local.folder().join("maker/Small-GGUF/Small-Q4_K_M.gguf"));
        bring(&lab).await;
        ask(&lab, "Hello", &[SMALL]).await.0.unwrap();
        let e = lab.local.numbers(&texts(&["shop"])).await.unwrap_err();
        assert!(e.message.contains("not enough free memory") && awake(&lab) == [SMALL], "{e:?}");
        lab.local.stop(SMALL);
        until("the model leaves", || awake(&lab).is_empty() && lab.local.state().leaving.is_empty()).await;
        lab.local.numbers(&texts(&["shop"])).await.unwrap();
        // The other way round it is the small one that leaves.
        ask(&lab, "Hello", &[SMALL]).await.0.unwrap();
        assert!(awake(&lab) == [SMALL] && lab.local.state().helpers[Does::Find as usize].is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_waits_for_optimize() {
        let lab = Lab::built(Arc::new(SystemClock), with_finder(|_| 16 * GIB));
        sample("Small").write(&lab.local.folder().join("maker/Small-GGUF/Small-Q4_K_M.gguf"));
        bring(&lab).await;
        lab.local.optimize(SMALL, Goal::Fastest).unwrap();
        let e = lab.local.numbers(&texts(&["shop"])).await.unwrap_err();
        assert!(e.message.contains("Optimize"), "{e:?}");
        lab.local.stop_optimizing();
        until("it stops", || !lab.local.at_work()).await;
    }
}
