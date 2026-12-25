//! Requests that may come twice. A program that has lost its connection does not know whether it was heard. With an
//! "Idempotency-Key" it simply asks again, gets the answer of the first request, and nothing is done a second time.

use super::named::{self, header};
use super::{MOST, No, Read, work};
use crate::answers::{Kept, Mark, REPEATS};
use crate::app::{App, held};
use crate::keys::{Format, Key};
use axum::Extension;
use axum::body::{Body, Bytes, HttpBody, to_bytes};
use axum::extract::{Request, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use futures_util::{StreamExt, stream};
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use tokio::sync::watch;

const NAME: &str = "Idempotency-Key";
/// Says that nothing was done for this answer, because it was there already.
const AGAIN: HeaderName = HeaderName::from_static("idempotent-replayed");
/// So long may a name be.
const LONGEST: usize = 255;
/// So much is remembered for all keys together. After that, the oldest answers go.
const ROOM: usize = 32 * 1024 * 1024;
const COUNT: usize = 1_000;

/// An answer on its way to everybody who asked for it.
#[derive(Default)]
struct News {
    head: Option<(StatusCode, HeaderMap)>,
    pieces: Vec<Bytes>,
    over: bool,
}

/// The key of the program, and the name it gave the request.
type Place = (String, String);

struct Entry {
    /// Which request it is.
    n: u64,
    asked: String,
    news: watch::Receiver<News>,
    /// The id of the answer, and since when it is there. None: it may still fail, and then nobody gets it a second time.
    good: Option<(String, i64)>,
    /// How many bytes there are. None: more may come.
    size: Option<usize>,
}

/// The answers to requests that may come twice, as long as the app is open.
#[derive(Default)]
pub struct Answered {
    all: HashMap<Place, Entry>,
    n: u64,
}

/// A request that finds what it asks for, or is the first one.
enum Found {
    Another,
    Same(watch::Receiver<News>),
    First(u64, watch::Sender<News>),
}

impl Answered {
    fn find(&mut self, place: &Place, asked: &str, now: i64) -> Found {
        self.all.retain(|_, e| e.good.as_ref().is_none_or(|(_, at)| *at > now - REPEATS));
        match self.all.get(place) {
            Some(e) if e.asked != asked => Found::Another,
            Some(e) => Found::Same(e.news.clone()),
            None => {
                self.n += 1;
                let (tell, news) = watch::channel(News::default());
                self.all.insert(place.clone(), Entry { n: self.n, asked: asked.into(), news, good: None, size: None });
                Found::First(self.n, tell)
            }
        }
    }

    fn mine(&mut self, place: &Place, n: u64) -> Option<&mut Entry> {
        self.all.get_mut(place).filter(|e| e.n == n)
    }

    /// From now on everybody gets this answer.
    fn good(&mut self, place: &Place, n: u64, id: &str, now: i64) {
        if let Some(e) = self.mine(place, n) {
            e.good = Some((id.into(), now));
        }
    }

    /// It has led to nothing, so the next one may try again.
    fn bad(&mut self, place: &Place, n: u64) {
        if self.mine(place, n).is_some_and(|e| e.good.is_none()) {
            self.all.remove(place);
        }
    }

    /// Nothing more comes.
    fn over(&mut self, place: &Place, n: u64, size: usize) {
        self.bad(place, n);
        if let Some(e) = self.mine(place, n) {
            e.size = Some(size);
        }
        self.make_room();
    }

    /// The oldest go when there is no room for all.
    fn make_room(&mut self) {
        let mut done: Vec<(i64, u64, usize, Place)> = (self.all.iter())
            .filter_map(|(place, e)| Some((e.good.as_ref()?.1, e.n, e.size?, place.clone())))
            .collect();
        done.sort();
        let (mut count, mut bytes) = (done.len(), done.iter().map(|d| d.2).sum::<usize>());
        for (_, _, size, place) in done {
            if count <= COUNT && bytes <= ROOM {
                break;
            }
            self.all.remove(&place);
            (count, bytes) = (count - 1, bytes - size);
        }
    }

    /// Whoever takes back a key or deletes an answer does not want it to come again.
    pub fn forget(&mut self, which: impl Fn(&str, Option<&str>) -> bool) {
        self.all.retain(|place, e| !which(&place.0, e.good.as_ref().map(|(id, _)| id.as_str())));
    }
}

/// A request that may come twice, on its way through.
pub struct Once {
    app: Arc<App>,
    n: u64,
    pub mark: Mark,
    /// What the same request has led to before the app was started, as far as it is written down.
    pub run: Option<String>,
    pub answer: Option<Kept>,
}

impl Once {
    fn place(&self) -> Place {
        (self.mark.key_id.clone(), self.mark.name.clone())
    }
    /// The answer has ended well.
    pub fn good(&self, id: &str) {
        let now = self.app.desk.clock.now();
        held(&self.app.answered).good(&self.place(), self.n, id, now);
    }
    /// There is no answer. Said before the program hears of it, because it may ask again right after that.
    pub fn bad(&self) {
        held(&self.app.answered).bad(&self.place(), self.n);
    }
}

impl Drop for Once {
    fn drop(&mut self) {
        self.bad();
    }
}

/// Where it goes, which conversation it names, every letter of what it says, and the project its key has now.
fn hash(key: &Key, parts: &Parts, body: &[u8]) -> String {
    let head = |name: &&str| parts.headers.get(*name).map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned());
    let heads: Vec<String> = named::HEADERS.iter().map(|name| head(name).unwrap_or_default()).collect();
    let project = key.scopes.project_id.as_deref().unwrap_or_default();
    tools::hash([project, parts.uri.path(), &heads.join("\n"), &tools::hash(body)].join("\n").as_bytes())
}

fn another() -> No {
    let why = format!("This {NAME} was used for another request before. Give each request a name of its own.");
    No::new(StatusCode::CONFLICT, "idempotency_conflict", why).at(NAME)
}

/// What is written down about the same request.
fn look_up(app: &App, mark: &Mark) -> Read<(Option<String>, Option<Kept>)> {
    let Some(earlier) = app.answers.begun(&mark.key_id, &mark.name)? else { return Ok((None, None)) };
    if earlier.asked != mark.asked {
        return Err(another());
    }
    let kept = earlier.answer_id.map(|id| app.answers.read(&id)).transpose()?.flatten();
    Ok((earlier.run_id, kept.map(|k| work::settle(app, k)).transpose()?))
}

pub async fn once(
    State(app): State<Arc<App>>,
    Extension(key): Extension<Key>,
    Extension(format): Extension<Format>,
    request: Request,
    next: Next,
) -> Response {
    let (mut parts, body) = request.into_parts();
    // One that says that it is too large is not read first.
    let fits = body.size_hint().lower() <= MOST as u64;
    let Some(body) = (if fits { to_bytes(body, MOST).await.ok() } else { None }) else {
        let why = format!("A request may have up to {} MB.", MOST / 1024 / 1024);
        return format.no(No::new(StatusCode::PAYLOAD_TOO_LARGE, "request_too_large", why));
    };
    let name = match header(&parts.headers, NAME) {
        Ok(name) => name.map(str::to_string),
        Err(no) => return format.no(no),
    };
    let Some(name) = name else {
        parts.extensions.insert(None::<Arc<Once>>);
        return next.run(Request::from_parts(parts, body.into())).await;
    };
    if name.is_empty() || name.len() > LONGEST {
        return format.no(No::wrong(format!("{NAME} is a name of 1 to {LONGEST} letters.")).at(NAME));
    }
    let mark = Mark { asked: hash(&key, &parts, &body), key_id: key.id, name };
    let place = (mark.key_id.clone(), mark.name.clone());
    let found = held(&app.answered).find(&place, &mark.asked, app.desk.clock.now());
    let (n, tell) = match found {
        Found::Another => return format.no(another()),
        Found::Same(news) => return told_again(follow(news, format).await),
        Found::First(n, tell) => (n, tell),
    };
    let (once, news) = (Once { app, n, mark, run: None, answer: None }, tell.subscribe());
    tokio::spawn(carry(once, tell, next, Request::from_parts(parts, body.into()), format));
    follow(news, format).await
}

fn told_again(mut response: Response) -> Response {
    if response.status().is_success() {
        response.headers_mut().insert(AGAIN, HeaderValue::from_static("true"));
    }
    response
}

/// Brings an answer to its end, whether somebody still listens or not. A program that lost its connection comes back for it.
async fn carry(mut once: Once, tell: watch::Sender<News>, next: Next, mut request: Request, format: Format) {
    let earlier = look_up(&once.app, &once.mark).map(|(run, answer)| (once.run, once.answer) = (run, answer));
    let once = Arc::new(once);
    let response = match earlier {
        Ok(()) => {
            request.extensions_mut().insert(Some(once.clone()));
            let response = next.run(request).await;
            if once.run.is_some() || once.answer.is_some() { told_again(response) } else { response }
        }
        Err(no) => format.no(no),
    };
    let (head, body) = response.into_parts();
    tell.send_modify(|news| news.head = Some((head.status, head.headers)));
    let (mut body, mut size) = (body.into_data_stream(), 0);
    while let Some(Ok(piece)) = body.next().await {
        size += piece.len();
        tell.send_modify(|news| news.pieces.push(piece));
    }
    held(&once.app.answered).over(&once.place(), once.n, size);
    tell.send_modify(|news| news.over = true);
}

/// The answer from its beginning on, also for whoever comes in the middle of it.
async fn follow(mut news: watch::Receiver<News>, format: Format) -> Response {
    let head = news.wait_for(|n| n.head.is_some()).await.ok().and_then(|n| n.head.clone());
    let Some((status, headers)) = head else { return format.broken("The request ended without an answer.") };
    let body = if headers.get(CONTENT_TYPE).is_some_and(|t| t.as_bytes().starts_with(b"text/event-stream")) {
        read_along(news)
    } else {
        match news.wait_for(|n| n.over).await {
            Ok(all) => Body::from(all.pieces.concat()),
            Err(_) => return format.broken("The request ended without an answer."),
        }
    };
    let mut response = Response::new(body);
    (*response.status_mut(), *response.headers_mut()) = (status, headers);
    response
}

fn read_along(news: watch::Receiver<News>) -> Body {
    Body::from_stream(stream::unfold((news, 0), async |(mut news, at)| {
        loop {
            let (piece, over) = {
                let now = news.borrow_and_update();
                (now.pieces.get(at).cloned(), now.over)
            };
            match piece {
                Some(piece) => return Some((Ok::<_, Infallible>(piece), (news, at + 1))),
                None if over || news.changed().await.is_err() => return None,
                None => {}
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::End;
    use crate::app::{Plain, Start};
    use crate::keys::KeyInput;
    use crate::v1::reply::{Done, Reply, Shape};
    use domain::chat::{Finish, Message};
    use mock::folder::Folder;
    use serde_json::json;
    use store::MemorySecrets;

    fn place(n: usize) -> Place {
        ("key".into(), n.to_string())
    }
    fn known(all: &mut Answered, n: usize, now: i64) -> bool {
        let found = all.find(&place(n), "a", now);
        if let Found::First(id, _) = found {
            all.bad(&place(n), id);
        }
        matches!(found, Found::Same(_))
    }
    /// An answer of so many bytes that ended well at this time.
    fn add(all: &mut Answered, n: usize, size: usize, now: i64) {
        let Found::First(id, _) = all.find(&place(n), "a", now) else { panic!("{n} is there already") };
        all.good(&place(n), id, "answer", now);
        all.over(&place(n), id, size);
    }

    #[test]
    fn answers_come_again_for_a_day_and_while_there_is_room() {
        let mut all = Answered::default();
        add(&mut all, 1, 10, 0);
        assert!(matches!(all.find(&place(1), "b", 0), Found::Another));
        assert!(known(&mut all, 1, REPEATS - 1) && !known(&mut all, 1, REPEATS));

        // The oldest makes room. One that is not over yet stays, whatever it will be.
        let Found::First(open, _) = all.find(&place(2), "a", 0) else { panic!() };
        add(&mut all, 3, ROOM / 2, 1);
        add(&mut all, 4, ROOM / 2, 2);
        assert!(known(&mut all, 3, 3));
        add(&mut all, 5, 1, 3);
        assert_eq!([2, 3, 4, 5].map(|n| known(&mut all, n, 3)), [true, false, true, true]);
        for n in 10..10 + COUNT {
            add(&mut all, n, 0, 4);
        }
        assert_eq!([2, 5, 10, 9 + COUNT].map(|n| known(&mut all, n, 4)), [true, false, true, true]);

        // One that ends without an answer is forgotten.
        let Found::First(fault, _) = all.find(&place(6), "a", 4) else { panic!() };
        all.over(&place(6), fault, 5);
        assert!(!known(&mut all, 6, 4));

        // It fails, so the next one tries again. What an earlier one says about its end changes nothing for that.
        all.bad(&place(2), open);
        let Found::First(next, _) = all.find(&place(2), "a", 5) else { panic!("it is still there") };
        all.good(&place(2), open, "answer", 5);
        all.bad(&place(2), open);
        assert!(known(&mut all, 2, 5) && all.mine(&place(2), next).unwrap().good.is_none());

        all.forget(|_, answer| answer == Some("answer"));
        assert_eq!([2, 10].map(|n| known(&mut all, n, 5)), [true, false]);
    }

    #[tokio::test]
    async fn whoever_hears_of_an_error_can_ask_again_at_once() {
        let folder = Folder::new(&domain::ids::new_id("savonce"));
        let start = Start {
            data: folder.to_path_buf(),
            secrets: Arc::new(MemorySecrets::default()),
            shell: Arc::new(Plain),
            pace: Default::default(),
            stand_in: Default::default(),
            updates: Default::default(),
        };
        let app = App::start(start).await.unwrap();
        let made = app.keys.create(&KeyInput { name: "Editor".into(), ..Default::default() }).unwrap();
        let key = app.keys.find(made["secret"].as_str().unwrap()).unwrap().unwrap();
        let mark = Mark { key_id: key.id.clone(), name: "1".into(), asked: "a".into() };
        let place = (key.id.clone(), "1".to_string());
        // The request itself is still on its way, only its last piece has not gone out yet.
        let ask = || {
            let Found::First(n, tell) = held(&app.answered).find(&place, "a", 0) else { return None };
            let once = Arc::new(Once { app: app.clone(), n, mark: mark.clone(), run: None, answer: None });
            let shape = Shape::Chat { with_usage: false };
            let mut reply = Reply::new(&app, &key, shape, "a-model", &Default::default(), &json!({ "stream": true }));
            reply.once = Some(once.clone());
            Some((reply, once, tell))
        };
        let mut first = ask().unwrap();
        assert!(ask().is_none());
        assert!(first.0.error(&No::broken("Something happened.")).contains("Something happened."));
        let mut second = ask().expect("the first one has led to nothing");
        let end = End { finish: Some(Finish::Stop), ..Default::default() };
        second.0.end(Done { message: Message::assistant("Hello."), end, message_id: None });
        drop((first, second));
        assert!(ask().is_none(), "the second one is the answer from now on");
        app.close();
    }
}
