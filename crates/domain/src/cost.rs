//! The zero-cost contract. A route may be used only when every question below has a proven answer.
//! Anything unknown means no. A model name that contains "free" proves nothing.

use crate::clock::{DAY, HOUR};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CostClass {
    /// The model runs on a computer of the user, so there is nobody who could send a bill.
    OwnComputer,
    RecurringFree,
    TopupUnlockedFree,
    VerificationUnlockedFree,
    RecurringFreeCredit,
    TemporaryFreePromotion,
    ResearchOnly,
    TrialCredit,
    Paid,
    #[default]
    Unknown,
}

impl CostClass {
    pub fn label(self) -> &'static str {
        match self {
            Self::OwnComputer => "Runs on your own computer",
            Self::RecurringFree => "Free, renews",
            Self::TopupUnlockedFree => "Free after a one-time top-up",
            Self::VerificationUnlockedFree => "Free after a verification",
            Self::RecurringFreeCredit => "Free credit that renews",
            Self::TemporaryFreePromotion => "Free for a limited time",
            Self::ResearchOnly => "Free for research and development only",
            Self::TrialCredit => "Trial, does not renew",
            Self::Paid => "Costs money",
            Self::Unknown => "Price not known",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceSource {
    /// Read from the provider's own model list, just now or a while ago.
    Catalogue,
    /// Read from the provider's documentation and written into its profile.
    Documentation,
    User,
    #[default]
    None,
}

/// What the provider says a model costs under the plan in use.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PriceCard {
    /// US dollars. "input" and "output" are per million tokens; other keys are what else can be charged.
    pub prices: BTreeMap<String, f64>,
    /// The provider's own "this one is free" mark, where it has one.
    pub free_flag: Option<bool>,
    pub source: PriceSource,
    pub source_url: Option<String>,
    pub verified_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PriceVerdict {
    Free,
    Costs(String),
    Unknown,
}

impl PriceCard {
    pub fn zero(source: PriceSource, verified_at: i64) -> Self {
        let prices = [("input".to_string(), 0.0), ("output".to_string(), 0.0)].into();
        Self { prices, source, verified_at: Some(verified_at), ..Default::default() }
    }

    pub fn verdict(&self) -> PriceVerdict {
        if let Some((what, usd)) = self.prices.iter().find(|(_, usd)| !usd.is_finite() || **usd != 0.0) {
            // Also when the free mark is set: two facts that disagree are not proof.
            return PriceVerdict::Costs(format!("{what} costs ${usd}"));
        }
        if self.free_flag == Some(false) {
            return PriceVerdict::Costs("the provider does not mark it as free".into());
        }
        let both = self.prices.contains_key("input") && self.prices.contains_key("output");
        if both || self.free_flag == Some(true) { PriceVerdict::Free } else { PriceVerdict::Unknown }
    }
}

/// What the provider does with a request once the free allowance is used up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Overage {
    /// It answers with an error. Money on the account is not touched.
    Stops,
    /// It goes on with paid use unless this account setting is off.
    Setting { setting: String },
    /// It takes the money from the account.
    Charges,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UseCase {
    #[default]
    Personal,
    Commercial,
    Research,
}

/// What is known about the user's own account.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountFacts {
    /// Is there money or a card on it? None: nobody said.
    pub funded: Option<bool>,
    /// Account settings the user has switched off, by the names used in `Overage::Setting`.
    pub settings_off: Vec<String>,
    /// The plan in force, as named in the provider's profile.
    pub tier: String,
    /// A reply contradicted what is known here about money. Nothing there is used until the user has looked at it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alarm: Option<String>,
}

/// What the user allows. Strict is the default and the automatic choice of a route never leaves it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CostPolicy {
    pub strict_free: bool,
    pub classes: Vec<CostClass>,
    pub use_case: UseCase,
    /// How old a price from a live model list may be.
    pub catalogue_max_hours: u32,
    /// How old a price from documentation may be on an account that has money on it.
    pub documentation_max_days: u32,
}

impl Default for CostPolicy {
    fn default() -> Self {
        Self {
            strict_free: true,
            classes: vec![
                CostClass::RecurringFree,
                CostClass::TopupUnlockedFree,
                CostClass::VerificationUnlockedFree,
                CostClass::RecurringFreeCredit,
                CostClass::TemporaryFreePromotion,
            ],
            use_case: UseCase::Personal,
            catalogue_max_hours: 48,
            documentation_max_days: 45,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockCode {
    ClassNotAllowed,
    CostsMoney,
    PriceUnknown,
    PriceTooOld,
    PromotionEnded,
    PromotionEndUnknown,
    OveragePossible,
    UseNotAllowed,
    Suspended,
    BillableExtra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub code: BlockCode,
    pub message: String,
}

pub struct CostCase<'a> {
    pub class: CostClass,
    pub price: &'a PriceCard,
    pub overage: &'a Overage,
    /// End of a promotion, if the class is one.
    pub promotion_ends_at: Option<i64>,
    pub account: &'a AccountFacts,
    /// Set when this app has seen the provider charge for the route.
    pub suspended: Option<&'a str>,
    /// Extras in the request that the provider bills on their own (hosted search and the like).
    pub billable_extras: &'a [String],
}

/// Who chose the route. Only a person's own choice can ever leave strict mode, and only when strict mode is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chooser {
    Router,
    Person,
}

/// Every reason why this route may not be used. An empty list means it is proven free for this request.
pub fn judge(case: &CostCase, policy: &CostPolicy, chooser: Chooser, now: i64) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut block = |code, message: String| out.push(Block { code, message });

    if let Some(why) = case.suspended {
        block(BlockCode::Suspended, format!("Paused: {why}"));
    }
    if case.class == CostClass::ResearchOnly && policy.use_case != UseCase::Research {
        block(BlockCode::UseNotAllowed, "The provider allows this for research and development only.".into());
    }
    // An account without money or a card cannot be charged, whatever the price list says.
    let cannot_pay = case.account.funded == Some(false) || case.class == CostClass::OwnComputer;
    match case.price.verdict() {
        PriceVerdict::Costs(why) => block(BlockCode::CostsMoney, format!("Not free: {why}.")),
        PriceVerdict::Unknown if !cannot_pay => {
            block(BlockCode::PriceUnknown, "Nobody has confirmed that this is free.".into())
        }
        _ => {}
    }
    match case.class {
        CostClass::Paid | CostClass::Unknown => block(BlockCode::ClassNotAllowed, format!("{}.", case.class.label())),
        CostClass::OwnComputer => {}
        class if class != CostClass::ResearchOnly && !policy.classes.contains(&class) => {
            block(BlockCode::ClassNotAllowed, format!("\"{}\" is switched off in Settings.", class.label()))
        }
        CostClass::TemporaryFreePromotion => match case.promotion_ends_at {
            None => block(BlockCode::PromotionEndUnknown, "The end of the promotion is not known.".into()),
            Some(end) if end <= now => block(BlockCode::PromotionEnded, "The promotion has ended.".into()),
            _ => {}
        },
        _ => {}
    }
    if !cannot_pay {
        let max_age = match case.price.source {
            PriceSource::Catalogue => policy.catalogue_max_hours as i64 * HOUR,
            _ => policy.documentation_max_days as i64 * DAY,
        };
        // A date in the future is as useless as an old one.
        let fresh = case.price.verified_at.is_some_and(|t| t <= now + HOUR && now - t <= max_age);
        if !fresh && case.price.verdict() == PriceVerdict::Free {
            block(BlockCode::PriceTooOld, "The price was last checked too long ago.".into());
        }
        match case.overage {
            Overage::Stops => {}
            Overage::Setting { setting } if case.account.settings_off.contains(setting) => {}
            Overage::Setting { setting } => block(
                BlockCode::OveragePossible,
                format!("Switch off \"{setting}\" in your account there, then confirm it here."),
            ),
            Overage::Charges => block(
                BlockCode::OveragePossible,
                "The provider takes money from the account when the free part is used up.".into(),
            ),
            Overage::Unknown => block(
                BlockCode::OveragePossible,
                "It is not known whether the provider charges the account when the free part is used up.".into(),
            ),
        }
    }
    if !case.billable_extras.is_empty() {
        block(BlockCode::BillableExtra, format!("The provider bills for: {}.", case.billable_extras.join(", ")));
    }

    if !policy.strict_free && chooser == Chooser::Person {
        // The user switched strict mode off and picked this route by hand. What the provider forbids stays forbidden.
        out.retain(|b| matches!(b.code, BlockCode::Suspended | BlockCode::UseNotAllowed));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    struct Case {
        class: CostClass,
        price: PriceCard,
        overage: Overage,
        ends: Option<i64>,
        account: AccountFacts,
        suspended: Option<&'static str>,
        extras: Vec<String>,
    }

    fn good() -> Case {
        Case {
            class: CostClass::TopupUnlockedFree,
            price: PriceCard::zero(PriceSource::Catalogue, NOW - HOUR),
            overage: Overage::Stops,
            ends: None,
            account: AccountFacts { funded: Some(true), ..Default::default() },
            suspended: None,
            extras: vec![],
        }
    }

    fn codes(case: &Case, policy: &CostPolicy, chooser: Chooser) -> Vec<BlockCode> {
        let c = CostCase {
            class: case.class,
            price: &case.price,
            overage: &case.overage,
            promotion_ends_at: case.ends,
            account: &case.account,
            suspended: case.suspended,
            billable_extras: &case.extras,
        };
        judge(&c, policy, chooser, NOW).into_iter().map(|b| b.code).collect()
    }
    fn strict(case: &Case) -> Vec<BlockCode> {
        codes(case, &CostPolicy::default(), Chooser::Router)
    }

    #[test]
    fn a_proven_free_route_passes() {
        assert!(strict(&good()).is_empty());
    }

    #[test]
    fn a_model_on_the_users_own_computer_needs_no_date_and_no_permission() {
        let mut case = good();
        case.class = CostClass::OwnComputer;
        case.price = PriceCard::zero(PriceSource::User, NOW - 400 * DAY);
        case.overage = Overage::Unknown;
        case.account = AccountFacts::default();
        let none = CostPolicy { classes: vec![], ..Default::default() };
        assert!(codes(&case, &none, Chooser::Router).is_empty());
        case.price.prices.insert("input".into(), 0.5);
        assert_eq!(strict(&case), [BlockCode::CostsMoney], "a price that somebody names still counts");
    }

    #[test]
    fn unknown_and_paid_prices_are_refused() {
        let mut case = good();
        case.price = PriceCard { verified_at: Some(NOW), ..Default::default() };
        assert_eq!(strict(&case), [BlockCode::PriceUnknown]);
        case.price = PriceCard::zero(PriceSource::Catalogue, NOW);
        case.price.prices.insert("request".into(), 0.001);
        assert_eq!(strict(&case), [BlockCode::CostsMoney]);
        case.price.free_flag = Some(true);
        assert_eq!(strict(&case), [BlockCode::CostsMoney], "a free mark next to a price is not proof");
        case.price = PriceCard { free_flag: Some(false), verified_at: Some(NOW), ..Default::default() };
        assert_eq!(strict(&case), [BlockCode::CostsMoney]);
        case.price = PriceCard {
            prices: [("input".to_string(), f64::NAN)].into(),
            verified_at: Some(NOW),
            ..Default::default()
        };
        assert_eq!(strict(&case), [BlockCode::CostsMoney]);
    }

    #[test]
    fn half_a_price_list_is_unknown() {
        let mut case = good();
        case.price.prices.remove("output");
        assert_eq!(strict(&case), [BlockCode::PriceUnknown]);
    }

    #[test]
    fn old_prices_stop_counting() {
        let mut case = good();
        case.price.verified_at = Some(NOW - 49 * HOUR);
        assert_eq!(strict(&case), [BlockCode::PriceTooOld]);
        case.price.source = PriceSource::Documentation;
        assert!(strict(&case).is_empty());
        case.price.verified_at = Some(NOW - 46 * DAY);
        assert_eq!(strict(&case), [BlockCode::PriceTooOld]);
        case.price.verified_at = None;
        assert_eq!(strict(&case), [BlockCode::PriceTooOld]);
        case.price.verified_at = Some(NOW + 10 * DAY);
        assert_eq!(strict(&case), [BlockCode::PriceTooOld], "a date in the future proves nothing");
    }

    #[test]
    fn an_account_that_can_be_charged_needs_a_hard_stop() {
        let mut case = good();
        for overage in [Overage::Unknown, Overage::Charges, Overage::Setting { setting: "Keep going".into() }] {
            case.overage = overage;
            case.account = AccountFacts { funded: Some(true), ..Default::default() };
            assert_eq!(strict(&case), [BlockCode::OveragePossible]);
            case.account.funded = None;
            assert_eq!(
                strict(&case),
                [BlockCode::OveragePossible],
                "not knowing whether there is money counts as money"
            );
            case.account.funded = Some(false);
            assert!(strict(&case).is_empty(), "nothing can be charged");
        }
        case.account =
            AccountFacts { funded: Some(true), settings_off: vec!["Keep going".into()], ..Default::default() };
        assert!(strict(&case).is_empty());
    }

    #[test]
    fn a_known_price_is_refused_even_without_money_on_the_account() {
        let mut case = good();
        case.account.funded = Some(false);
        case.price.prices.insert("input".into(), 0.5);
        assert_eq!(strict(&case), [BlockCode::CostsMoney]);
    }

    #[test]
    fn promotions_need_an_end_date_that_has_not_passed() {
        let mut case = good();
        case.class = CostClass::TemporaryFreePromotion;
        assert_eq!(strict(&case), [BlockCode::PromotionEndUnknown]);
        case.ends = Some(NOW);
        assert_eq!(strict(&case), [BlockCode::PromotionEnded]);
        case.ends = Some(NOW + 1);
        assert!(strict(&case).is_empty());
    }

    #[test]
    fn trials_and_research_access_are_off_until_the_user_says_so() {
        let mut case = good();
        case.class = CostClass::TrialCredit;
        assert_eq!(strict(&case), [BlockCode::ClassNotAllowed]);
        case.class = CostClass::ResearchOnly;
        assert_eq!(strict(&case), [BlockCode::UseNotAllowed]);
        let research = CostPolicy { use_case: UseCase::Research, ..Default::default() };
        assert!(codes(&case, &research, Chooser::Router).is_empty());
        case.class = CostClass::Unknown;
        assert_eq!(strict(&case), [BlockCode::ClassNotAllowed]);
    }

    #[test]
    fn hosted_extras_that_cost_money_are_refused() {
        let mut case = good();
        case.extras = vec!["web search".into()];
        assert_eq!(strict(&case), [BlockCode::BillableExtra]);
    }

    #[test]
    fn switching_strict_mode_off_only_frees_a_persons_own_choice() {
        let relaxed = CostPolicy { strict_free: false, ..Default::default() };
        let mut case = good();
        case.class = CostClass::Paid;
        case.price.prices.insert("input".into(), 1.0);
        assert!(!codes(&case, &relaxed, Chooser::Router).is_empty(), "the router never spends money");
        assert!(codes(&case, &relaxed, Chooser::Person).is_empty());
        assert!(!codes(&case, &CostPolicy::default(), Chooser::Person).is_empty());
        case.suspended = Some("a charge was seen");
        assert_eq!(codes(&case, &relaxed, Chooser::Person), [BlockCode::Suspended]);
    }
}
