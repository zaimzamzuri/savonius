//! A provider's profile: a plain data file that says how to talk to it, what is free there and how that was checked.
//! Profiles can be updated without a new version of the app. They hold data only and can never run anything.

use crate::near::{is_home, is_near};
use domain::caps::Capabilities;
use domain::cost::{CostClass, Overage, UseCase};
use domain::quota::{Constraint, Metric, Window};
use domain::route::Privacy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    OpenaiChat,
    AnthropicMessages,
    Gemini,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenaiChat => "openai_chat",
            Self::AnthropicMessages => "anthropic_messages",
            Self::Gemini => "gemini",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Auth {
    #[default]
    Bearer,
    Header {
        name: String,
    },
    /// For servers on the user's own network that ask for nothing.
    None,
}

/// A question about one entry of a model list. Every part that is given has to hold.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    /// Where to look, as a JSON pointer: "/pricing/free".
    pub at: String,
    pub is: Option<Value>,
    /// A list, or text with commas, that contains this.
    pub has: Option<String>,
    pub starts: Option<String>,
    pub ends: Option<String>,
    /// The entry must not have this at all.
    pub absent: bool,
}

/// Where a model list keeps its prices. Every number found there has to be zero.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceMap {
    pub at: String,
    /// "token" or "million": what one price is for.
    pub unit: String,
}

/// Where a model list keeps what. Several places may be named: numbers take the smallest, texts the first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Fields {
    pub id: String,
    /// Taken off the front of the id.
    pub strip: String,
    pub name: Vec<String>,
    pub context: Vec<String>,
    pub max_input: Vec<String>,
    pub max_output: Vec<String>,
    pub input: Vec<String>,
    pub output: Vec<String>,
    pub levels: Vec<String>,
    pub parameters: Vec<String>,
    /// The day the model goes away.
    pub retires: Vec<String>,
    pub streaming: Vec<Rule>,
    pub tools: Vec<Rule>,
    pub parallel_tools: Vec<Rule>,
    pub structured_output: Vec<Rule>,
    pub json_mode: Vec<Rule>,
    pub reasoning: Vec<Rule>,
}

impl Default for Fields {
    fn default() -> Self {
        Self {
            id: "/id".into(),
            strip: String::new(),
            name: vec!["/name".into(), "/display_name".into()],
            context: vec![],
            max_input: vec![],
            max_output: vec![],
            input: vec![],
            output: vec![],
            levels: vec![],
            parameters: vec![],
            retires: vec![],
            streaming: vec![],
            tools: vec![],
            parallel_tools: vec![],
            structured_output: vec![],
            json_mode: vec![],
            reasoning: vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NextPage {
    /// Where the reply keeps the mark of the next page.
    pub at: String,
    /// The name it is sent back under.
    pub param: String,
}

/// How to ask a provider which models it has and how to read the answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Discovery {
    /// Added to the base address, or a complete address on the same host. Left out: there is no list to read.
    pub path: Option<String>,
    pub needs_key: bool,
    /// Where the list is. "*" stands for every entry: "/providers/*/models".
    pub list: String,
    /// The provider leaves the list out when there is nothing for this account.
    pub may_be_missing: bool,
    pub next: Option<NextPage>,
    /// Entries that fail one of these are left out.
    pub only: Vec<Rule>,
    /// Entries are left out as well when their id contains one of these words, whatever the size of its letters.
    pub leave_out: Vec<String>,
    /// The provider's own mark for a free model. All of them have to hold.
    pub free: Vec<Rule>,
    pub prices: Option<PriceMap>,
    pub fields: Fields,
}

impl Default for Discovery {
    fn default() -> Self {
        Self {
            path: None,
            needs_key: false,
            list: "/data".into(),
            may_be_missing: false,
            next: None,
            only: vec![],
            leave_out: vec![],
            free: vec![],
            prices: None,
            fields: Fields::default(),
        }
    }
}

/// Limits the provider publishes as data, read again now and then because it changes them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveLimits {
    pub path: String,
    #[serde(default)]
    pub value: Vec<LiveValue>,
    /// Where the weights are: a table of model id and number.
    #[serde(default)]
    pub weights: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveValue {
    pub tier: String,
    pub metric: Metric,
    pub window: Window,
    pub at: String,
}

/// What the provider tells about the user's own account.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AccountCheck {
    pub path: String,
    /// The first plan whose rule holds is the one in force.
    pub tier: Vec<TierRule>,
    /// Account settings that are proven to be off.
    pub setting_off: Vec<SettingRule>,
    pub report: Vec<BodyReport>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierRule {
    pub id: String,
    pub when: Rule,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingRule {
    pub setting: String,
    pub when: Rule,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyReport {
    pub metric: Metric,
    pub window: Window,
    pub remaining: String,
    #[serde(default)]
    pub limit: Option<String>,
    #[serde(default)]
    pub reset: Option<String>,
}

/// Where the proof comes from that something is free.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreeProof {
    /// The provider's own model list: a price of zero, its own free mark, or both where it has both.
    Catalogue,
    /// The provider's documentation names the model as free, and so does this profile.
    Listed,
    /// The user says so about everything here: the models run on their own computers, or nobody takes anything for them.
    User,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pricing {
    pub proof: FreeProof,
    pub url: String,
    /// The day the page was read, as in "2026-12-23".
    pub checked: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Quirks {
    /// "max_tokens" unless the provider wants another name.
    pub max_tokens_field: Option<String>,
    /// Ask for the token count at the end of a stream. On unless the provider refuses it.
    pub stream_usage: Option<bool>,
    /// "reasoning_effort" as OpenAI has it, or "reasoning.effort" as OpenRouter has it.
    pub reasoning_field: Option<String>,
    /// The field for the most tokens of thinking. Left out: the provider cannot be told.
    pub thinking_limit_field: Option<String>,
    /// The provider refuses a strict answer format and tools in the same request.
    pub no_schema_with_tools: bool,
    /// The provider refuses a strict answer format in a stream, so the answer is asked for in one piece.
    pub no_schema_in_stream: bool,
    /// It is not known whether the provider takes any answer format, so the wish only stands in the question.
    pub no_answer_format: bool,
    /// Fields added to every request, for example the ones that rule out paid use.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub body: Value,
    pub headers: BTreeMap<String, String>,
}

/// A reply header that must not appear on a free request. If it does, money may have been spent and the route is paused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alarm {
    pub header: String,
    /// Only this value is an alarm. Left out: any value is.
    #[serde(default)]
    pub value: Option<String>,
    /// The header names the model that answered; anything but the model asked for is an alarm.
    #[serde(default)]
    pub names_model: bool,
    /// The header holds a number; anything above this is an alarm.
    #[serde(default)]
    pub above: Option<f64>,
    /// It tells that there is money on the account, so nothing there is used until the user has looked at it.
    #[serde(default)]
    pub account: bool,
    /// A whole sentence for the user.
    pub means: String,
}

/// Which reply headers carry what is left of an allowance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeaderReport {
    pub metric: Metric,
    #[serde(default)]
    pub window: Option<Window>,
    #[serde(default)]
    pub limit: Option<String>,
    pub remaining: String,
    #[serde(default)]
    pub reset: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    pub id: String,
    pub label: String,
    /// Does having this plan mean that there is money or a card on the account? Leave out if it depends.
    #[serde(default)]
    pub funded: Option<bool>,
    /// What the user has to do once to get it, in plain words. Empty for the plan everybody starts with.
    #[serde(default)]
    pub unlock: String,
    #[serde(default)]
    pub class: Option<CostClass>,
    #[serde(default)]
    pub limit: Vec<Constraint>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ListedModel {
    pub id: String,
    pub name: Option<String>,
    /// The name the same model has everywhere. Worked out from the id when left out.
    pub canonical: Option<String>,
    /// Whether the documentation names it as free. Models that are only described here are not free by that.
    pub free: bool,
    pub class: Option<CostClass>,
    pub weight: Option<f64>,
    pub caps: Capabilities,
    /// Replaces the plan's limits of the same kind for this model.
    pub limit: Vec<Constraint>,
    pub note: Option<String>,
    /// Request fields this model refuses, such as "temperature".
    pub refuses: Vec<String>,
    /// Why this model is of no use here, for example because it never writes text.
    pub skip: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub schema: u32,
    pub id: String,
    pub name: String,
    /// The date of this profile. A later one replaces an earlier one.
    pub version: String,
    pub summary: String,
    pub website: String,
    #[serde(default)]
    pub key_url: Option<String>,
    #[serde(default)]
    pub docs: Vec<String>,
    pub protocol: Protocol,
    pub base_url: String,
    pub class: CostClass,
    #[serde(default)]
    pub auth: Auth,
    #[serde(default)]
    pub discovery: Discovery,
    #[serde(default)]
    pub live_limits: Option<LiveLimits>,
    #[serde(default)]
    pub account: Option<AccountCheck>,
    pub pricing: Pricing,
    pub overage: Overage,
    #[serde(default)]
    pub overage_note: Option<String>,
    /// Last day of a promotion, as in "2027-03-30".
    #[serde(default)]
    pub promotion_ends: Option<String>,
    #[serde(default)]
    pub privacy: Privacy,
    #[serde(default)]
    pub request: Quirks,
    #[serde(default)]
    pub report: Vec<HeaderReport>,
    #[serde(default)]
    pub alarm: Vec<Alarm>,
    pub tier: Vec<Tier>,
    /// Abilities every model here has, unless the list or the model's own entry says otherwise.
    #[serde(default)]
    pub defaults: Capabilities,
    #[serde(default)]
    pub model: Vec<ListedModel>,
    /// What the terms allow the free models to be used for. Empty: no limit was found.
    #[serde(default)]
    pub uses: Vec<UseCase>,
    /// Things the user should know before connecting it.
    #[serde(default)]
    pub notes: Vec<String>,
    /// How sure this profile is: "checked", "partly" or "unclear". "none": nothing there is free at the moment.
    #[serde(default)]
    pub confidence: Option<String>,
    /// Quick to sign up for and useful on its own, so it stands at the top of the list.
    #[serde(default)]
    pub good_start: bool,
    /// The one to begin with. It stands above the other good ones.
    #[serde(default)]
    pub first: bool,
    #[serde(default)]
    pub simulated: bool,
}

impl Profile {
    pub fn parse(text: &str) -> Result<Self, String> {
        let profile: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        profile.check()?;
        Ok(profile)
    }

    /// A profile that fails here is not used at all. Half a profile could make something look free that is not.
    pub fn check(&self) -> Result<(), String> {
        let fail = |what: String| Err(format!("profile \"{}\": {what}", self.id));
        if self.schema != SCHEMA {
            return fail(format!("written for version {} of the format, this app reads version {SCHEMA}", self.schema));
        }
        if self.id.is_empty()
            || !self.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        {
            return fail("the id may only have small letters, digits, - and _".into());
        }
        if let Err(why) = check_url(&self.base_url, self.simulated) {
            return fail(why);
        }
        for url in self.docs.iter().chain([&self.website, &self.pricing.url]).chain(&self.key_url) {
            if !self.simulated
                && let Err(why) = check_url(url, false)
            {
                return fail(why);
            }
        }
        // Nothing on the internet runs on the user's own computer, and only there a price needs no proof.
        let mut classes = self.tier.iter().filter_map(|t| t.class).chain(self.model.iter().filter_map(|m| m.class));
        let own = self.class == CostClass::OwnComputer || classes.any(|c| c == CostClass::OwnComputer);
        if own && !is_home(&self.base_url) {
            return fail("only an address in your own network can be your own computer".into());
        }
        if parse_day(&self.version).is_none() || parse_day(&self.pricing.checked).is_none() {
            return fail("dates are written like 2026-12-23".into());
        }
        if self.promotion_ends.as_deref().is_some_and(|d| parse_day(d).is_none()) {
            return fail("the end of the promotion is not a date".into());
        }
        if self.tier.is_empty() {
            return fail("at least one plan is needed".into());
        }
        for limit in self.tier.iter().flat_map(|t| &t.limit).chain(self.model.iter().flat_map(|m| &m.limit)) {
            if let Err(why) = limit.check() {
                return fail(why);
            }
        }
        // The key may only ever go to the address the user sees, so every other address has to be on the same host.
        let asks = [
            self.discovery.path.as_ref(),
            self.live_limits.as_ref().map(|l| &l.path),
            self.account.as_ref().map(|a| &a.path),
        ];
        for path in asks.into_iter().flatten() {
            self.address(path).map_err(|why| format!("profile \"{}\": {why}", self.id))?;
        }
        if self.pricing.proof == FreeProof::Catalogue
            && self.discovery.free.is_empty()
            && self.discovery.prices.is_none()
        {
            return fail("the free models are to be read from the model list, but nothing says how".into());
        }
        if self.discovery.prices.as_ref().is_some_and(|p| !matches!(p.unit.as_str(), "token" | "million")) {
            return fail("prices are per \"token\" or per \"million\"".into());
        }
        if self.overage == Overage::Stops && self.alarm.iter().any(|a| a.account) {
            return fail("an alarm about the whole account has no effect where the free part simply stops".into());
        }
        if !matches!(self.request.body, Value::Null | Value::Object(_)) {
            return fail("extra request fields must be a table".into());
        }
        // These decide what is sent and to whom, so a profile may not set them.
        if let Value::Object(body) = &self.request.body
            && let Some(key) = body
                .keys()
                .find(|k| matches!(k.as_str(), "model" | "messages" | "tools" | "stream" | "models" | "plugins"))
        {
            return fail(format!("a profile may not set \"{key}\""));
        }
        if let Some(name) = self
            .request
            .headers
            .keys()
            .find(|k| matches!(k.to_ascii_lowercase().as_str(), "authorization" | "host" | "cookie"))
        {
            return fail(format!("a profile may not set the header \"{name}\""));
        }
        Ok(())
    }

    /// A path under the base address, or a complete address on the same host.
    pub fn address(&self, path: &str) -> Result<String, String> {
        if path.starts_with('/') {
            return Ok(format!("{}{path}", self.base_url.trim_end_matches('/')));
        }
        check_url(path, self.simulated)?;
        let host = |text: &str| {
            reqwest::Url::parse(text).ok().and_then(|u| Some((u.host_str()?.to_string(), u.port_or_known_default())))
        };
        if host(path) == host(&self.base_url) {
            Ok(path.to_string())
        } else {
            Err(format!("\"{path}\" is on another host than the provider's own address"))
        }
    }

    pub fn tier(&self, id: &str) -> &Tier {
        self.tier.iter().find(|t| t.id == id).unwrap_or(&self.tier[0])
    }

    /// The end of the last day where that comes first, 14 hours before it is midnight in London. A few hours less for
    /// free are better than an hour that costs money.
    pub fn promotion_ends_at(&self) -> Option<i64> {
        self.promotion_ends.as_deref().and_then(parse_day).map(|start| start + 10 * domain::clock::HOUR)
    }

    /// Does the user have to say whether there is money on an account with this plan? Not where nothing is ever charged,
    /// and not where people with money on the account have a plan of their own to choose.
    pub fn asks_money(&self, tier: &Tier) -> bool {
        match tier.funded {
            None => true,
            Some(true) => false,
            Some(false) => self.overage != Overage::Stops && !self.tier.iter().any(|t| t.funded == Some(true)),
        }
    }

    /// Would the list of another version of this profile have been read the same way, from the same place?
    pub fn reads_like(&self, other: &Self) -> bool {
        self.base_url == other.base_url
            && self.discovery == other.discovery
            && self.pricing.proof == other.pricing.proof
    }

    pub fn price_checked_at(&self) -> Option<i64> {
        parse_day(&self.pricing.checked)
    }

    pub fn listed(&self, upstream_id: &str) -> Option<&ListedModel> {
        self.model.iter().find(|m| m.id == upstream_id)
    }

    /// The limits in force for one model: the plan's, with the model's own in place of those of the same kind.
    pub fn limits(&self, tier: &str, upstream_id: &str) -> Vec<Constraint> {
        let own = self.listed(upstream_id).map(|m| m.limit.as_slice()).unwrap_or_default();
        let mut out: Vec<Constraint> = own.to_vec();
        out.extend(
            self.tier(tier)
                .limit
                .iter()
                .filter(|c| !own.iter().any(|o| o.metric == c.metric && o.window == c.window && o.scope == c.scope))
                .cloned(),
        );
        out
    }
}

/// Only encrypted addresses, except for programs on the user's own computers.
pub fn check_url(text: &str, only_here: bool) -> Result<(), String> {
    let url = reqwest::Url::parse(text).map_err(|_| format!("\"{text}\" is not a web address"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("the address must not contain a user name or password".into());
    }
    match url.scheme() {
        "http" | "https" if only_here && !is_near(text) => {
            Err("a practice provider may only run on this computer".into())
        }
        "https" => Ok(()),
        "http" if is_home(text) => Ok(()),
        _ => Err(format!("\"{text}\" must start with https:// (http:// only works for your own computers)")),
    }
}

/// "2026-12-23" as the first moment of that day, UTC.
pub fn parse_day(text: &str) -> Option<i64> {
    let day: jiff::civil::Date = text.parse().ok()?;
    let midnight = day.to_datetime(jiff::civil::Time::midnight()).to_zoned_datetime(jiff::tz::TimeZone::UTC).ok()?;
    Some(midnight.timestamp().as_millisecond())
}

const FILES: [&str; 11] = [
    include_str!("../../../config/providers/openrouter.toml"),
    include_str!("../../../config/providers/google.toml"),
    include_str!("../../../config/providers/groq.toml"),
    include_str!("../../../config/providers/inferaft.toml"),
    include_str!("../../../config/providers/dlnew.toml"),
    include_str!("../../../config/providers/kenari.toml"),
    include_str!("../../../config/providers/aihubmix.toml"),
    include_str!("../../../config/providers/experiential.toml"),
    include_str!("../../../config/providers/novai.toml"),
    include_str!("../../../config/providers/llmgateway.toml"),
    include_str!("../../../config/providers/nvidia.toml"),
];

/// The profiles that come with the app. A test reads every one of them, so none can be missing here.
pub fn built_in() -> Vec<Profile> {
    FILES.iter().filter_map(|text| Profile::parse(text).ok()).collect()
}

/// The file a built-in profile was read from, with its comments, for somebody who wants to change it.
pub fn built_in_text(id: &str) -> Option<&'static str> {
    FILES.iter().copied().find(|text| Profile::parse(text).is_ok_and(|p| p.id == id))
}

/// This computer, among the providers and among the accounts.
pub const THIS_PC: &str = "this-pc";

/// The names of the user's other computers begin like this, and no others do.
pub const OTHER_PC: &str = "pc_";

/// This computer or another one of the user's that runs models for it.
pub fn is_own_pc(id: &str) -> bool {
    id == THIS_PC || id.starts_with(OTHER_PC)
}

/// This computer as a provider, with the models that are in the user's folder now.
pub fn this_pc(models: Vec<ListedModel>) -> Result<Profile, String> {
    let own = Profile::parse(include_str!("../../../config/providers/this-pc.toml"))?;
    Ok(Profile { model: models, ..own })
}

/// Another computer of the user. It runs its models in the same way, so all the rest is the same too.
pub fn other_pc(id: &str, name: &str, models: Vec<ListedModel>) -> Result<Profile, String> {
    let here = this_pc(models)?;
    let note = format!("Your text goes to {name} and nowhere else. Nobody on the way can read it.");
    Ok(Profile {
        id: id.into(),
        name: name.into(),
        summary: format!("Models that run on {name}, another PC of yours. They need no account and no internet."),
        privacy: Privacy { note: Some(note), ..here.privacy },
        ..here
    })
}

/// The provider that runs inside the app. `base_url` is where it listens this time.
pub fn practice(base_url: &str) -> Result<Profile, String> {
    Profile::parse(&include_str!("../../../config/providers/practice.toml").replace("http://127.0.0.1:0/v1", base_url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_is_a_provider_too() {
        let models = vec![ListedModel { id: "small:q4_0".into(), free: true, ..Default::default() }];
        let p = this_pc(models).unwrap();
        assert_eq!((p.id.as_str(), p.class, p.auth.clone()), (THIS_PC, CostClass::OwnComputer, Auth::None));
        p.check().unwrap();
        assert!(!p.simulated && p.discovery.path.is_none() && p.listed("small:q4_0").is_some());
        assert_eq!((p.privacy.keeps_data, p.privacy.trains_on_data), (Some(false), Some(false)));
        assert!(!built_in().iter().any(|p| p.id == THIS_PC), "it is only there when there are models");
        let other = other_pc("pc_1", "BEDROOM-PC", p.model.clone()).unwrap();
        other.check().unwrap();
        assert_eq!((other.name.as_str(), other.class, &other.model), ("BEDROOM-PC", CostClass::OwnComputer, &p.model));
        assert!(
            other.privacy.note.as_ref().is_some_and(|n| n.contains("BEDROOM-PC"))
                && !p.privacy.note.unwrap().contains("BEDROOM")
        );
        assert_eq!((other.privacy.keeps_data, other.privacy.trains_on_data), (Some(false), Some(false)));
        assert!(is_own_pc(THIS_PC) && is_own_pc("pc_1") && !is_own_pc("groq") && !is_own_pc("pc-shop"));
    }

    #[test]
    fn every_built_in_profile_is_sound() {
        let all = built_in();
        assert_eq!(all.len(), 11, "one of them cannot be read");
        for p in &all {
            assert!(!p.simulated && p.base_url.starts_with("https://") && !p.summary.is_empty(), "{}", p.id);
            assert!(p.confidence.is_some() && p.overage_note.is_some() && p.privacy.note.is_some(), "{}", p.id);
            assert_eq!(p.tier.iter().filter(|t| t.id == p.tier[0].id).count(), 1);
            // Money can only be ruled out when the provider stops by itself or the account has none.
            let safe = p.overage == Overage::Stops
                || matches!(p.overage, Overage::Setting { .. })
                || p.tier[0].funded == Some(false);
            assert!(safe, "{}", p.id);
            if p.pricing.proof == FreeProof::Listed {
                assert!(p.model.iter().any(|m| m.free), "{} names no free model", p.id);
            }
            let text = toml::to_string(p).unwrap();
            assert_eq!(&Profile::parse(&text).unwrap(), p, "{} changes when it is written and read again", p.id);
        }
        assert!(practice("http://127.0.0.1:1234/v1").unwrap().simulated);
    }

    #[test]
    fn it_asks_about_money_exactly_where_money_could_be_taken() {
        let asks = |id: &str, tier: usize| {
            let p = built_in().into_iter().find(|p| p.id == id).unwrap();
            p.asks_money(&p.tier[tier])
        };
        // One plan only, and nothing says that it stops: whoever bought credits there has to say so.
        assert!(asks("inferaft", 0) && asks("nvidia", 0));
        // The choice of the plan is the answer.
        assert!(!asks("groq", 0) && !asks("groq", 1) && !asks("google", 0) && !asks("aihubmix", 0));
        // It never charges.
        assert!(!asks("dlnew", 0));
        // The plan is open, so it asks.
        assert!(asks("openrouter", 0) && asks("kenari", 0));
        let blind = change("groq", "kind = \"charges\"", "kind = \"stops\"");
        assert!(blind.unwrap_err().contains("no effect"));
    }

    #[test]
    fn the_example_in_the_documents_works() {
        let page = include_str!("../../../docs/PROVIDERS.md").replace('\r', "");
        let example = page.split("```toml\n").nth(1).and_then(|t| t.split("```").next()).unwrap();
        let p = Profile::parse(example).unwrap();
        assert!(p.listed("name-of-the-model").is_some() && p.pricing.proof == FreeProof::User);
        assert_eq!((&p.auth, p.limits("own", "name-of-the-model").len()), (&Auth::None, 1));
    }

    fn change(id: &str, from: &str, to: &str) -> Result<Profile, String> {
        let text = toml::to_string(built_in().iter().find(|p| p.id == id).unwrap()).unwrap();
        assert!(text.contains(from), "{from}\n{text}");
        Profile::parse(&text.replacen(from, to, 1))
    }

    #[test]
    fn a_profile_cannot_send_the_key_elsewhere() {
        let list = "path = \"https://aihubmix.com/api/v1/models\"";
        assert!(
            change("aihubmix", list, "path = \"https://elsewhere.com/models\"").unwrap_err().contains("another host")
        );
        assert!(change("aihubmix", list, "path = \"http://aihubmix.com/models\"").is_err());
        assert!(change("aihubmix", list, "path = \"https://aihubmix.com@elsewhere.com/models\"").is_err());
        assert!(
            change(
                "groq",
                "base_url = \"https://api.groq.com/openai/v1\"",
                "base_url = \"http://api.groq.com/openai/v1\""
            )
            .is_err()
        );
        assert!(
            change("groq", "max_tokens_field = \"max_completion_tokens\"", "headers = { Authorization = \"x\" }")
                .is_err()
        );
        assert!(
            change("groq", "max_tokens_field = \"max_completion_tokens\"", "body = { models = [\"paid\"] }").is_err()
        );
    }

    #[test]
    fn only_an_address_at_home_can_be_the_users_own_computer() {
        let class = "class = \"RECURRING_FREE\"";
        assert!(change("groq", class, "class = \"OWN_COMPUTER\"").unwrap_err().contains("own network"));
        let page = include_str!("../../../docs/PROVIDERS.md").replace('\r', "");
        let example = page.split("```toml\n").nth(1).and_then(|t| t.split("```").next()).unwrap();
        assert!(example.contains("class = \"OWN_COMPUTER\""));
        assert!(Profile::parse(&example.replace("http://127.0.0.1:11434", "https://api.example.com")).is_err());
        assert!(Profile::parse(&example.replace("127.0.0.1", "bedroom-pc")).is_ok());
    }

    #[test]
    fn a_profile_with_a_mistake_is_not_used_at_all() {
        assert!(change("groq", "schema = 1", "schema = 2").is_err());
        assert!(change("groq", "limit = 100.0", "limit = -1.0").is_err());
        assert!(change("groq", "id = \"groq\"", "id = \"../groq\"").is_err());
        assert!(change("groq", "id = \"groq\"", "id = \"groq\"\nsurprise = true").is_err());
        assert!(change("inferaft", "promotion_ends = \"2027-03-30\"", "promotion_ends = \"soon\"").is_err());
        let p = change("inferaft", "name", "name").unwrap();
        assert_eq!(
            p.promotion_ends_at(),
            domain::clock::parse_time("2027-03-30T10:00:00Z"),
            "in Kiribati the day is over"
        );
    }

    #[test]
    fn a_models_own_limit_replaces_the_plans() {
        let mut p = built_in().into_iter().find(|p| p.id == "groq").unwrap();
        let own = Constraint { limit: Some(3.0), ..p.tier[0].limit[0].clone() };
        p.model[0].limit = vec![own];
        let limits = p.limits("free", "openai/gpt-oss-120b");
        assert_eq!((limits.len(), limits[0].limit), (4, Some(3.0)));
        assert_eq!(p.limits("free", "openai/gpt-oss-20b")[0].limit, Some(10.0));
    }

    #[test]
    fn googles_models_have_the_limits_that_google_shows() {
        let p = built_in().into_iter().find(|p| p.id == "google").unwrap();
        let numbers = |model: &str| {
            let of = |metric: &str, window: &str| {
                let all = p.limits("free", model);
                let found = all
                    .iter()
                    .filter(|l| serde_json::json!([l.metric, l.window]) == serde_json::json!([metric, window]));
                found.map(|l| l.limit.unwrap()).collect::<Vec<_>>()
            };
            [of("requests", "minute"), of("tokens_input", "minute"), of("requests", "day")].concat()
        };
        for strong in ["gemini-helium", "gemini-4-hydrogen", "gemini-3.8-flash", "gemini-3.6-flash"] {
            assert_eq!(numbers(strong), [5.0, 250_000.0, 20.0], "{strong}");
        }
        for light in ["gemini-3.5-flash-lite", "gemini-3.1-flash-lite"] {
            assert_eq!(numbers(light), [15.0, 250_000.0, 500.0], "{light}");
        }
        for gemma in ["gemma-4-31b-it", "gemma-4-26b-a4b-it"] {
            assert_eq!(numbers(gemma), [30.0, 16_000.0, 14_400.0], "{gemma}");
        }
        assert_eq!(p.model.iter().filter(|m| m.free).count(), 8);
        assert_eq!(built_in().iter().filter(|p| p.first).map(|p| p.id.as_str()).collect::<Vec<_>>(), ["google"]);
    }
}
