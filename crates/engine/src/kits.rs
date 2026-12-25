//! Which tools go along with a request, and the roles agents can have.

use crate::results::{READ_ON, has_long};
use crate::texts::user_file;
use crate::toolbox::Offer;
use domain::task::{Complexity, Mode, TaskKind};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;
use tools::{Access, Category, SideEffect};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kit {
    pub id: String,
    pub about: String,
    pub tools: Vec<String>,
    /// Offered wherever there is a project.
    pub project: bool,
    pub words: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Role {
    pub id: String,
    pub title: String,
    pub kind: TaskKind,
    #[serde(default)]
    pub hard: Complexity,
    #[serde(default)]
    pub kits: Vec<String>,
    #[serde(default)]
    pub writes: bool,
    pub duty: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct KitFile {
    kit: Vec<Kit>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct RoleFile {
    role: Vec<Role>,
}

#[derive(Debug, Clone)]
pub struct Kits {
    pub kits: Vec<Kit>,
    pub roles: Vec<Role>,
}

impl Default for Kits {
    fn default() -> Self {
        Self::load(None).0
    }
}

/// The groups and roles the app comes with.
pub const OWN_KITS: &str = include_str!("../../../config/kits.toml");
pub const OWN_ROLES: &str = include_str!("../../../config/roles.toml");

/// The tool with which a model asks for another group.
pub const MORE: &str = "more_tools";

impl Kits {
    pub fn load(folder: Option<&Path>) -> (Self, Vec<String>) {
        let mut kits = toml::from_str::<KitFile>(OWN_KITS).unwrap_or_default().kit;
        let mut roles = toml::from_str::<RoleFile>(OWN_ROLES).unwrap_or_default().role;
        let (more, a) = user_file::<KitFile>(folder, "kits.toml");
        for kit in more.unwrap_or_default().kit {
            kits.retain(|k| k.id != kit.id);
            kits.push(kit);
        }
        let (more, b) = user_file::<RoleFile>(folder, "roles.toml");
        for role in more.unwrap_or_default().role {
            roles.retain(|r| r.id != role.id);
            roles.push(role);
        }
        (Self { kits, roles }, a.into_iter().chain(b).collect())
    }

    pub fn role(&self, id: &str) -> Option<&Role> {
        self.roles.iter().find(|r| r.id == id)
    }

    /// The tools of some groups by name.
    pub fn tools(&self, ids: &[String]) -> Vec<String> {
        self.kits.iter().filter(|k| ids.contains(&k.id)).flat_map(|k| k.tools.clone()).collect()
    }

    /// The group a tool belongs to. Tools of an MCP server form a group with the server's name.
    fn group(&self, offer: &Offer) -> Option<String> {
        if offer.category == Category::Mcp {
            return Some(offer.source.clone());
        }
        self.kits.iter().find(|k| k.tools.contains(&offer.name)).map(|k| k.id.clone())
    }

    /// `opened`: groups the model has asked for in this conversation.
    pub fn choose(&self, offers: Vec<Offer>, text: &str, mode: Mode, opened: &BTreeSet<String>) -> Vec<Offer> {
        let lower = text.to_lowercase();
        let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let said = |word: &str| {
            if word.contains(' ') { lower.contains(word) } else { words.contains(&word) }
        };
        // "12 * 7" is a sum in every language.
        let sum = lower.contains(|c: char| c.is_ascii_digit()) && lower.contains(['+', '*', '×', '÷', '%', '=']);
        let mut open = opened.clone();
        for kit in &self.kits {
            if kit.words.iter().any(|w| said(w))
                || (kit.project && mode != Mode::Instant)
                || (kit.id == "helpers" && sum)
            {
                open.insert(kit.id.clone());
            }
        }
        if mode == Mode::Coding {
            open.insert("git".into());
        }
        let mut chosen = Vec::new();
        let mut closed: Vec<(String, String)> = Vec::new();
        for offer in &offers {
            let Some(group) = self.group(offer) else {
                chosen.push(offer.clone());
                continue;
            };
            // A tool can be in more than one group.
            let on = open.contains(&group)
                || self.kits.iter().any(|k| open.contains(&k.id) && k.tools.contains(&offer.name))
                || said(&group.to_lowercase());
            if on {
                chosen.push(offer.clone());
            } else if !closed.iter().any(|(id, _)| *id == group) {
                let about = match self.kits.iter().find(|k| k.id == group && offer.category != Category::Mcp) {
                    Some(kit) => kit.about.clone(),
                    None => {
                        // Only names: what a server writes about its tools is not said to a model that did not ask.
                        let own = offers.iter().filter(|o| o.source == group).map(|o| o.name.as_str());
                        let names: Vec<&str> = own.map(|n| n.split_once("__").map_or(n, |(_, t)| t)).take(8).collect();
                        format!("tools of the server {group}, such as {}", names.join(", "))
                    }
                };
                closed.push((group, about));
            }
        }
        if !has_long(&chosen) {
            chosen.retain(|o| o.name != READ_ON);
        }
        if !closed.is_empty() && mode != Mode::Instant {
            chosen.push(more(&closed));
        }
        chosen
    }
}

fn more(closed: &[(String, String)]) -> Offer {
    let list: Vec<String> = closed.iter().map(|(id, about)| format!("{id}: {about}")).collect();
    let ids: Vec<&String> = closed.iter().map(|(id, _)| id).collect();
    Offer {
        name: MORE.into(),
        title: "Get more tools".into(),
        description: format!("Gives you another group of tools. Groups: {}.", list.join("; ")),
        category: Category::Utilities,
        access: Access::Free,
        side_effect: SideEffect::None,
        timeout_ms: 1_000,
        idempotent: true,
        needs_project: false,
        returns: "The names of the new tools.".into(),
        source: "built in".into(),
        input: json!({ "type": "object", "properties": { "group": { "type": "string", "enum": ids, "description": "The group you need." } },
            "required": ["group"], "additionalProperties": false }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Offer> {
        tools::specs().iter().map(Offer::from).collect()
    }
    fn names(text: &str, mode: Mode, opened: &[&str]) -> Vec<String> {
        let opened = opened.iter().map(|o| o.to_string()).collect();
        Kits::default().choose(all(), text, mode, &opened).into_iter().map(|o| o.name).collect()
    }

    #[test]
    fn every_tool_is_in_a_group_and_every_role_can_be_used() {
        let kits = Kits::default();
        for s in tools::specs() {
            assert!(kits.kits.iter().any(|k| k.tools.iter().any(|t| t == s.name)), "{}", s.name);
        }
        assert!(kits.roles.len() >= 12);
        for r in &kits.roles {
            assert!(!kits.tools(&r.kits).is_empty() && r.duty.len() > 30, "{}", r.id);
            assert_eq!(r.writes, r.kits.contains(&"change".to_string()), "{}", r.id);
        }
    }

    #[test]
    fn only_what_fits_goes_along() {
        let has = |list: &[String], name: &str| list.iter().any(|n| n == name);
        let plain = names("Rename the title in index.html", Mode::Smart, &[]);
        assert!(
            has(&plain, "apply_patch")
                && has(&plain, MORE)
                && !has(&plain, "git_log")
                && !has(&plain, "inspect_schema")
        );
        assert!(has(&names("Show me the last commits", Mode::Smart, &[]), "git_log"));
        assert!(has(&names("Rename it", Mode::Smart, &["database"]), "inspect_schema"));
        assert!(has(&names("wie viel ist 17 * 23?", Mode::Instant, &[]), "calculator"));
        assert!(names("Tell me a joke", Mode::Instant, &[]).is_empty());
    }

    #[test]
    fn a_users_own_role_replaces_the_one_with_the_same_name() {
        let folder = std::env::temp_dir().join(domain::ids::new_id("savkits"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("roles.toml"),
            "[[role]]\nid = \"coder\"\ntitle = \"Mine\"\nkind = \"coding\"\nduty = \"Code\"\n",
        )
        .unwrap();
        std::fs::write(folder.join("kits.toml"), "[[kit]]\nid = 5").unwrap();
        let (kits, problems) = Kits::load(Some(&folder));
        assert_eq!((kits.role("coder").unwrap().title.as_str(), problems.len()), ("Mine", 1));
        assert_eq!(kits.roles.len(), Kits::default().roles.len());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
