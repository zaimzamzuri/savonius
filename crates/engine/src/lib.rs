//! What the workbench does: keeps allowances, knows the routes, picks one, sends the request, runs tools and agents.

pub mod admin;
#[cfg(test)]
mod admin_tests;
pub mod agent;
pub mod approvals;
pub mod away;
#[cfg(test)]
mod away_tests;
pub mod backup;
pub mod bench;
pub mod brain;
pub mod card;
pub mod chats;
pub mod classify;
pub mod context;
pub mod crew;
pub mod desk;
pub mod errands;
#[cfg(test)]
mod errands_tests;
pub mod export;
pub mod films;
mod foreign;
mod form;
pub mod gateway;
pub mod grade;
pub mod halfway;
pub mod helpers;
pub mod hub;
pub mod kits;
pub mod library;
pub mod live;
pub mod local_models;
pub mod media;
pub mod merge;
pub mod modes;
pub mod paste;
pub mod pcs;
pub mod planned;
pub mod priors;
pub mod projects;
pub mod quota;
pub mod registry;
pub mod results;
pub mod router;
pub mod runs;
pub mod search;
pub mod servers;
#[cfg(test)]
mod servers_tests;
pub mod settings;
pub mod shelf;
pub mod skills;
pub mod suite;
pub mod tasks;
#[cfg(test)]
mod testkit;
pub mod texts;
pub mod tidy;
pub mod toolbox;
pub mod usage;
pub mod warm;
pub mod websites;
