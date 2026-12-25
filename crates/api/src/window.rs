//! What the window asks for. Each address does one thing and leaves the thinking to the engine.

mod accounts;
mod away;
mod backups;
mod bench;
mod chat;
mod live;
mod local;
mod place;
mod projects;
mod runs;
mod servers;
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
        .merge(chat::routes())
        .merge(live::routes())
        .merge(projects::routes())
        .merge(runs::routes())
        .merge(tools::routes())
        .merge(servers::routes())
        .merge(bench::routes())
        .merge(update::routes())
        .merge(voice::routes())
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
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
