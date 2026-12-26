//! Finding places in a project by what they mean. A small model on the user's own computers reads the files once, in the
//! background and only in projects where the user wants that. From then on a question also finds a place that uses other words
//! or another language.
//!
//! How both searches are put together was tried on 2026-12-26 with the 468 files of this project. For 69 of 80 questions the
//! right file was among the first six places, by words alone for 35. 20 of them were in other languages: 18 instead of 2. But
//! a name means nothing to a model. Of 120 names that stand in one file only the plain sum of both lists lost 44, so the best
//! places by words always come along, and 119 of them are found.

use super::{Library, Piece, parts_of, words};
use crate::brain::common;
use crate::desk::Desk;
use crate::library::Hit;
use crate::projects::Project;
use local::meaning::Numbers;
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;
use store::{Result, Transaction, params};

/// So many pieces of one project get numbers, the newest first. That many are compared in 18 ms (tried on an M1 on 2026-12-25).
pub const MOST: i64 = 50_000;
/// A piece that the model cannot read is tried so often. Its words still find it.
const TRIES: u8 = 2;
/// From which closeness on a piece has to do with a question. When this was chosen, the closest one was at 0.39 or more for
/// each of the 80 questions, and below this for 19 of 20 about something else.
const CLOSE: f64 = 0.36;
/// So many of the best places by words always come along.
const SURE: usize = 2;
/// So many words of a question have to stand in a place that nobody has asked for.
const IN_COMMON: usize = 2;

/// A piece without numbers.
pub(crate) struct Unread {
    n: i64,
    title: String,
    text: String,
    /// What the model gets to read.
    pub(crate) whole: String,
}

/// A piece with the place where it stands. What a file and a heading are called often says what the text below is about.
fn whole(path: &str, title: &str, text: &str) -> String {
    match title.lines().nth(1).map(str::trim) {
        Some(heading) if !heading.is_empty() => format!("{path} > {heading}\n{text}"),
        _ => format!("{path}\n{text}"),
    }
}

/// The numbers that the pieces of a file had, by what they said.
pub(super) struct Before(HashMap<(String, String), (String, Vec<u8>)>);

pub(super) fn numbers_in(tx: &Transaction, project_id: &str, path: &str) -> Result<Before> {
    let mut s = tx.prepare_cached(
        "SELECT c.title, c.text, v.model, v.numbers FROM documents d JOIN document_chunks c ON c.document_id = d.id
         JOIN chunk_meanings v ON v.chunk = c.n WHERE d.project_id = ?1 AND d.path = ?2",
    )?;
    let rows = s.query_map(params![project_id, path], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?))))?;
    Ok(Before(rows.collect::<std::result::Result<_, _>>()?))
}

impl Before {
    pub(super) fn give(&self, tx: &Transaction, project_id: &str, n: i64, piece: &Piece) -> Result<()> {
        if let Some((model, numbers)) = self.0.get(&(piece.title.clone(), piece.text.clone())) {
            tx.prepare_cached("INSERT INTO chunk_meanings(chunk, project_id, model, numbers) VALUES (?1, ?2, ?3, ?4)")?
                .execute(params![n, project_id, model, numbers])?;
        }
        Ok(())
    }
}

/// The words that say what a question is about.
fn telling(query: &str) -> BTreeSet<String> {
    let all = words(query).filter(|w| w.chars().count() > 1).map(str::to_lowercase);
    all.filter(|w| !common().contains(w.as_str())).collect()
}

/// A name from code, or just a word or two. Whoever asks like that wants the place where it stands.
fn is_exact(query: &str) -> bool {
    telling(query).len() < 3 || words(query).any(|w| !parts_of(w).is_empty())
}

/// "order" and "orders", "prices" and "pricing": they begin in the same way and end soon after.
fn alike(a: &str, b: &str) -> bool {
    let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    let (a, b) = (a.chars().count() - same, b.chars().count() - same);
    let (least, most) = (a.min(b), a.max(b));
    most == 0 || (same >= 4 && most <= 3) || (same >= 3 && least == 0 && most <= 1)
}

/// How many of these words stand in a place, in its path or in the names there.
fn in_common(telling: &BTreeSet<String>, hit: &Hit) -> usize {
    let all = || words(&hit.path).chain(words(&hit.text));
    let there: BTreeSet<String> = all().map(str::to_lowercase).chain(all().flat_map(parts_of)).collect();
    telling.iter().filter(|w| there.iter().any(|t| alike(w, t))).count()
}

/// A piece counts by its place in each list, twice as much for its meaning as for its words. Then the best ones by words get
/// their places if they do not stand further in front anyway.
fn in_one(words: &[i64], close: &[i64], exact: bool) -> Vec<i64> {
    let mut points: Vec<(i64, f64)> = Vec::new();
    for (list, counts) in [(close, 2.0), (words, 1.0)] {
        for (at, n) in list.iter().enumerate() {
            let more = counts / (11 + at) as f64;
            match points.iter_mut().find(|(known, _)| known == n) {
                Some((_, points)) => *points += more,
                None => points.push((*n, more)),
            }
        }
    }
    points.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut all: Vec<i64> = points.into_iter().map(|(n, _)| n).collect();
    let places: [usize; SURE] = if exact { [0, 1] } else { [2, 4] };
    for (n, place) in words.iter().zip(places) {
        let now = all.iter().position(|known| known == n).unwrap_or(0);
        if now > place {
            all.remove(now);
            all.insert(place, *n);
        }
    }
    all
}

impl Library {
    fn has_numbers(&self, project_id: &str) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM chunk_meanings WHERE project_id = ?1)";
        self.db.read(|c| Ok(c.prepare_cached(sql)?.query_row([project_id], |r| r.get(0))?))
    }

    /// How many pieces of a project have their numbers.
    pub fn understood(&self, project_id: &str) -> Result<i64> {
        let sql = "SELECT count(*) FROM chunk_meanings WHERE project_id = ?1";
        self.db.read(|c| Ok(c.prepare_cached(sql)?.query_row([project_id], |r| r.get(0))?))
    }

    /// The newest piece that has no numbers yet. Those that failed once come last.
    pub(super) fn without_numbers(&self, project_id: &str) -> Result<Option<Unread>> {
        if self.understood(project_id)? >= MOST {
            return Ok(None);
        }
        let failed = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT c.n, d.path, c.title, c.text FROM document_chunks c JOIN documents d ON d.id = c.document_id
                 WHERE c.project_id = ?1 AND c.n NOT IN (SELECT chunk FROM chunk_meanings WHERE project_id = ?1) ORDER BY c.n DESC",
            )?;
            let mut rows = s.query([project_id])?;
            let mut again = None;
            while let Some(r) = rows.next()? {
                let (title, text): (String, String) = (r.get(2)?, r.get(3)?);
                let piece =
                    Unread { n: r.get(0)?, whole: whole(&r.get::<_, String>(1)?, &title, &text), title, text };
                match failed.get(&piece.whole) {
                    None => return Ok(Some(piece)),
                    Some(tries) if *tries < TRIES => again = again.or(Some(piece)),
                    Some(_) => {}
                }
            }
            Ok(again)
        })
    }

    /// The model could not read this one. That may be its fault or not, so others get their turn first.
    pub(crate) fn could_not_read(&self, piece: &Unread) {
        *self.failed.lock().unwrap_or_else(|e| e.into_inner()).entry(piece.whole.clone()).or_default() += 1;
    }

    /// Numbers of different models say nothing about each other. Where another model reads the questions now, the files have to
    /// be read again.
    fn only_numbers_of(&self, model: &str) -> Result<()> {
        let sql = "SELECT EXISTS (SELECT 1 FROM chunk_meanings WHERE model <> ?1)";
        let others: bool = self.db.read(|c| Ok(c.prepare_cached(sql)?.query_row([model], |r| r.get(0))?))?;
        if others {
            self.db.write(|tx| Ok(tx.execute("DELETE FROM chunk_meanings WHERE model <> ?1", [model])?))?;
        }
        Ok(())
    }

    pub(crate) fn keep_numbers(&self, model: &str, piece: &Unread, numbers: &Numbers) -> Result<()> {
        self.db.write(|tx| {
            // The file may have changed while the model read it, and then another piece can have this number.
            tx.prepare_cached(
                "INSERT OR REPLACE INTO chunk_meanings(chunk, project_id, model, numbers)
                 SELECT n, project_id, ?2, ?3 FROM document_chunks WHERE n = ?1 AND title = ?4 AND text = ?5",
            )?
            .execute(params![piece.n, model, numbers.bytes(), piece.title, piece.text])?;
            Ok(())
        })
    }

    /// The pieces that come close to a question, the closest first.
    pub(super) fn by_meaning(&self, project_id: &str, model: &str, asked: &Numbers, most: usize) -> Result<Vec<i64>> {
        let mut all: Vec<(f64, i64)> = self.db.read(|c| {
            let mut s =
                c.prepare_cached("SELECT numbers, chunk FROM chunk_meanings WHERE project_id = ?1 AND model = ?2")?;
            let rows = s.query_map(params![project_id, model], |r| {
                Ok((r.get_ref(0)?.as_blob().map_or(0.0, |b| asked.closeness(b)), r.get(1)?))
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        all.retain(|(close, _)| *close >= CLOSE);
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        Ok(all.into_iter().take(most).map(|(_, n)| n).collect())
    }

    /// What both searches have found, as one list.
    pub(super) fn together(&self, project_id: &str, query: &str, words: Vec<i64>, close: &[i64]) -> Result<Vec<i64>> {
        let exact = is_exact(query);
        if !close.is_empty() {
            return Ok(in_one(&words, close, exact));
        }
        // The question is about something else, as long as no piece is still unread. Then its words lead anywhere.
        let something_else = !exact && self.size(project_id)?.1 == self.understood(project_id)?;
        Ok(words.into_iter().take(if something_else { SURE } else { usize::MAX }).collect())
    }
}

impl Desk {
    /// The places in a project that fit a question best: by their words and, where the user wants that, by what they mean.
    /// `patience`: how long the numbers of the question may take. Without them the words have to do.
    pub async fn places(&self, project: &Project, text: &str, most: usize, patience: Duration) -> Result<Vec<Hit>> {
        let asked = self.asked(project, text, patience).await?;
        self.library.search(&project.id, text, asked.as_ref(), most)
    }

    /// The places that come along with a question although nobody has asked for any. Nearly every question shares a word with
    /// some file, and a small model goes wherever it is pointed. So by words alone, one of them is not enough.
    pub async fn along(&self, project: &Project, text: &str, most: usize, patience: Duration) -> Result<Vec<Hit>> {
        let asked = self.asked(project, text, patience).await?;
        let mut hits = self.library.search(&project.id, text, asked.as_ref(), most)?;
        if asked.is_none() && !is_exact(text) {
            let telling = telling(text);
            hits.retain(|h| in_common(&telling, h) >= IN_COMMON);
        }
        Ok(hits)
    }

    /// The numbers of a question about this project, and the model that made them.
    async fn asked(&self, project: &Project, text: &str, patience: Duration) -> Result<Option<(String, Numbers)>> {
        if !project.settings.meaning || !self.library.has_numbers(&project.id)? {
            return Ok(None);
        }
        let asked = self.numbers_of(text, patience).await;
        if let Some((model, _)) = &asked {
            self.library.only_numbers_of(model)?;
        }
        Ok(asked)
    }

    /// The next piece of a file that has no numbers yet, in the projects where the user wants that.
    pub(crate) fn next_piece(&self) -> Result<Option<Unread>> {
        for p in self.projects.list()?.iter().filter(|p| p.settings.meaning && !p.settings.no_index && !p.archived) {
            if let Some(piece) = self.library.without_numbers(&p.id)? {
                return Ok(Some(piece));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::meaning::PATIENCE;
    use crate::library::Shelves;
    use crate::local_models::finding::{bring, with_finder};
    use crate::projects::ProjectInput;
    use crate::testkit::Lab;
    use crate::toolbox::{Helper, Scope};
    use domain::clock::{Clock, MINUTE, ManualClock, SharedClock, SystemClock};
    use local::machine::GIB;
    use local::pretend::BREAKS;
    use serde_json::{Value, json};
    use std::sync::Arc;
    use tokio_util::sync::CancellationToken;
    use tools::Workspace;

    /// A computer that has room for the small model, and a project of three files. For the stand-in, a shop, a store, a Laden
    /// and a kedai are the same.
    struct Shop {
        lab: Lab,
        project: Arc<Project>,
        folder: Workspace,
    }

    const LADEN: &str = "fn open_laden() {\n    unlock();\n}\n";

    impl Shop {
        fn new(clock: SharedClock) -> Self {
            let lab = Lab::built(clock, with_finder(|_| 16 * GIB));
            let files = [
                ("src/till.rs", LADEN),
                ("plan.md", "# Nightly\n\nEvery test runs at two.\n"),
                ("sums.txt", "One and one.\n"),
            ];
            let place = lab.project(&files, "READ_ONLY");
            Self { lab, project: place.project.unwrap(), folder: place.workspace.unwrap() }
        }

        /// As the window does it.
        fn set(&mut self, settings: Value) {
            let input = ProjectInput { settings: settings.as_object().cloned(), ..Default::default() };
            self.project = Arc::new(self.lab.projects.change(&self.project.id, &input).unwrap());
        }
        fn with_meaning(&mut self) {
            self.set(json!({ "meaning": true, "no_index": false }));
        }

        /// Has the app look at the folder now, and not only some seconds after the last time.
        fn look(&self) {
            self.lab.library.busy.lock().unwrap().clear();
            self.lab.library.refresh(&self.project.id, &self.folder, &CancellationToken::new()).unwrap().unwrap();
        }
        async fn read(&self) -> usize {
            self.lab.understand(|| false).await.unwrap()
        }
        fn ready(&self) -> i64 {
            self.lab.library.understood(&self.project.id).unwrap()
        }

        /// The first file that comes along with a question.
        async fn first(&self, text: &str) -> Option<String> {
            let hits = self.lab.look_up(&self.project, &self.folder, text, &CancellationToken::new()).await;
            hits.into_iter().next().map(|h| h.path)
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_place_is_found_that_uses_other_words() {
        let mut shop = Shop::new(Arc::new(SystemClock));
        bring(&shop.lab).await;
        shop.look();
        assert_eq!((shop.first("Which kedai does everybody visit?").await, shop.read().await), (None, 0), "it is off");
        shop.with_meaning();
        assert_eq!(shop.first("Which kedai does everybody visit?").await, None, "nothing was read yet");
        assert_eq!(shop.lab.understand(|| true).await.unwrap(), 0, "answers come first");
        assert_eq!((shop.read().await, shop.ready(), shop.read().await), (3, 3, 0));
        let kedai = shop.first("Which kedai does everybody visit?").await;
        assert_eq!(kedai.as_deref(), Some("src/till.rs"));
        assert_eq!(shop.first("Which check shows broken rows?").await.as_deref(), Some("plan.md"));
        assert_eq!(
            shop.first("Please unlock everything").await.as_deref(),
            Some("src/till.rs"),
            "words count as before"
        );
        assert_eq!(shop.first("ok, go on").await, None, "small talk needs no search");
        let hits = shop.lab.library.search(&shop.project.id, "Is the walrus at home and asleep?", None, 9).unwrap();
        assert!(hits.is_empty(), "everyday words lead nowhere: {hits:?}");

        // The tool finds it with a single word, and says that it can.
        let tool = Shelves { desk: shop.lab.desk.clone(), project: shop.project.clone(), changed: false };
        let scope = Scope { workspace: Some(shop.folder.clone()), ..Default::default() };
        let args = json!({ "query": "kedai", "max_results": 1 });
        let plan = tool.plan("retrieve_relevant_context", &args, &scope).unwrap();
        let found = tool.run("retrieve_relevant_context", &args, &plan, &scope).await.unwrap();
        assert!(found.text.starts_with("src/till.rs:1-3\n"), "{found:?}");
        assert!(tool.offers(&scope)[0].description.contains("another language"));
        shop.set(json!({ "meaning": false }));
        let tool = Shelves { desk: shop.lab.desk.clone(), project: shop.project.clone(), changed: false };
        assert!(!tool.offers(&scope)[0].description.contains("another language"));
        let found = tool.run("retrieve_relevant_context", &args, &plan, &scope).await.unwrap();
        assert!(found.text.starts_with("Nothing in the project"), "it is off again: {found:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_what_changed_is_read_again() {
        let mut shop = Shop::new(Arc::new(SystemClock));
        bring(&shop.lab).await;
        let root = shop.folder.root().to_path_buf();
        // Three pieces, because a new thought begins after half a piece.
        let part = |word: &str| format!("fn {word}() {{\n{}}}\n\n", "    work();\n".repeat(90));
        let write = |parts: [&str; 3]| std::fs::write(root.join("src/till.rs"), parts.map(part).concat()).unwrap();
        write(["one", "two", "three"]);
        shop.with_meaning();
        shop.look();
        assert_eq!((shop.read().await, shop.ready()), (5, 5));
        write(["one", "laden", "three"]);
        shop.look();
        assert_eq!(shop.ready(), 4, "two pieces of the file say the same as before");
        assert_eq!((shop.read().await, shop.ready()), (1, 5));
        let hits = shop.lab.places(&shop.project, "Our kedai", 1, PATIENCE).await.unwrap();
        assert!(hits[0].text.contains("fn laden()"), "{hits:?}");
        // The button "Read again" looks into every file and loses nothing.
        shop.lab.library.doubt(&shop.project.id).unwrap();
        shop.look();
        assert_eq!((shop.ready(), shop.read().await), (5, 0));
        std::fs::remove_file(root.join("src/till.rs")).unwrap();
        shop.look();
        assert_eq!(shop.ready(), 2, "what is gone has no numbers any more");
        // Numbers of another model fit no question.
        let (model, asked) = shop.lab.numbers_of("Which check shows broken rows?", PATIENCE).await.unwrap();
        let close = |model: &str| shop.lab.library.by_meaning(&shop.project.id, model, &asked, 9).unwrap().len();
        assert_eq!((close(&model), close("another")), (1, 0));
        let sql = "UPDATE chunk_meanings SET model = 'another'";
        shop.lab.db.write(|tx| Ok(tx.execute(sql, [])?)).unwrap();
        assert_eq!(shop.first("Which check shows broken rows?").await, None);
        assert_eq!((shop.ready(), shop.read().await), (0, 2));
        assert_eq!(shop.first("Which check shows broken rows?").await.as_deref(), Some("plan.md"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_piece_that_the_model_cannot_read_holds_up_nothing() {
        let clock = ManualClock::at_time("2026-12-26T10:00:00Z");
        let mut shop = Shop::new(clock.clone());
        bring(&shop.lab).await;
        shop.with_meaning();
        // It is the newest one, so it comes first.
        shop.look();
        std::fs::write(shop.folder.root().join("strange.txt"), format!("Walrus: {BREAKS}")).unwrap();
        clock.advance(MINUTE);
        shop.look();
        assert_eq!((shop.read().await, shop.ready()), (0, 0), "everything waits a while then");
        clock.advance(6 * MINUTE);
        assert_eq!((shop.read().await, shop.ready()), (3, 3), "the others get their turn first");
        assert!(shop.lab.brain.rests_until() > clock.now());
        clock.advance(6 * MINUTE);
        assert_eq!((shop.read().await, shop.ready()), (0, 3));
        assert!(shop.lab.brain.rests_until() <= clock.now(), "twice is enough");
        let hits = shop.lab.places(&shop.project, "Where is the walrus?", 1, PATIENCE).await.unwrap();
        assert_eq!(hits[0].path, "strange.txt", "its words still find it");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_projects_with_the_switch_are_read() {
        let mut shop = Shop::new(Arc::new(SystemClock));
        bring(&shop.lab).await;
        let root = shop.lab.folder.join("another");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), "The store is closed.").unwrap();
        let another = ProjectInput { root: Some(root.to_string_lossy().into_owned()), ..Default::default() };
        let another = shop.lab.projects.create(&another).unwrap();
        shop.lab.library.refresh(&another.id, &another.workspace().unwrap(), &CancellationToken::new()).unwrap();
        shop.look();
        shop.with_meaning();
        assert_eq!((shop.read().await, shop.lab.library.understood(&another.id).unwrap()), (3, 0));
        let hits = shop.lab.places(&shop.project, "Our kedai", 9, PATIENCE).await.unwrap();
        assert!(hits.iter().all(|h| h.path != "a.txt"), "{hits:?}");
        let on = ProjectInput { settings: json!({ "meaning": true }).as_object().cloned(), ..Default::default() };
        let another = shop.lab.projects.change(&another.id, &on).unwrap();
        assert_eq!(shop.read().await, 1);
        for (project, file) in [(&*shop.project, "src/till.rs"), (&another, "a.txt")] {
            let hits = shop.lab.places(project, "Our kedai", 9, PATIENCE).await.unwrap();
            assert!(hits.len() == 1 && hits[0].path == file, "nothing of one gets into the other: {hits:?}");
        }
        // The user takes the whole index away, or puts the project aside.
        shop.lab.library.clear(&shop.project.id).unwrap();
        assert_eq!(shop.ready(), 0);
        shop.look();
        shop.set(json!({ "no_index": true }));
        assert_eq!(shop.read().await, 0);
        shop.with_meaning();
        let aside = ProjectInput { archived: Some(true), ..Default::default() };
        shop.lab.projects.change(&shop.project.id, &aside).unwrap();
        assert_eq!(shop.read().await, 0);
    }

    /// A name means nothing to a model, and many other places can be close to what else is said.
    #[tokio::test(flavor = "multi_thread")]
    async fn what_stands_in_one_place_only_is_never_pushed_out() {
        let mut shop = Shop::new(Arc::new(SystemClock));
        bring(&shop.lab).await;
        let write = |name: &str, text: &str| std::fs::write(shop.folder.root().join(name), text).unwrap();
        for n in 0..12 {
            write(&format!("paper-{n}.md"), &format!("Invoice number {n}.\n"));
        }
        write("drawer.rs", "fn openDrawerNow() {}\n");
        write("zoo.txt", "The walrus is called Otto.\n");
        shop.with_meaning();
        shop.look();
        shop.read().await;
        let six = async |text: &str| {
            let hits = shop.lab.places(&shop.project, text, 6, PATIENCE).await.unwrap();
            hits.into_iter().map(|h| h.path).collect::<Vec<_>>()
        };
        let hits = six("What does openDrawerNow do with a bill that somebody has to pay?").await;
        // "open" stands in the other one, which makes it the second best by words.
        assert_eq!(hits[..2], ["drawer.rs", "src/till.rs"], "whoever asks for a name wants its place: {hits:?}");
        assert!(hits.len() == 6 && hits[2..].iter().all(|h| h.starts_with("paper-")), "{hits:?}");
        let hits = six("Can the walrus pay a bill in cash?").await;
        assert_eq!(hits[2], "zoo.txt", "{hits:?}");
        assert!(hits.iter().filter(|h| h.starts_with("paper-")).count() == 5, "{hits:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_about_something_else_brings_hardly_anything() {
        let mut shop = Shop::new(Arc::new(SystemClock));
        bring(&shop.lab).await;
        for n in 0..9 {
            std::fs::write(shop.folder.root().join(format!("{n}.md")), format!("At night check number {n}.\n"))
                .unwrap();
        }
        shop.with_meaning();
        shop.look();
        let how_many = async |text: &str| shop.lab.places(&shop.project, text, 6, PATIENCE).await.unwrap().len();
        let steps = std::sync::atomic::AtomicUsize::new(0);
        shop.lab.understand(|| steps.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 5).await.unwrap();
        assert_eq!(shop.ready(), 5);
        let (dream, checks) =
            ("What does my daughter dream about at night?", "Which checks are done at night, and why?");
        assert_eq!(how_many(dream).await, 6, "while something is unread, nobody knows");
        shop.read().await;
        assert_eq!((how_many(dream).await, how_many(checks).await), (2, 6));
        assert_eq!(how_many("night cookie").await, 6, "whoever looks for a word gets it");
    }

    #[test]
    fn only_telling_words_count() {
        assert_eq!(telling("What's the Roof's colour, and who's in it?"), ["colour", "roof"].map(String::from).into());
        assert!(
            is_exact("What's the roof's colour?")
                && is_exact("openDrawer")
                && is_exact("What does openDrawer do here?")
        );
        assert!(!is_exact("Which colour has the roof of that house?"));
    }

    #[test]
    fn words_that_mean_the_same_look_alike() {
        for (a, b, same) in [
            ("order", "orders", true),
            ("prices", "pricing", true),
            ("sleep", "sleeping", true),
            ("jobs", "job", true),
            ("tax", "tax", true),
            ("ui", "ui", true),
            ("größe", "größen", true),
            ("user", "used", false),
            ("word", "work", false),
            ("order", "orderliness", false),
            ("pay", "price", false),
            ("to", "tos", false),
        ] {
            assert_eq!((alike(a, b), alike(b, a)), (same, same), "{a} and {b}");
        }
    }

    #[test]
    fn both_lists_become_one() {
        // 5 is in both. By their words 1 and 2 are the best.
        let (words, close) = ([1, 2, 5], [6, 7, 5, 8, 9]);
        assert_eq!(in_one(&words, &close, false), [5, 6, 1, 7, 2, 8, 9]);
        assert_eq!(in_one(&words, &close, true), [1, 2, 5, 6, 7, 8, 9]);
        assert_eq!(in_one(&[1, 2, 3], &[6, 7, 8], false), [6, 7, 1, 8, 2, 3], "meaning counts twice");
        assert_eq!(in_one(&[6, 5], &close, false)[..3], [6, 5, 7], "nothing is moved back");
        assert_eq!((in_one(&[], &[3, 4], false), in_one(&[3], &[4], false)), (vec![3, 4], vec![4, 3]));
        for exact in [
            "getUserName",
            "What does max_output_tokens do in this file, and who calls it?",
            "kedai",
            "the tea shop",
            "What is there about walruses in this project?",
        ] {
            assert!(is_exact(exact), "{exact}");
        }
        assert!(!is_exact("Where does the shop keep its keys at night?"));
    }
}
