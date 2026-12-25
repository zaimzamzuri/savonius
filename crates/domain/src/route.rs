//! A route is one model at one provider on one account. The same model elsewhere is a different route
//! with its own limits, abilities and price.

use crate::caps::Capabilities;
use crate::cost::{CostClass, Overage, PriceCard, UseCase};
use crate::quota::Constraint;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RouteStatus {
    #[default]
    Discovered,
    Unverified,
    Verified,
    Eligible,
    RateLimited,
    Degraded,
    Offline,
    Expired,
    Discontinued,
    Paid,
    Blocked,
}

impl RouteStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Discovered => "DISCOVERED",
            Self::Unverified => "UNVERIFIED",
            Self::Verified => "VERIFIED",
            Self::Eligible => "ELIGIBLE",
            Self::RateLimited => "RATE_LIMITED",
            Self::Degraded => "DEGRADED",
            Self::Offline => "OFFLINE",
            Self::Expired => "EXPIRED",
            Self::Discontinued => "DISCONTINUED",
            Self::Paid => "PAID",
            Self::Blocked => "BLOCKED",
        }
    }
}

/// What the provider does with the text it receives. `None` means it does not say.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Privacy {
    pub trains_on_data: Option<bool>,
    pub keeps_data: Option<bool>,
    pub region: Option<String>,
    pub note: Option<String>,
    pub url: Option<String>,
}

/// How careful a project or request has to be with its text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    #[default]
    Normal,
    /// Only providers that say they do not train on the text.
    NoTraining,
    /// Only providers that say they neither train on it nor keep it.
    Private,
    /// Only the user's own computers.
    Home,
}

impl Sensitivity {
    pub fn refuses(self, route: &ModelRoute) -> Option<&'static str> {
        self.judge(&route.privacy, route.class == CostClass::OwnComputer)
    }

    fn judge(self, privacy: &Privacy, own: bool) -> Option<&'static str> {
        if own {
            // It does not leave the house, so there is nobody to promise anything.
            return None;
        }
        let no_training = privacy.trains_on_data == Some(false);
        let not_kept = privacy.keeps_data == Some(false);
        match self {
            Self::Normal => None,
            Self::NoTraining if no_training => None,
            Self::NoTraining => Some("this project's text may only go to providers that say they do not train on it"),
            Self::Private if no_training && not_kept => None,
            Self::Private => {
                Some("this project's text may only go to providers that say they neither train on it nor keep it")
            }
            Self::Home => Some("only models on your own PCs may read this chat"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelRoute {
    pub id: String,
    pub provider_id: String,
    pub provider_name: String,
    pub account_id: String,
    /// The provider's own name for the model.
    pub upstream_id: String,
    /// The same model has the same canonical name everywhere.
    pub canonical_id: String,
    pub family: String,
    /// The line of models it belongs to, such as "deepseek".
    #[serde(default)]
    pub lineage: String,
    pub name: String,
    pub protocol: String,
    pub base_url: String,
    pub caps: Capabilities,
    pub price: PriceCard,
    pub class: CostClass,
    pub overage: Overage,
    #[serde(default)]
    pub promotion_ends_at: Option<i64>,
    pub constraints: Vec<Constraint>,
    /// How many request units one request takes where the provider weighs them.
    pub request_weight: f64,
    pub privacy: Privacy,
    pub enabled: bool,
    pub status: RouteStatus,
    #[serde(default)]
    pub status_reasons: Vec<String>,
    #[serde(default)]
    pub suspended: Option<String>,
    /// True only for the built-in practice provider. Its answers are made up and labelled so.
    #[serde(default)]
    pub simulated: bool,
    /// Extra request fields this provider needs, from its profile.
    #[serde(default)]
    pub extra: Value,
    /// Request fields this model refuses.
    #[serde(default)]
    pub refuses: Vec<String>,
    /// What the terms allow it to be used for. Empty: no limit was found.
    #[serde(default)]
    pub uses: Vec<UseCase>,
    #[serde(default)]
    pub caps_verified_at: Option<i64>,
    #[serde(default)]
    pub last_seen_at: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_about_training_is_not_a_promise() {
        let silent = Privacy::default();
        let promises = Privacy { trains_on_data: Some(false), ..Default::default() };
        let keeps_nothing = Privacy { trains_on_data: Some(false), keeps_data: Some(false), ..Default::default() };
        assert!(Sensitivity::Normal.judge(&silent, false).is_none());
        assert!(Sensitivity::NoTraining.judge(&silent, false).is_some());
        assert!(Sensitivity::NoTraining.judge(&promises, false).is_none());
        assert!(Sensitivity::Private.judge(&promises, false).is_some());
        assert!(Sensitivity::Private.judge(&keeps_nothing, false).is_none());
        assert!(Sensitivity::Home.judge(&keeps_nothing, false).is_some(), "a promise is not enough");
        assert!(
            Sensitivity::Home.judge(&silent, true).is_none() && Sensitivity::Private.judge(&silent, true).is_none()
        );
    }
}
