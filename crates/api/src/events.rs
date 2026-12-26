//! One stream with everything that happens, for the window. After a gap it goes on where it was.

use crate::app::App;
use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::Response;
use engine::hub::Item;
use futures_util::stream;
use serde::Deserialize;
use serde_json::json;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::mpsc;

/// A sign of life that every reader ignores.
pub const ALIVE: &str = ": still here\n\n";

/// Lines for a stream of events, written by one task and sent by the server.
pub struct Lines {
    out: mpsc::Sender<Bytes>,
}

impl Lines {
    pub fn new() -> (Self, Response) {
        let (out, mut lines) = mpsc::channel::<Bytes>(256);
        let body =
            Body::from_stream(stream::poll_fn(move |cx| lines.poll_recv(cx).map(|b| b.map(Ok::<_, Infallible>))));
        let response = Response::builder()
            .header(CONTENT_TYPE, "text/event-stream; charset=utf-8")
            .header(CACHE_CONTROL, "no-store")
            .body(body)
            .expect("the headers above are valid");
        (Self { out }, response)
    }
    /// False: nobody reads any more.
    pub async fn send(&self, text: String) -> bool {
        self.out.send(Bytes::from(text)).await.is_ok()
    }
    /// Sends all of it as soon as there is room. Whoever reads slowly gets it in larger pieces, and nobody waits for that.
    pub async fn flush(&self, waiting: &mut String) {
        if let Ok(room) = self.out.reserve().await {
            room.send(Bytes::from(std::mem::take(waiting)));
        }
    }
    pub async fn closed(&self) {
        self.out.closed().await
    }
}

#[derive(Deserialize)]
pub struct After {
    after: Option<u64>,
    /// With everything that is still known about the runs that are at work now.
    #[serde(default)]
    running: bool,
}

fn line(item: &Item) -> String {
    format!("id: {}\ndata: {}\n\n", item.id, serde_json::to_string(item).unwrap_or_default())
}

pub async fn all(State(app): State<Arc<App>>, Query(q): Query<After>) -> Response {
    tracing::info!("a window is there");
    let (lines, response) = Lines::new();
    let after = match q.after {
        None if q.running => app.desk.hub.before_runs(&app.runs.at_work_ids()),
        after => after,
    };
    let mut watch = app.desk.hub.watch(after);
    tokio::spawn(async move {
        let hello =
            |last: u64, reset: bool| format!("event: hello\ndata: {}\n\n", json!({ "last": last, "reset": reset }));
        let mut first = hello(watch.last, watch.reset);
        watch.missed.iter().for_each(|i| first.push_str(&line(i)));
        if !lines.send(first).await {
            return;
        }
        // An event may be both among the missed ones and the first new ones.
        let mut last = watch.last;
        loop {
            let next = tokio::select! {
                _ = app.stop.cancelled() => return,
                _ = lines.closed() => return,
                next = tokio::time::timeout(Duration::from_secs(15), watch.next.recv()) => next,
            };
            let mut text = String::new();
            match next {
                Err(_) => text.push_str(ALIVE),
                Ok(Ok(item)) if item.id > last => {
                    last = item.id;
                    text.push_str(&line(&item));
                }
                Ok(Ok(_)) => {}
                Ok(Err(RecvError::Lagged(_))) => {
                    // This window was too slow. It has to look at everything again.
                    last = app.desk.hub.watch(None).last;
                    text.push_str(&hello(last, true));
                }
                Ok(Err(RecvError::Closed)) => return,
            }
            // Whatever else is ready goes along in the same piece.
            while text.len() < 60_000 {
                match watch.next.try_recv() {
                    Ok(item) if item.id > last => {
                        last = item.id;
                        text.push_str(&line(&item));
                    }
                    Ok(_) => {}
                    Err(TryRecvError::Lagged(_)) => {
                        last = app.desk.hub.watch(None).last;
                        text.push_str(&hello(last, true));
                    }
                    Err(_) => break,
                }
            }
            if !text.is_empty() && !lines.send(text).await {
                return;
            }
        }
    });
    response
}
