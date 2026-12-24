//! Reads any provider's model list with the help of its profile. A list that cannot be read is an error, never an empty list:
//! "no models" and "could not find out" lead to different decisions.

use crate::headers::moment;
use crate::profile::{Discovery, FreeProof, ListedModel, Profile, Rule};
use domain::caps::{Capabilities, Modality};
use domain::cost::{PriceCard, PriceSource};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub caps: Capabilities,
    pub price: PriceCard,
    pub retires_at: Option<i64>,
}

impl Entry {
    /// A model that only the profile names, for a provider without a list.
    pub fn named(m: &ListedModel) -> Self {
        Self {
            id: m.id.clone(),
            name: m.name.clone().unwrap_or_else(|| m.id.clone()),
            caps: Capabilities::default(),
            price: PriceCard::default(),
            retires_at: None,
        }
    }
}

/// Follows a JSON pointer in which "*" stands for every entry of a list.
pub fn find<'a>(value: &'a Value, pointer: &str) -> Vec<&'a Value> {
    let mut found = vec![value];
    for step in pointer.split('/').skip(1) {
        found = found
            .into_iter()
            .flat_map(|v| match (step, v) {
                ("*", Value::Array(list)) => list.iter().collect(),
                ("*", _) => vec![],
                (_, Value::Object(map)) => map.get(&step.replace("~1", "/").replace("~0", "~")).into_iter().collect(),
                (_, Value::Array(list)) => step.parse::<usize>().ok().and_then(|i| list.get(i)).into_iter().collect(),
                _ => vec![],
            })
            .collect();
    }
    found.retain(|v| !v.is_null());
    found
}

fn first<'a>(value: &'a Value, places: &[String]) -> Option<&'a Value> {
    places.iter().find_map(|p| find(value, p).into_iter().next())
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A list, or text with commas.
fn words(value: &Value) -> Vec<String> {
    match value {
        Value::Array(list) => list.iter().filter_map(text).collect(),
        Value::String(s) => s.split(',').map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect(),
        _ => vec![],
    }
}

impl Rule {
    /// None when the entry says nothing about it.
    pub fn holds(&self, entry: &Value) -> Option<bool> {
        let value = find(entry, &self.at).into_iter().next();
        if self.absent {
            return Some(value.is_none());
        }
        let value = value?;
        let string = text(value).unwrap_or_default();
        let mut ok = true;
        if let Some(wanted) = &self.is {
            ok &= value == wanted;
        }
        if let Some(word) = &self.has {
            let list = words(value);
            if list.is_empty() {
                return None;
            }
            ok &= list.iter().any(|w| w.eq_ignore_ascii_case(word));
        }
        if let Some(start) = &self.starts {
            ok &= string.starts_with(start.as_str());
        }
        if let Some(end) = &self.ends {
            ok &= string.ends_with(end.as_str());
        }
        if self.is.is_none() && self.has.is_none() && self.starts.is_none() && self.ends.is_none() {
            ok = !matches!(value, Value::Bool(false));
        }
        Some(ok)
    }
}

fn any(rules: &[Rule], entry: &Value) -> Option<bool> {
    let answers: Vec<bool> = rules.iter().filter_map(|r| r.holds(entry)).collect();
    if answers.is_empty() { None } else { Some(answers.contains(&true)) }
}

fn smallest(entry: &Value, places: &[String]) -> Option<u32> {
    let numbers =
        places.iter().flat_map(|p| find(entry, p)).filter_map(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()));
    numbers.filter(|n| *n > 0).min().map(|n| n.min(u32::MAX as u64) as u32)
}

fn modalities(entry: &Value, places: &[String]) -> Vec<Modality> {
    let mut out: Vec<Modality> = Vec::new();
    for word in first(entry, places).map(words).unwrap_or_default() {
        let kind = match word.to_ascii_lowercase().as_str() {
            "text" => Modality::Text,
            "image" => Modality::Image,
            "audio" => Modality::Audio,
            "video" => Modality::Video,
            "file" | "document" | "pdf" => Modality::File,
            _ => continue,
        };
        if !out.contains(&kind) {
            out.push(kind);
        }
    }
    out
}

/// Numbers that say when a price applies, not what it is.
const CONDITIONS: [&str; 4] = ["min_prompt_tokens", "utc_start", "utc_end", "utc_days"];

/// Every number under the price field, however deep: a model that is free by day and costs money by night is not free.
fn collect_prices(value: &Value, path: &str, factor: f64, out: &mut BTreeMap<String, f64>) {
    match value {
        Value::Number(n) => {
            out.insert(path.to_string(), n.as_f64().unwrap_or(f64::NAN) * factor);
        }
        Value::String(s) => {
            if let Ok(n) = s.trim().parse::<f64>() {
                out.insert(path.to_string(), n * factor);
            }
        }
        Value::Array(list) => {
            list.iter().enumerate().for_each(|(i, v)| collect_prices(v, &format!("{path}.{i}"), factor, out))
        }
        Value::Object(map) => map.iter().filter(|(k, _)| !CONDITIONS.contains(&k.as_str())).for_each(|(k, v)| {
            let name = match k.as_str() {
                "prompt" => "input",
                "completion" => "output",
                other => other,
            };
            collect_prices(v, &if path.is_empty() { name.to_string() } else { format!("{path}.{name}") }, factor, out)
        }),
        _ => {}
    }
}

fn price(entry: &Value, rules: &Discovery, url: &str, now: i64) -> PriceCard {
    let mut prices = BTreeMap::new();
    if let Some(map) = &rules.prices {
        let factor = if map.unit == "token" { 1e6 } else { 1.0 };
        find(entry, &map.at).into_iter().for_each(|v| collect_prices(v, "", factor, &mut prices));
    }
    // A mark that is missing is not a mark.
    let free_flag = (!rules.free.is_empty()).then(|| rules.free.iter().all(|r| r.holds(entry) == Some(true)));
    PriceCard {
        prices,
        free_flag,
        source: PriceSource::Catalogue,
        source_url: Some(url.to_string()),
        verified_at: Some(now),
    }
}

fn day_or_moment(value: &Value, now: i64) -> Option<i64> {
    let text = text(value)?;
    crate::profile::parse_day(&text).or_else(|| if text.len() > 9 { moment(&text, now) } else { None })
}

pub fn read(profile: &Profile, reply: &Value, now: i64) -> Result<Vec<Entry>, String> {
    let rules = &profile.discovery;
    let lists: Vec<&Vec<Value>> = find(reply, &rules.list).into_iter().filter_map(Value::as_array).collect();
    if lists.is_empty() && rules.may_be_missing && reply.is_object() && reply.get("error").is_none() {
        return Ok(vec![]);
    }
    if lists.is_empty() {
        return Err(format!("The model list of {} does not look as expected.", profile.name));
    }
    let url = rules.path.as_deref().and_then(|p| profile.address(p).ok()).unwrap_or_default();
    let mut out: Vec<Entry> = Vec::new();
    let mut readable = 0;
    for entry in lists.into_iter().flatten() {
        let Some(id) = find(entry, &rules.fields.id).into_iter().next().and_then(text) else { continue };
        readable += 1;
        if !rules.only.iter().all(|r| r.holds(entry) == Some(true)) {
            continue;
        }
        let id = id.strip_prefix(rules.fields.strip.as_str()).unwrap_or(&id).to_string();
        let small = id.to_lowercase();
        if out.iter().any(|e| e.id == id) || rules.leave_out.iter().any(|word| small.contains(word.as_str())) {
            continue;
        }
        let f = &rules.fields;
        let price = match profile.pricing.proof {
            // A service that names a price is believed, whatever its user said.
            FreeProof::Catalogue | FreeProof::User => price(entry, rules, &url, now),
            // This list says nothing about prices, so the profile has to.
            FreeProof::Listed => PriceCard::default(),
        };
        out.push(Entry {
            name: first(entry, &f.name).and_then(text).unwrap_or_else(|| id.clone()),
            caps: Capabilities {
                input: modalities(entry, &f.input),
                output: modalities(entry, &f.output),
                context_window: smallest(entry, &f.context),
                max_input: smallest(entry, &f.max_input),
                max_output: smallest(entry, &f.max_output),
                streaming: any(&f.streaming, entry),
                tools: any(&f.tools, entry),
                parallel_tools: any(&f.parallel_tools, entry),
                structured_output: any(&f.structured_output, entry),
                json_mode: any(&f.json_mode, entry),
                reasoning: any(&f.reasoning, entry),
                reasoning_levels: first(entry, &f.levels).map(words).unwrap_or_default(),
                parameters: first(entry, &f.parameters).map(words).unwrap_or_default(),
                ..Default::default()
            },
            price,
            retires_at: first(entry, &f.retires).and_then(|v| day_or_moment(v, now)),
            id,
        });
    }
    if readable == 0 && !find(reply, &format!("{}/0", rules.list)).is_empty() {
        return Err(format!("The model list of {} has entries without names.", profile.name));
    }
    Ok(out)
}

/// Limits read from the provider's own data: one number per plan, metric and window, and the weight of each model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveNumbers {
    pub limits: Vec<(String, domain::quota::Metric, domain::quota::Window, f64)>,
    pub weights: BTreeMap<String, f64>,
}

pub fn read_limits(profile: &Profile, reply: &Value) -> LiveNumbers {
    let Some(live) = &profile.live_limits else { return LiveNumbers::default() };
    let number =
        |at: &str| find(reply, at).into_iter().next().and_then(Value::as_f64).filter(|n| n.is_finite() && *n >= 0.0);
    LiveNumbers {
        limits: live.value.iter().filter_map(|v| Some((v.tier.clone(), v.metric, v.window, number(&v.at)?))).collect(),
        weights: live
            .weights
            .as_deref()
            .and_then(|at| find(reply, at).into_iter().next()?.as_object().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(id, n)| Some((id, n.as_f64().filter(|n| *n > 0.0)?)))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::built_in;
    use domain::cost::PriceVerdict;

    const NOW: i64 = 1_797_000_000_000;

    fn profile(id: &str) -> Profile {
        built_in().into_iter().find(|p| p.id == id).unwrap()
    }

    fn free(entries: &[Entry]) -> Vec<&str> {
        let mut ids: Vec<&str> =
            entries.iter().filter(|e| e.price.verdict() == PriceVerdict::Free).map(|e| e.id.as_str()).collect();
        ids.sort();
        ids
    }

    /// Taken from the providers' public lists on 23 December 2026 and shortened.
    fn fixture(name: &str) -> Value {
        let path = format!("{}/../../tests/fixtures/catalogues/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn list(id: &str) -> Vec<Entry> {
        read(&profile(id), &fixture(id), NOW).unwrap()
    }

    #[test]
    fn only_a_price_of_zero_everywhere_is_free() {
        let entries = list("openrouter");
        assert_eq!(
            free(&entries),
            [
                "google/gemma-4-31b-it:free",
                "nvidia/nemotron-3.5-lightning:free",
                "nvidia/nemotron-3.5-super-vl:free",
                "z-ai/glm-5.3:free"
            ]
        );
        let glm = entries.iter().find(|e| e.id == "z-ai/glm-5.3:free").unwrap();
        assert_eq!((glm.caps.context_window, glm.caps.max_output), (Some(1_048_576), Some(943_718)));
        assert_eq!((glm.caps.tools, glm.caps.structured_output), (Some(true), Some(true)));
        assert_eq!(glm.caps.reasoning_levels, ["max", "high", "low"]);
        assert_eq!(glm.retires_at, domain::clock::parse_time("2027-01-07T00:00:00Z"));
        let lightning = entries.iter().find(|e| e.id == "nvidia/nemotron-3.5-lightning:free").unwrap();
        assert_eq!(lightning.caps.structured_output, Some(false));
    }

    #[test]
    fn a_price_that_only_applies_at_night_is_still_a_price() {
        let id = "z-ai/glm-5.3:free";
        let mut list = fixture("openrouter");
        let i = list["data"].as_array().unwrap().iter().position(|m| m["id"] == id).unwrap();
        list["data"][i]["pricing"]["overrides"] =
            serde_json::json!([{ "utc_start": 18, "utc_end": 6, "prompt": "0", "completion": "0" }]);
        assert!(free(&read(&profile("openrouter"), &list, NOW).unwrap()).contains(&id));
        list["data"][i]["pricing"]["overrides"][0]["completion"] = "0.0000001".into();
        assert!(!free(&read(&profile("openrouter"), &list, NOW).unwrap()).contains(&id));
        list["data"][i]["pricing"] = serde_json::json!({ "prompt": "-1", "completion": "-1" });
        assert!(!free(&read(&profile("openrouter"), &list, NOW).unwrap()).contains(&id), "-1 means that it depends");
        list["data"][i]["pricing"] = serde_json::json!({ "prompt": "0", "completion": "0" });
        list["data"][i]["alias_target"] = serde_json::json!({ "slug": "z-ai/glm-5.3" });
        assert!(!free(&read(&profile("openrouter"), &list, NOW).unwrap()).contains(&id), "a name that leads elsewhere");
    }

    #[test]
    fn a_free_name_with_a_price_and_a_zero_price_without_a_mark_are_both_refused() {
        let entries = list("aihubmix");
        // Not free although their names end in ":free", or although their price is zero: they are in the test data.
        assert_eq!(free(&entries), ["coding-glm-5.3-free", "coding-minimax-m3-free", "glm-5.3-free"]);
        assert!(!entries.iter().any(|e| e.id == "span-01-lite-free"), "decision models are not chat models");
        let unknown = entries.iter().find(|e| e.id == "glm-5.3-free").unwrap();
        assert_eq!(
            (unknown.caps.tools, unknown.caps.context_window),
            (None, None),
            "silence is not a no and not a yes"
        );
    }

    #[test]
    fn a_providers_own_mark_beats_the_price_it_shows() {
        let entries = list("kenari");
        assert_eq!(
            free(&entries),
            ["glm-4-6v-flash:free", "glm-4-7-flash:free", "nemotron-3-5-super-vl:free", "solar-mini-4-5:free"]
        );
        assert_eq!(entries.iter().find(|e| e.id == "gemini-3-8-flash").unwrap().retires_at, Some(1_798_088_400_000));
        assert!(free(&list("llmgateway")).is_empty(), "zero prices are not the mark here");
    }

    #[test]
    fn reads_marks_written_as_words_and_lists_inside_lists() {
        let entries = list("novai");
        assert_eq!(free(&entries), ["glm-4.1v-thinking-flash", "glm-4.6v-flash", "glm-4.7-flash"]);
        assert_eq!(free(&list("dlnew")), ["deepseek/deepseek-v4.1-flash-1214"]);
        let account = serde_json::json!({ "data": { "plan": { "free_core": { "models": [{ "slug": "gpt-6-luna" }, { "slug": "clef" }] } } } });
        assert_eq!(free(&read(&profile("experiential"), &account, NOW).unwrap()), ["clef", "gpt-6-luna"]);
        let none = serde_json::json!({ "data": { "plan": { "free_core": null } } });
        assert!(read(&profile("experiential"), &none, NOW).unwrap().is_empty());
    }

    #[test]
    fn a_list_without_prices_proves_nothing() {
        let reply = serde_json::json!({ "models": [{ "name": "models/gemini-helium", "displayName": "Gemini Helium", "inputTokenLimit": 1048576, "outputTokenLimit": 65536,
            "supportedGenerationMethods": ["generateContent"], "thinking": true }, { "name": "models/embedding", "supportedGenerationMethods": ["embedContent"] }] });
        let entries = read(&profile("google"), &reply, NOW).unwrap();
        assert_eq!(
            (entries.len(), entries[0].id.as_str(), entries[0].caps.max_output),
            (1, "gemini-helium", Some(65_536))
        );
        assert_eq!(entries[0].price.verdict(), PriceVerdict::Unknown);
    }

    #[test]
    fn an_unreadable_list_is_an_error_and_an_empty_one_is_not() {
        let p = profile("openrouter");
        assert!(read(&p, &serde_json::json!({ "error": "no" }), NOW).is_err());
        assert!(read(&p, &serde_json::json!({ "data": [{ "model": "x" }] }), NOW).is_err());
        assert!(read(&p, &serde_json::json!({ "data": [] }), NOW).unwrap().is_empty());
    }

    #[test]
    fn reads_limits_the_provider_publishes_as_data() {
        let found = read_limits(&profile("kenari"), &fixture("kenari-limits")).limits;
        assert_eq!(
            found.iter().map(|l| (l.0.as_str(), l.3)).collect::<Vec<_>>(),
            [("free", 50.0), ("free", 5.0), ("topup", 1000.0), ("topup", 10.0)]
        );
        let found = read_limits(&profile("aihubmix"), &fixture("aihubmix-limits"));
        assert_eq!((found.weights["coding-glm-5.3-free"], found.limits.len()), (2.0, 4));
    }
}
