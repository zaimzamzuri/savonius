//! A service the user brings along: an address and maybe a key. Everything else in its profile is the same for all of
//! them, or is found out by asking the service for its models.

use crate::client::Client;
use crate::near::{is_home, is_near};
use crate::profile::{Auth, FreeProof, ListedModel, Pricing, Profile, Protocol, check_url};
use domain::caps::Modality;
use domain::cost::{CostClass, Overage};
use domain::error::{ErrorKind, ProviderError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const START: &str = include_str!("../../../config/providers/own.toml");

/// How long a conversation may be where the service does not say it. Smaller than what most models can do.
pub const CONTEXT: u32 = 32_768;

/// What the user says about money. Nobody else can know it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Money {
    /// The models run on the user's own computers.
    OwnComputer,
    /// Somebody else runs it and takes nothing for it.
    Free,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Service {
    pub name: String,
    pub address: String,
    /// None: find it out.
    pub format: Option<Protocol>,
    pub money: Money,
    /// Where the service does not say it itself: how long a conversation may be, and what its models can do.
    pub context: Option<u32>,
    pub tools: Option<bool>,
    pub images: bool,
    /// Names of the models, for a service that has no list of them.
    pub models: Vec<String>,
}

/// How a service wants to be asked.
#[derive(Debug, Clone, PartialEq)]
pub struct Way {
    pub base_url: String,
    pub format: Protocol,
    pub auth: Auth,
}

fn anthropic_key() -> Auth {
    Auth::Header { name: "x-api-key".into() }
}

/// The address as people paste it, with or without the last part, turned into base addresses worth trying.
pub fn bases(address: &str) -> Result<Vec<String>, String> {
    let text = address.trim().trim_end_matches('/');
    if text.is_empty() {
        return Err("Enter the address of the service, for example http://127.0.0.1:1234.".into());
    }
    let whole = if text.contains("://") {
        text.to_string()
    } else if is_home(&format!("http://{text}")) {
        format!("http://{text}")
    } else {
        format!("https://{text}")
    };
    check_url(&whole, false).map_err(|why| {
        if whole.starts_with("http://") { format!("{why}. A key would be readable on its way there.") } else { why }
    })?;
    let mut base = whole.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/').to_string();
    for end in ["/chat/completions", "/completions", "/messages", "/models", "/responses"] {
        if let Some(short) = base.strip_suffix(end) {
            base = short.trim_end_matches('/').to_string();
            break;
        }
    }
    let path = base.splitn(4, '/').nth(3).unwrap_or_default();
    let last = path.rsplit('/').next().unwrap_or_default();
    let versioned = last.strip_prefix('v').is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()));
    Ok(if versioned { vec![base] } else { vec![format!("{base}/v1"), base] })
}

/// Anthropic's list has its own look. Several services answer in it although they were asked in the other format.
fn format_of(list: &Value) -> Protocol {
    let first = list.pointer("/data/0");
    let has = |key: &str| first.is_some_and(|f| f.get(key).is_some());
    let anthropic = list.get("object").is_none() && !has("object") && first.is_some_and(|f| f["type"] == "model");
    if anthropic { Protocol::AnthropicMessages } else { Protocol::OpenaiChat }
}

impl Service {
    /// The profile of a new one. `day`: today, as in "2026-12-25".
    pub fn profile(&self, id: &str, way: &Way, day: &str) -> Result<Profile, String> {
        let start: Profile = toml::from_str(START).map_err(|e| e.to_string())?;
        self.put_into(Profile { id: id.into(), ..start }, way, day)
    }

    /// Writes what the form says into a profile. Everything the form does not ask for stays as it is.
    pub fn put_into(&self, mut p: Profile, way: &Way, day: &str) -> Result<Profile, String> {
        p.name = Some(self.name.trim()).filter(|n| !n.is_empty()).unwrap_or("My service").into();
        p.version = day.into();
        p.protocol = way.format;
        p.base_url.clone_from(&way.base_url);
        p.website.clone_from(&way.base_url);
        p.auth = way.auth.clone();
        p.discovery.needs_key = way.auth != Auth::None;
        let (class, proof, funded) = match self.money {
            Money::OwnComputer => (CostClass::OwnComputer, FreeProof::User, Some(false)),
            Money::Free => (CostClass::RecurringFree, FreeProof::User, Some(false)),
            Money::Unknown => (CostClass::Unknown, FreeProof::Listed, None),
        };
        p.class = class;
        p.tier[0].funded = funded;
        p.pricing = Pricing { proof, url: way.base_url.clone(), checked: day.into() };
        p.overage = if self.money == Money::Unknown { Overage::Unknown } else { Overage::Stops };
        let mine = self.money == Money::OwnComputer;
        p.privacy.trains_on_data = mine.then_some(false);
        p.privacy.keeps_data = mine.then_some(false);
        let note = if mine {
            "Nothing leaves your own computers."
        } else {
            "Whoever runs this service can read what you send."
        };
        p.privacy.note = Some(note.into());
        p.defaults.context_window = Some(self.context.unwrap_or(CONTEXT));
        p.defaults.tools = Some(self.tools.unwrap_or(true));
        p.defaults.input = if self.images { vec![Modality::Text, Modality::Image] } else { vec![] };
        let names: Vec<&str> = self.models.iter().map(|m| m.trim()).filter(|m| !m.is_empty()).collect();
        if !names.is_empty() {
            let known = std::mem::take(&mut p.model);
            let fresh = |id: &str| ListedModel { id: id.into(), ..Default::default() };
            let one = |id: &str| known.iter().find(|m| m.id == id).cloned().unwrap_or_else(|| fresh(id));
            p.model = names.into_iter().map(one).collect();
            p.discovery.path = None;
            p.discovery.needs_key = false;
        } else if p.discovery.path.is_none() {
            p.model.clear();
            p.discovery.path = Some("/models".into());
        }
        p.check()?;
        Ok(p)
    }

    /// The other way round, to fill the form with what was saved.
    pub fn of(p: &Profile) -> Self {
        let money = match p.class {
            CostClass::OwnComputer => Money::OwnComputer,
            CostClass::RecurringFree if p.pricing.proof == FreeProof::User => Money::Free,
            _ => Money::Unknown,
        };
        Self {
            name: p.name.clone(),
            address: p.base_url.clone(),
            format: Some(p.protocol),
            money,
            context: p.defaults.context_window,
            tools: p.defaults.tools,
            images: p.defaults.input.contains(&Modality::Image),
            models: if p.discovery.path.is_none() { p.model.iter().map(|m| m.id.clone()).collect() } else { vec![] },
        }
    }

    /// Asks the service for its models in every way that makes sense and keeps the first one that works.
    /// Nothing but the list is asked for, so it uses no allowance.
    pub async fn find(&self, client: &Client, key: Option<&str>, day: &str) -> Result<Way, ProviderError> {
        let wrong = |why: String| ProviderError::not_sent(ErrorKind::InvalidRequest, why);
        let bases = bases(&self.address).map_err(wrong)?;
        if self.money == Money::OwnComputer && !is_home(&bases[0]) {
            return Err(wrong("This address is on the internet, not on one of your own computers.".into()));
        }
        let auths = match (key, self.format) {
            (None, _) => vec![Auth::None],
            (_, Some(Protocol::AnthropicMessages)) => vec![anthropic_key(), Auth::Bearer],
            _ => vec![Auth::Bearer, anthropic_key()],
        };
        let mut said: Option<ProviderError> = None;
        for base_url in &bases {
            for auth in &auths {
                let asks = if *auth == anthropic_key() { Protocol::AnthropicMessages } else { Protocol::OpenaiChat };
                let format = self.format.unwrap_or(asks);
                let way = Way { base_url: base_url.clone(), format, auth: auth.clone() };
                if !self.models.iter().all(|m| m.trim().is_empty()) {
                    return Ok(way);
                }
                let profile = self.profile("own", &way, day).map_err(wrong)?;
                match client.list(&profile, key).await {
                    Ok(list) if list.pointer("/data").is_some_and(Value::is_array) => {
                        let format = self.format.unwrap_or_else(|| format_of(&list));
                        return Ok(Way { format, ..way });
                    }
                    Ok(_) => {}
                    Err(e) if !e.reached => return Err(nobody_there(&self.address, e)),
                    // A refused key says more than a page that is not there.
                    Err(e) => match &said {
                        Some(old) if old.kind == ErrorKind::AuthenticationFailed => {}
                        _ => said = Some(e),
                    },
                }
            }
        }
        Err(match said {
            Some(e) if e.kind != ErrorKind::ModelNotFound => e,
            _ => ProviderError::new(
                ErrorKind::ModelNotFound,
                "This address answers, but it has no list of models. Check the address, or type in the names of the models.",
            ),
        })
    }
}

/// Whether two addresses lead to the same program. A key given for one of them may go to the other only then.
pub fn same_place(a: &str, b: &str) -> bool {
    let place = |address: &str| {
        let url = reqwest::Url::parse(bases(address).ok()?.first()?).ok()?;
        Some((url.scheme().to_string(), url.host_str()?.to_string(), url.port_or_known_default()))
    };
    place(a).is_some_and(|p| Some(p) == place(b))
}

/// Whether a provider was made by the form. Only those are changed and removed by it.
pub fn is_from_form(id: &str) -> bool {
    id == "own" || id.starts_with("own-")
}

fn nobody_there(address: &str, error: ProviderError) -> ProviderError {
    let near = bases(address).is_ok_and(|b| is_near(&b[0]));
    let hint = if near { " Start the program first, then try again." } else { "" };
    ProviderError { message: format!("Nothing answers at this address.{hint} ({})", error.message), ..error }
}

/// An id for the file: the name in small letters, with a number when it is taken.
pub fn new_id(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut slug = String::from("own-");
    for c in name.trim().to_lowercase().chars().take(40) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-').to_string();
    let mut id = slug.clone();
    let mut n = 1;
    while taken(&id) {
        n += 1;
        id = format!("{slug}-{n}");
    }
    id
}

/// The file as it is saved.
pub fn text(profile: &Profile) -> Result<String, String> {
    let body = toml::to_string(profile).map_err(|e| e.to_string())?;
    Ok(format!(
        "# A service you added yourself. Change it as you like: docs/PROVIDERS.md says what every line means.\n{body}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::cost::PriceVerdict;
    use serde_json::json;

    fn way(base_url: &str) -> Way {
        Way { base_url: base_url.into(), format: Protocol::OpenaiChat, auth: Auth::Bearer }
    }

    #[test]
    fn an_address_works_however_it_is_pasted() {
        for (typed, first) in [
            ("127.0.0.1:1234", "http://127.0.0.1:1234/v1"),
            ("http://localhost:11434/", "http://localhost:11434/v1"),
            ("http://localhost:11434/v1", "http://localhost:11434/v1"),
            (" http://192.168.1.7:8080/v1/chat/completions ", "http://192.168.1.7:8080/v1"),
            ("api.example.com", "https://api.example.com/v1"),
            ("https://api.example.com/openai/v1/models?limit=5", "https://api.example.com/openai/v1"),
            ("https://api.example.com/anthropic", "https://api.example.com/anthropic/v1"),
            ("https://api.example.com/v1beta/messages", "https://api.example.com/v1beta"),
            ("bedroom-pc:8080", "http://bedroom-pc:8080/v1"),
            ("https://v2.example.com", "https://v2.example.com/v1"),
        ] {
            assert_eq!(bases(typed).unwrap()[0], first, "{typed}");
        }
        assert_eq!(bases("https://x.example/vision").unwrap().len(), 2, "\"vision\" is not a version");
        assert!(bases("http://api.example.com/v1").unwrap_err().contains("https://"));
        assert!(bases("https://me:secret@example.com").is_err());
        assert!(bases("  ").is_err());
    }

    #[test]
    fn what_is_said_about_money_decides() {
        let mut s = Service { name: "Mine".into(), money: Money::OwnComputer, ..Default::default() };
        let p = s.profile("own-mine", &way("http://127.0.0.1:1/v1"), "2026-12-25").unwrap();
        assert_eq!(
            (p.class, p.tier[0].funded, p.privacy.keeps_data),
            (CostClass::OwnComputer, Some(false), Some(false))
        );
        assert!(
            s.profile("own-mine", &way("https://api.example.com/v1"), "2026-12-25")
                .unwrap_err()
                .contains("own computer"),
            "a server on the internet is nobody's own computer"
        );
        s.money = Money::Unknown;
        let p = s.profile("own-mine", &way("https://api.example.com/v1"), "2026-12-25").unwrap();
        assert_eq!((p.class, p.overage.clone(), p.tier[0].funded), (CostClass::Unknown, Overage::Unknown, None));
        let entries = crate::catalogue::read(&p, &json!({ "data": [{ "id": "big" }] }), 0).unwrap();
        assert_eq!(entries[0].price.verdict(), PriceVerdict::Unknown);
    }

    #[test]
    fn a_saved_service_can_be_read_and_changed_again() {
        let s = Service {
            name: "Büro \"2\"".into(),
            address: "http://192.168.1.7:8080/v1".into(),
            format: Some(Protocol::AnthropicMessages),
            money: Money::OwnComputer,
            context: Some(8_192),
            tools: Some(false),
            images: true,
            models: vec!["one".into(), "two".into()],
        };
        let w = Way {
            base_url: "http://192.168.1.7:8080/v1".into(),
            format: Protocol::AnthropicMessages,
            auth: anthropic_key(),
        };
        let p = s.profile("own-buero", &w, "2026-12-25").unwrap();
        let again = Profile::parse(&text(&p).unwrap()).unwrap();
        assert_eq!(again, p);
        assert_eq!(Service::of(&again), s);
        // What was written into the file by hand stays when the form is used once more.
        let mut by_hand = again;
        by_hand.model[1].note = Some("slow".into());
        by_hand.request.max_tokens_field = Some("max_completion_tokens".into());
        let less = Service { models: vec!["two".into()], images: false, ..s.clone() };
        let p = less.put_into(by_hand, &w, "2026-12-26").unwrap();
        assert_eq!((p.model.len(), p.model[0].note.as_deref()), (1, Some("slow")));
        assert!(p.request.max_tokens_field.is_some() && p.defaults.input.is_empty());
        let p = Service { models: vec![], ..s }.put_into(p, &w, "2026-12-26").unwrap();
        assert_eq!((p.model.len(), p.discovery.path.as_deref()), (0, Some("/models")));
    }

    #[test]
    fn a_key_stays_with_the_address_it_was_given_for() {
        assert!(same_place("http://localhost:1234", "http://localhost:1234/v1/models"));
        assert!(same_place("https://api.example.com/v1", "api.example.com"));
        for other in ["http://localhost:1235", "http://127.0.0.1:1234", "https://localhost:1234", "nothing at all"] {
            assert!(!same_place("http://localhost:1234", other), "{other}");
        }
    }

    #[test]
    fn models_that_never_write_are_left_out() {
        let p = Service::default().profile("own", &way("http://127.0.0.1:1/v1"), "2026-12-25").unwrap();
        let list = json!({ "data": [
            { "id": "qwen4-35b", "max_model_len": 65536 }, { "id": "Text-Embedding-3-small" }, { "id": "whisper-1" },
            { "id": "priced", "pricing": { "prompt": "0.000001", "completion": "0" } } ] });
        let entries = crate::catalogue::read(&p, &list, 0).unwrap();
        assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["qwen4-35b", "priced"]);
        assert_eq!(entries[0].caps.context_window, Some(65_536));
    }

    #[test]
    fn the_look_of_the_list_tells_the_format() {
        let openai = json!({ "object": "list", "data": [{ "id": "a", "object": "model" }] });
        let anthropic = json!({ "data": [{ "type": "model", "id": "a", "display_name": "A" }], "has_more": false });
        assert_eq!(
            (format_of(&openai), format_of(&anthropic), format_of(&json!({ "data": [] }))),
            (Protocol::OpenaiChat, Protocol::AnthropicMessages, Protocol::OpenaiChat)
        );
    }

    #[test]
    fn every_service_gets_a_name_of_its_own() {
        assert_eq!(new_id("LM Studio (office)", |_| false), "own-lm-studio-office");
        assert_eq!(new_id("LM Studio", |id| id == "own-lm-studio" || id == "own-lm-studio-2"), "own-lm-studio-3");
        assert_eq!(new_id("我的", |_| false), "own");
    }
}
