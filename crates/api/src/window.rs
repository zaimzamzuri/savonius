//! What the window asks for. Each address does one thing and leaves the thinking to the engine.

mod accounts;
mod away;
mod backups;
mod bench;
mod brain;
mod by_hand;
mod chat;
pub mod films;
mod live;
pub mod local;
mod media;
mod pcs;
mod place;
mod planned;
mod projects;
mod runs;
mod servers;
mod skills;
pub mod tools;
mod update;
mod voice;

use crate::app::App;
use crate::oops::Oops;
use crate::{events, playground};
use axum::Router;
use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::routing::{get, post};
use serde::de::DeserializeOwned;
use std::sync::Arc;

pub use place::change as change_settings;

/// The longest message that is read.
pub const MOST: usize = 64 * 1024 * 1024;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/events", get(events::all))
        .route("/playground", post(playground::ask))
        .route("/playground/preview", post(playground::preview))
        .merge(place::routes())
        .merge(away::routes())
        .merge(backups::routes())
        .merge(accounts::routes())
        .merge(local::routes())
        .merge(media::routes())
        .merge(films::routes())
        .merge(pcs::routes())
        .merge(chat::routes())
        .merge(by_hand::routes())
        .merge(live::routes())
        .merge(projects::routes())
        .merge(brain::routes())
        .merge(runs::routes())
        .merge(planned::routes())
        .merge(tools::routes())
        .merge(servers::routes())
        .merge(skills::routes())
        .merge(bench::routes())
        .merge(update::routes())
        .merge(voice::routes())
        .layer(DefaultBodyLimit::max(MOST))
}

/// A body in JSON, with an error in our own shape when it does not fit.
pub struct Input<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Input<T> {
    type Rejection = Oops;
    async fn from_request(request: Request, state: &S) -> Result<Self, Oops> {
        match axum::Json::<T>::from_request(request, state).await {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(e) => Err(Oops::new(e.status(), "invalid_request", e.body_text())),
        }
    }
}

/// What stands behind the "?" of an address.
pub struct Words<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Words<T> {
    type Rejection = Oops;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Oops> {
        match axum::extract::Query::<T>::from_request_parts(parts, state).await {
            Ok(axum::extract::Query(value)) => Ok(Self(value)),
            Err(e) => Err(Oops::bad(e.body_text())),
        }
    }
}
