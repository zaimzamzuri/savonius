//! One request to one model, exactly as the user set it up. Tools can be offered, but nothing is run here.

use crate::app::App;
use crate::events::Lines;
use crate::oops::{Answer as Result, Oops};
use crate::window::Input;
use axum::Json;
use axum::extract::State;
use axum::response::IntoResponse;
use domain::chat::{ChatRequest, ResponseFormat};
use domain::error::ProviderError;
use domain::event::RunEvent;
use domain::task::Mode;
use engine::gateway::{Answer, Order};
use engine::router::Job;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Trial {
    /// None: the router chooses.
    route_id: Option<String>,
    mode: Mode,
    request: ChatRequest,
    /// Tools of the app to show to the model.
    tool_names: Vec<String>,
    stream: bool,
}

impl Trial {
    fn order(self, app: &App) -> Result<Order> {
        let mut request = self.request;
        if !request.messages.iter().any(|m| !m.parts.is_empty()) {
            return Err(Oops::bad("Write something first."));
        }
        let all = crate::window::tools::every(app);
        for offer in all.iter().filter(|o| self.tool_names.contains(&o.name)) {
            if !request.tools.iter().any(|t| t.name == offer.name) {
                request.tools.push(offer.spec());
            }
        }
        let job = Job { pinned: self.route_id.filter(|r| !r.is_empty()), ..Job::of(&request, self.mode) };
        Ok(Order::new(request, job, "playground"))
    }
}

/// Did the answer keep to the format that was asked for? None: none was.
fn fits(format: Option<&ResponseFormat>, text: &str) -> Value {
    let Some(format) = format else { return Value::Null };
    let found =
        serde_json::from_str::<Value>(text).map_err(|e| format!("This is not JSON: {e}")).and_then(|v| match format {
            ResponseFormat::Schema { schema, .. } => tools::schema::check(schema, &v),
            ResponseFormat::Json => Ok(()),
        });
    json!({ "ok": found.is_ok(), "problem": found.err() })
}

fn done(a: &Answer, format: Option<&ResponseFormat>) -> Value {
    json!({
        "type": "done", "fits": fits(format, &a.response.message.text()), "message": { "text": a.response.message.text(), "tool_calls": a.response.message.tool_calls }, "finish": a.response.finish, "usage": a.response.usage,
        "route_id": a.route.id, "model": a.route.name, "provider": a.route.provider_name, "upstream": a.route.upstream_id, "answered_as": a.response.upstream_model,
        "simulated": a.route.simulated, "why": a.why, "attempts": a.attempts, "first_token_ms": a.first_token_ms, "latency_ms": a.latency_ms,
        "cut": a.cut.as_ref().map(|e| e.message.clone()), "request_id": a.request_id,
    })
}

fn failed(e: &ProviderError) -> Value {
    json!({ "type": "failed", "kind": e.kind, "message": e.message, "advice": e.kind.advice(), "retry_at": e.retry_at })
}

pub async fn preview(State(app): State<Arc<App>>, Input(trial): Input<Trial>) -> Result {
    let order = trial.order(&app)?;
    Ok(Json(app.desk.gateway.preview(&order)?).into_response())
}

pub async fn ask(State(app): State<Arc<App>>, Input(trial): Input<Trial>) -> Result {
    let stream = trial.stream;
    let format = trial.request.response_format.clone();
    let order = trial.order(&app)?;
    if !stream {
        return Ok(Json(done(&app.ask(order).await?, format.as_ref())).into_response());
    }
    let (lines, response) = Lines::new();
    let (out, mut events) = mpsc::unbounded_channel::<RunEvent>();
    let cancel = order.cancel.clone();
    let desk = app.desk.clone();
    let mut work = tokio::spawn(async move {
        desk.gateway
            .ask(order, &move |event| {
                let _ = out.send(event);
            })
            .await
    });
    tokio::spawn(async move {
        let data = |v: &Value| format!("data: {v}\n\n");
        loop {
            let text = tokio::select! {
                biased;
                _ = lines.closed() => {
                    // Whoever asked has gone, so the model can stop as well.
                    cancel.cancel();
                    return;
                }
                Some(event) = events.recv() => data(&json!(event)),
                result = &mut work => {
                    while let Ok(event) = events.try_recv() {
                        lines.send(data(&json!(event))).await;
                    }
                    let last = match result {
                        Ok(Ok(answer)) => done(&answer, format.as_ref()),
                        Ok(Err(e)) => failed(&e),
                        Err(e) => json!({ "type": "failed", "kind": "internal", "message": format!("The app made a mistake: {e}") }),
                    };
                    lines.send(data(&last)).await;
                    return;
                }
                _ = tokio::time::sleep(Duration::from_secs(15)) => ": still here\n\n".to_string(),
            };
            lines.send(text).await;
        }
    });
    Ok(response)
}
