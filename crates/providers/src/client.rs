//! Sends requests to providers. The key goes only to the provider's own host, redirects are not followed,
//! and dropping a stream closes the connection.

use crate::catalogue::{self, Entry, LiveNumbers, find};
use crate::headers::{moment, read_alarm, read_report};
use crate::near::is_home;
use crate::openai::{Out, Target};
use crate::profile::{Alarm, Auth, HeaderReport, Profile, Protocol, Quirks};
use crate::sse::SseParser;
use crate::{anthropic, errors, gemini, openai};
use domain::chat::ChatRequest;
use domain::clock::SharedClock;
use domain::error::{ErrorKind, ProviderError};
use domain::event::ProviderEvent;
use domain::quota::{QuotaReport, ReportItem};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use serde_json::Value;
use std::collections::VecDeque;
use std::time::Duration;

const MAX_LIST: usize = 32 * 1024 * 1024;
const MAX_ERROR: usize = 64 * 1024;
const MAX_PAGES: usize = 20;

#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    pub connect: Duration,
    /// Until the provider starts to answer. Free endpoints often queue.
    pub first: Duration,
    /// Between two pieces of an answer. Models that think in silence need a long one.
    pub idle: Duration,
    /// For the token count after the last word.
    pub tail: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(15),
            first: Duration::from_secs(150),
            idle: Duration::from_secs(150),
            tail: Duration::from_secs(5),
        }
    }
}

/// What is needed to call one provider, taken from its profile.
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub provider: String,
    pub name: String,
    pub base_url: String,
    pub protocol: Protocol,
    pub auth: Auth,
    pub request: Quirks,
    pub report: Vec<HeaderReport>,
    pub alarm: Vec<Alarm>,
}

impl Endpoint {
    pub fn of(profile: &Profile) -> Self {
        Self {
            provider: profile.id.clone(),
            name: profile.name.clone(),
            base_url: profile.base_url.trim_end_matches('/').to_string(),
            protocol: profile.protocol,
            auth: profile.auth.clone(),
            request: profile.request.clone(),
            report: profile.report.clone(),
            alarm: profile.alarm.clone(),
        }
    }
}

pub struct Call<'a> {
    pub endpoint: &'a Endpoint,
    pub key: Option<&'a str>,
    pub model: &'a str,
    pub request: &'a ChatRequest,
    /// Fields only this route needs.
    pub extra: &'a Value,
}

/// What a provider told about the user's account.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AccountState {
    pub tier: Option<String>,
    pub settings_off: Vec<String>,
    /// Settings that are on although they should be off.
    pub settings_on: Vec<String>,
    pub report: QuotaReport,
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    /// For this computer and the network it is in. A proxy would look for them on its own side, and it would see the key.
    near: reqwest::Client,
    timeouts: Timeouts,
    clock: SharedClock,
}

enum Reader {
    OpenAi(Box<openai::Decoder>),
    Anthropic(Box<anthropic::Decoder>),
    Gemini(Box<gemini::Decoder>),
}

pub struct ChatStream {
    response: reqwest::Response,
    parser: SseParser,
    reader: Reader,
    ready: VecDeque<Result<ProviderEvent, ProviderError>>,
    timeouts: Timeouts,
    /// The provider answered in one piece although a stream was asked for.
    whole: Option<Vec<u8>>,
    done: bool,
}

/// The exact request that would be sent, without the key. Also shown in the Playground.
pub fn body(call: &Call) -> Value {
    let to = Target { provider: &call.endpoint.provider, model: call.model };
    match call.endpoint.protocol {
        Protocol::OpenaiChat => openai::body(call.request, &to, &call.endpoint.request, call.extra),
        Protocol::AnthropicMessages => anthropic::body(call.request, &to, &call.endpoint.request, call.extra),
        Protocol::Gemini => gemini::body(call.request, &to, call.extra),
    }
}

fn hide(mut error: ProviderError, key: Option<&str>) -> ProviderError {
    if let Some(key) = key.filter(|k| k.len() > 5) {
        error.message = error.message.replace(key, "[key]");
    }
    error
}

async fn read_limited(response: &mut reqwest::Response, limit: usize) -> Result<Vec<u8>, ProviderError> {
    let mut out = Vec::new();
    while let Some(piece) = response.chunk().await.map_err(|e| errors::from_transport(&e))? {
        out.extend_from_slice(&piece);
        if out.len() > limit {
            return Err(ProviderError::new(ErrorKind::UnknownProviderError, "The provider's reply is too large."));
        }
    }
    Ok(out)
}

impl Client {
    pub fn new(user_agent: &str, timeouts: Timeouts, clock: SharedClock) -> Result<Self, String> {
        let usual = || {
            reqwest::Client::builder()
                .user_agent(user_agent)
                .connect_timeout(timeouts.connect)
                .redirect(reqwest::redirect::Policy::none())
                .referer(false)
        };
        let failed = |e| format!("could not start the network client: {e}");
        Ok(Self {
            http: usual().build().map_err(failed)?,
            near: usual().no_proxy().build().map_err(failed)?,
            timeouts,
            clock,
        })
    }

    fn to(&self, url: &str) -> &reqwest::Client {
        if is_home(url) { &self.near } else { &self.http }
    }

    /// The same connections with other time limits.
    pub fn with_timeouts(&self, timeouts: Timeouts) -> Self {
        Self { timeouts, ..self.clone() }
    }

    fn headers(
        &self,
        protocol: Protocol,
        auth: &Auth,
        key: Option<&str>,
        more: &Quirks,
    ) -> Result<HeaderMap, ProviderError> {
        let mut out = HeaderMap::new();
        if protocol == Protocol::AnthropicMessages {
            out.insert("anthropic-version", HeaderValue::from_static(anthropic::VERSION));
        }
        for (name, value) in &more.headers {
            if let (Ok(name), Ok(value)) = (HeaderName::try_from(name.as_str()), HeaderValue::from_str(value)) {
                out.insert(name, value);
            }
        }
        let bad = |_| {
            ProviderError::not_sent(
                ErrorKind::AuthenticationFailed,
                "The API key contains characters that cannot be sent.",
            )
        };
        if let Some(key) = key {
            let (name, text) = match auth {
                Auth::None => return Ok(out),
                Auth::Bearer => (AUTHORIZATION, format!("Bearer {key}")),
                Auth::Header { name } => (
                    HeaderName::try_from(name.as_str()).map_err(|_| {
                        ProviderError::not_sent(
                            ErrorKind::InvalidRequest,
                            "The profile names a header that does not exist.",
                        )
                    })?,
                    key.to_string(),
                ),
            };
            let mut value = HeaderValue::from_str(&text).map_err(bad)?;
            value.set_sensitive(true);
            out.insert(name, value);
        }
        Ok(out)
    }

    async fn send(
        &self,
        request: reqwest::RequestBuilder,
        wait: Duration,
        key: Option<&str>,
    ) -> Result<reqwest::Response, ProviderError> {
        let mut response = match tokio::time::timeout(wait, request.send()).await {
            Err(_) => {
                return Err(ProviderError::new(ErrorKind::NetworkTimeout, "The provider did not answer in time."));
            }
            Ok(Err(e)) => return Err(hide(errors::from_transport(&e), key)),
            Ok(Ok(response)) => response,
        };
        let status = response.status();
        if status.is_redirection() {
            return Err(ProviderError::new(
                ErrorKind::ProviderUnavailable,
                "The provider sent the request to another address. It was not followed, to protect the key.",
            ));
        }
        if status == reqwest::StatusCode::ACCEPTED {
            return Err(ProviderError::new(
                ErrorKind::ProviderUnavailable,
                "The provider only put the request in a queue.",
            ));
        }
        if !status.is_success() {
            let headers = response.headers().clone();
            let read = async {
                let mut body = Vec::new();
                while let Ok(Some(piece)) = response.chunk().await {
                    body.extend_from_slice(&piece);
                    if body.len() > MAX_ERROR {
                        break;
                    }
                }
                body
            };
            let body = tokio::time::timeout(Duration::from_secs(15), read).await.unwrap_or_default();
            let error =
                errors::from_reply(status.as_u16(), &headers, &String::from_utf8_lossy(&body), self.clock.now());
            return Err(hide(error, key));
        }
        Ok(response)
    }

    pub async fn chat(&self, call: &Call<'_>) -> Result<ChatStream, ProviderError> {
        let e = call.endpoint;
        let mut headers = self.headers(e.protocol, &e.auth, call.key, &e.request)?;
        headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream, application/json"));
        let url = match e.protocol {
            Protocol::OpenaiChat => format!("{}/chat/completions", e.base_url),
            Protocol::AnthropicMessages => format!("{}/messages", e.base_url),
            Protocol::Gemini => {
                let model: String =
                    call.model.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')).collect();
                format!("{}/models/{model}:streamGenerateContent?alt=sse", e.base_url)
            }
        };
        let request = self.to(&url).post(&url).headers(headers).json(&body(call));
        let response = self.send(request, self.timeouts.first, call.key).await?;
        let now = self.clock.now();
        let accepted = ProviderEvent::Accepted {
            report: read_report(response.headers(), &e.report, now),
            alarm: read_alarm(response.headers(), &e.alarm, call.model),
        };
        let json = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.to_ascii_lowercase().contains("application/json"));
        Ok(ChatStream {
            response,
            parser: SseParser::default(),
            reader: match e.protocol {
                Protocol::OpenaiChat => Reader::OpenAi(Box::new(openai::Decoder::new(now))),
                Protocol::AnthropicMessages => Reader::Anthropic(Box::new(anthropic::Decoder::new(now))),
                Protocol::Gemini => Reader::Gemini(Box::new(gemini::Decoder::new(now))),
            },
            ready: VecDeque::from([Ok(accepted)]),
            timeouts: self.timeouts,
            whole: json.then(Vec::new),
            done: false,
        })
    }

    async fn get(
        &self,
        profile: &Profile,
        path: &str,
        key: Option<&str>,
        page: Option<(&str, &str)>,
    ) -> Result<Value, ProviderError> {
        let wrong = |why: String| ProviderError::not_sent(ErrorKind::InvalidRequest, why);
        let url = profile.address(path).map_err(wrong)?;
        let mut url = reqwest::Url::parse(&url).map_err(|_| wrong("The address is not valid.".into()))?;
        if let Some((name, value)) = page {
            url.query_pairs_mut().append_pair(name, value);
        }
        let headers = self.headers(profile.protocol, &profile.auth, key, &profile.request)?;
        let mut response =
            self.send(self.to(url.as_str()).get(url).headers(headers), Duration::from_secs(40), key).await?;
        let body = tokio::time::timeout(Duration::from_secs(60), read_limited(&mut response, MAX_LIST))
            .await
            .map_err(|_| ProviderError::new(ErrorKind::NetworkTimeout, "The provider's reply took too long."))??;
        serde_json::from_slice(&body)
            .map_err(|_| ProviderError::new(ErrorKind::UnknownProviderError, "The provider's reply cannot be read."))
    }

    /// The model list as it comes, for a service nobody knows yet.
    pub async fn list(&self, profile: &Profile, key: Option<&str>) -> Result<Value, ProviderError> {
        self.get(profile, profile.discovery.path.as_deref().unwrap_or("/models"), key, None).await
    }

    pub async fn catalogue(&self, profile: &Profile, key: Option<&str>) -> Result<Vec<Entry>, ProviderError> {
        // Without a list, the models that the profile names are the list.
        let Some(path) = &profile.discovery.path else {
            return Ok(profile.model.iter().map(Entry::named).collect());
        };
        // A list that is open to everybody is read without the key.
        let key = key.filter(|_| profile.discovery.needs_key);
        let mut out: Vec<Entry> = Vec::new();
        let mut page: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let mark = profile.discovery.next.as_ref().zip(page.as_deref()).map(|(n, mark)| (n.param.as_str(), mark));
            let reply = self.get(profile, path, key, mark).await?;
            let entries = catalogue::read(profile, &reply, self.clock.now())
                .map_err(|why| ProviderError::new(ErrorKind::UnknownProviderError, why))?;
            out.extend(entries);
            page = profile
                .discovery
                .next
                .as_ref()
                .and_then(|n| find(&reply, &n.at).into_iter().next()?.as_str().map(str::to_string))
                .filter(|m| !m.is_empty());
            if page.is_none() {
                break;
            }
        }
        Ok(out)
    }

    pub async fn live_limits(&self, profile: &Profile) -> Result<LiveNumbers, ProviderError> {
        let Some(live) = &profile.live_limits else { return Ok(LiveNumbers::default()) };
        Ok(catalogue::read_limits(profile, &self.get(profile, &live.path, None, None).await?))
    }

    /// Asks the provider about the account. Providers without such an address answer with nothing.
    pub async fn account(&self, profile: &Profile, key: Option<&str>) -> Result<Option<AccountState>, ProviderError> {
        let Some(check) = &profile.account else { return Ok(None) };
        let reply = self.get(profile, &check.path, key, None).await?;
        let now = self.clock.now();
        let number = |at: &String| {
            find(&reply, at)
                .into_iter()
                .next()
                .and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()))
                .filter(|n: &f64| n.is_finite() && *n >= 0.0)
        };
        let settings = |wanted: bool| {
            check
                .setting_off
                .iter()
                .filter(|s| s.when.holds(&reply) == Some(wanted))
                .map(|s| s.setting.clone())
                .collect()
        };
        let items = check.report.iter().filter_map(|r| {
            let reset_at = r
                .reset
                .as_ref()
                .and_then(|at| find(&reply, at).into_iter().next())
                .and_then(|v| moment(&v.as_str().map_or_else(|| v.to_string(), str::to_string), now));
            Some(ReportItem {
                metric: r.metric,
                window: Some(r.window),
                limit: r.limit.as_ref().and_then(number),
                remaining: Some(number(&r.remaining)?),
                reset_at,
            })
        });
        Ok(Some(AccountState {
            tier: check.tier.iter().find(|t| t.when.holds(&reply) == Some(true)).map(|t| t.id.clone()),
            settings_off: settings(true),
            settings_on: settings(false),
            report: QuotaReport { items: items.collect() },
        }))
    }
}

impl ChatStream {
    fn feed(&mut self, take: impl FnOnce(&mut Reader, &mut Out)) {
        let mut out = Vec::new();
        take(&mut self.reader, &mut out);
        self.ready.extend(out);
    }

    fn end(&mut self, said_done: bool) {
        self.done = true;
        self.feed(|r, out| match r {
            Reader::OpenAi(d) => d.end(said_done, out),
            Reader::Anthropic(d) => d.end(said_done, out),
            Reader::Gemini(d) => d.end(out),
        });
    }

    fn state(&self) -> (bool, bool) {
        match &self.reader {
            Reader::OpenAi(d) => (d.is_winding_down(), d.is_closed()),
            Reader::Anthropic(d) => (d.is_winding_down(), d.is_closed()),
            Reader::Gemini(d) => (d.is_winding_down(), d.is_closed()),
        }
    }

    fn events(&mut self, events: Vec<crate::sse::SseEvent>) {
        self.feed(|r, out| {
            for event in events {
                match r {
                    Reader::OpenAi(d) => d.event(event, out),
                    Reader::Anthropic(d) => d.event(event, out),
                    Reader::Gemini(d) => d.event(event, out),
                }
            }
        });
    }

    /// The next event. None after the last one. An error is always the last one.
    pub async fn next(&mut self) -> Option<Result<ProviderEvent, ProviderError>> {
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Some(event);
            }
            let (winding_down, closed) = self.state();
            if self.done || closed {
                return None;
            }
            let wait = if winding_down { self.timeouts.tail } else { self.timeouts.idle };
            match tokio::time::timeout(wait, self.response.chunk()).await {
                Err(_) if winding_down => self.end(true),
                Err(_) => {
                    self.done = true;
                    return Some(Err(ProviderError::new(
                        ErrorKind::StreamInterrupted,
                        "The provider stopped sending in the middle of the answer.",
                    )));
                }
                // A connection that breaks after the last word does not spoil the answer.
                Ok(Err(_)) if winding_down => self.end(true),
                Ok(Err(e)) => {
                    self.done = true;
                    let why = errors::from_transport(&e).message;
                    return Some(Err(ProviderError::new(ErrorKind::StreamInterrupted, why)));
                }
                Ok(Ok(Some(bytes))) => match &mut self.whole {
                    Some(body) => {
                        body.extend_from_slice(&bytes);
                        if body.len() > MAX_LIST {
                            self.done = true;
                            return Some(Err(ProviderError::new(
                                ErrorKind::UnknownProviderError,
                                "The answer is too large.",
                            )));
                        }
                    }
                    None => match self.parser.push(&bytes) {
                        Ok(events) => self.events(events),
                        Err(_) => {
                            self.done = true;
                            return Some(Err(ProviderError::new(
                                ErrorKind::UnknownProviderError,
                                "The provider sent a line that is too long.",
                            )));
                        }
                    },
                },
                Ok(Ok(None)) => {
                    if let Some(body) = self.whole.take() {
                        match serde_json::from_slice::<Value>(&body) {
                            Ok(reply) => self.feed(|r, out| match r {
                                Reader::OpenAi(d) => d.chunk(&reply, out),
                                Reader::Anthropic(d) => d.chunk(&reply, out),
                                Reader::Gemini(d) => d.chunk(&reply, out),
                            }),
                            Err(_) => {
                                self.done = true;
                                return Some(Err(ProviderError::new(
                                    ErrorKind::StreamInterrupted,
                                    "The provider's answer is not complete.",
                                )));
                            }
                        }
                    } else {
                        let rest = self.parser.finish();
                        self.events(rest.into_iter().collect());
                    }
                    self.end(false);
                }
            }
        }
    }
}
