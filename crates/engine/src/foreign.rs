//! A backup that this app did not make here: the one from the old computer, or one that somebody sent.
//!
//! A backup is a whole state. Besides the chats it says what was allowed, which programs run for tools, and where keys go,
//! and a file can be prepared so that all of this turns against the user. So chats, notes, projects and texts come in as
//! they are. What gives power over this computer or over an account has to be allowed here once more.

use crate::planned::Ways;
use crate::projects::ProjectSettings;
use crate::registry::{PRACTICE, THIS_PC};
use crate::servers::Config;
use crate::settings::{Agents, Away, Data, Settings, Skills, Tools};
use crate::skills::{FOLDER, SHEET, folders};
use domain::cost::AccountFacts;
use domain::ids::{is_plain, new_id};
use domain::task::{RunStatus, TaskStatus};
use domain::when::When;
use providers::Profile;
use providers::profile::{built_in, is_own_pc};
use serde_json::{Value, json};
use std::path::Path;
use store::{Db, Error, Result, Transaction, optional, params};

/// Takes all of that out of a database that nobody has open yet, and out of the files that came with it.
/// `today`: the settings that hold here now. Returns in words what the user finds missing.
pub fn tame(db: &Db, files: &Path, today: &Settings, at: i64) -> Result<Vec<String>> {
    if !db.has_only_our_parts()? {
        return Err(Error::other("It has parts in it that the app never makes."));
    }
    let (strangers, changed) = providers_of(files)?;
    let place = files.join(FOLDER);
    let skills: Vec<String> =
        folders(&place, false).into_iter().filter(|n| place.join(n).join(SHEET).is_file()).collect();
    let mut out = Vec::new();
    db.write(|tx| {
        // An index can say something else than its table, and then every question gets the answer that suits the file. So
        // all of them are made again before anything is looked at.
        tx.execute_batch("REINDEX")?;
        for table in ["messages", "memories", "document_chunks"] {
            tx.execute(&format!("INSERT INTO {table}_fts({table}_fts) VALUES ('rebuild')"), [])?;
        }
        // Whoever could reach the app there cannot reach it here.
        let bots = tx.execute("DELETE FROM bots", [])?;
        let devices = tx.execute("DELETE FROM devices", [])?;
        let pcs = tx.execute("DELETE FROM pcs", [])?;
        tx.execute_batch("DELETE FROM bot_letters; DELETE FROM bot_answers; DELETE FROM bot_chats;")?;
        // Rows that belong together get new names one after the other.
        tx.pragma_update(None, "defer_foreign_keys", true)?;
        names(tx)?;
        let skills = settings(tx, today, skills, at)?;
        let jobs = planned(tx, at)?;
        let mut say = |n: usize, one: &str, more: &str| match n {
            0 => {}
            1 => out.push(one.to_string()),
            n => out.push(more.replace("{n}", &n.to_string())),
        };
        let keys = accounts(tx, &strangers, at)?;
        say(keys, "One account needs its key again.", "{n} accounts need their keys again.");
        let list = strangers.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
        say(
            strangers.len(),
            &format!("A provider that does not come with the app is switched off: {list}. Look at its address before you switch it on."),
            &format!("Providers that do not come with the app are switched off: {list}. Look at their addresses before you switch them on."),
        );
        let list = changed.join(", ");
        let kept = format!("Changed limits and addresses of these providers were left out: {list}.");
        say(changed.len(), &kept, &kept);
        say(
            projects(tx)?,
            "One project waits until you choose its folder. It asks before it changes files, and its own commands and variables are gone.",
            "{n} projects wait until you choose their folders. They ask before they change files, and their own commands and variables are gone.",
        );
        say(
            jobs,
            "One planned job is switched off until you have looked at it.",
            "{n} planned jobs are switched off until you have looked at them.",
        );
        say(
            skills,
            "One skill is switched off until you have looked at it.",
            "{n} skills are switched off until you have looked at them.",
        );
        let of_projects = tx.execute("DELETE FROM project_skills", [])?;
        say(
            of_projects,
            "One skill in a project waits for your yes again.",
            "{n} skills in projects wait for your yes again.",
        );
        say(servers(tx)?, "One tool server waits for your yes.", "{n} tool servers wait for your yes.");
        let rules = tx.execute("DELETE FROM permissions WHERE decision NOT IN ('ask', 'deny')", [])?;
        say(rules, "One thing you had allowed is asked about again.", "{n} things you had allowed are asked about again.");
        let keys = tx.execute("DELETE FROM api_keys WHERE revoked_at IS NULL", [])?;
        tx.execute("DELETE FROM api_keys", [])?;
        say(keys, "A key for another program no longer works.", "{n} keys for other programs no longer work.");
        say(bots, "A bot was left out. Connect it here if you want to use it.", "{n} bots were left out. Connect them here if you want to use them.");
        say(devices, "One device has to sign in again.", "{n} devices have to sign in again.");
        say(pcs, "One of your other PCs has to be paired again.", "{n} of your other PCs have to be paired again.");
        say(work(tx, at)?, "One unfinished job was ended.", "{n} unfinished jobs were ended.");
        // Files here may be others, and so may the model that turns notes into numbers. Both are made again when needed.
        tx.execute_batch("DELETE FROM documents; DELETE FROM meanings; DELETE FROM chunk_meanings;")?;
        Ok(())
    })?;
    out.push(
        "Costs, web addresses, the browser for agents, the door for other programs and the backups are set as they were here."
            .into(),
    );
    db.audit(at, "backup_from_elsewhere", &json!({ "left_out": out }))?;
    Ok(out)
}

/// Folders are named after these.
fn names(tx: &Transaction) -> Result<()> {
    for table in ["runs", "artifacts"] {
        let mut s = tx.prepare(&format!("SELECT id FROM {table}"))?;
        let mut rows = s.query([])?;
        while let Some(row) = rows.next()? {
            if !is_plain(&row.get::<_, String>(0)?) {
                return Err(Error::other("It has names in it that the app never gives out."));
            }
        }
    }
    Ok(())
}

/// How the app looks and works comes along. What it may do does not. `skills`: those that lie in the file.
fn mix(mut then: Settings, today: &Settings, skills: Vec<String>) -> Settings {
    let mut off = std::mem::take(&mut then.tools.off);
    off.extend(today.tools.off.iter().cloned());
    off.sort();
    off.dedup();
    Settings {
        routing: then.routing,
        network: then.network,
        context: then.context,
        bench: then.bench,
        look: then.look,
        agents: Agents {
            approve_plan: then.agents.approve_plan || today.agents.approve_plan,
            copies: then.agents.copies || today.agents.copies,
            ..then.agents
        },
        // Where agents may go, and which program is started for that, is decided here.
        tools: Tools {
            off,
            command_seconds: then.tools.command_seconds,
            output_kb: then.tools.output_kb,
            ..today.tools.clone()
        },
        // How long the log and the backups of this computer are kept is decided here.
        data: Data {
            practice: then.data.practice,
            keep_chat_days: then.data.keep_chat_days,
            keep_run_days: then.data.keep_run_days,
            instructions: then.data.instructions,
            ..today.data.clone()
        },
        // They tell models what to do, and the user has not read them here.
        skills: Skills { off: skills, ..then.skills },
        // A project in the file can have the name of one here, and nobody said that a messenger may read that one.
        away: Away { projects: vec![], ..today.away.clone() },
        pcs: today.pcs.clone(),
        // All others stay as they are here, and so does whatever is added to the settings one day.
        ..today.clone()
    }
}

/// Returns how many of the skills were switched on there.
fn settings(tx: &Transaction, today: &Settings, skills: Vec<String>, at: i64) -> Result<usize> {
    let text: Option<String> =
        optional(tx.query_row("SELECT value_json FROM settings WHERE key = 'settings'", [], |r| r.get(0)))?;
    let then = text.and_then(|t| serde_json::from_str(&t).ok()).filter(|s: &Settings| s.check().is_ok());
    let then = then.unwrap_or_default();
    let on = skills.iter().filter(|s| !then.skills.off.contains(s)).count();
    let now = mix(then, today, skills);
    tx.execute("DELETE FROM settings", [])?;
    let mut put = tx.prepare("INSERT INTO settings(key, value_json, updated_at) VALUES (?1, ?2, ?3)")?;
    put.execute(params!["settings", serde_json::to_string(&now)?, at])?;
    // From here on this is data of its own, and nothing that was made before belongs to it.
    put.execute(params!["born", serde_json::to_string(&new_id("data"))?, at])?;
    Ok(on)
}

/// Every account gets a new name. Its key is kept under that name in the credential manager, so no name in a file can
/// reach a key that is already there. What was said about its money is asked again, and the models are read again.
fn accounts(tx: &Transaction, strangers: &[Profile], at: i64) -> Result<usize> {
    tx.execute("DELETE FROM provider_accounts WHERE id = ?1", [PRACTICE])?;
    tx.execute_batch(
        "DELETE FROM model_routes; DELETE FROM quota_buckets; CREATE TEMP TABLE moved(old TEXT PRIMARY KEY, new TEXT NOT NULL);
         DELETE FROM local_models; DELETE FROM local_downloads;",
    )?;
    // The models on the computer it comes from are not here, and neither are those on others that helped it. The app looks
    // into the folder of this one when it starts.
    for table in ["provider_accounts", "providers"] {
        tx.execute(&format!("DELETE FROM {table} WHERE id = ?1 OR id GLOB 'pc_*'"), [THIS_PC])?;
    }
    let all: Vec<(String, String, bool)> = {
        let mut s = tx.prepare("SELECT id, facts_json, credential_ref IS NOT NULL FROM provider_accounts")?;
        s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<std::result::Result<_, _>>()?
    };
    for (old, facts, has_key) in &all {
        let new = new_id("acc");
        let old_facts: AccountFacts = serde_json::from_str(facts).unwrap_or_default();
        let alarm =
            "This provider once asked for money on this account. Say which plan the account has now, under Change.";
        let facts =
            AccountFacts { tier: old_facts.tier, alarm: old_facts.alarm.map(|_| alarm.into()), ..Default::default() };
        tx.execute(
            "UPDATE provider_accounts SET id = ?2, credential_ref = ?3, facts_json = ?4, status = 'UNVERIFIED', status_note = NULL, last_verified_at = NULL WHERE id = ?1",
            params![old, new, has_key.then_some(&new), serde_json::to_string(&facts)?],
        )?;
        tx.execute("INSERT INTO moved(old, new) VALUES (?1, ?2)", [old, &new])?;
    }
    // A route is called "<account>:<model>". Chats keep the model that was chosen for them.
    for table in ["conversations", "messages", "model_requests", "benchmark_results", "planned_jobs"] {
        tx.execute(
            &format!(
                "UPDATE {table} SET route_id = (SELECT new FROM moved WHERE old = substr({table}.route_id, 1, instr({table}.route_id, ':') - 1)) || substr(route_id, instr(route_id, ':'))
                 WHERE substr(route_id, 1, instr(route_id, ':') - 1) IN (SELECT old FROM moved)"
            ),
            [],
        )?;
    }
    tx.execute(
        "UPDATE model_requests SET account_id = (SELECT new FROM moved WHERE old = model_requests.account_id) WHERE account_id IN (SELECT old FROM moved)",
        [],
    )?;
    tx.execute(
        "UPDATE planned_jobs SET when_json = json_set(when_json, '$.account', (SELECT new FROM moved WHERE old = json_extract(planned_jobs.when_json, '$.account')))
         WHERE json_extract(when_json, '$.account') IN (SELECT old FROM moved)",
        [],
    )?;
    tx.execute_batch("DROP TABLE moved")?;
    // One that needs no key would otherwise be asked at once, and could read everything it is asked.
    let ours: Vec<String> = built_in().into_iter().map(|p| p.id).chain([PRACTICE, THIS_PC].map(String::from)).collect();
    let ids: Vec<String> = {
        let mut s = tx.prepare("SELECT id FROM providers")?;
        s.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?
    };
    for id in ids.iter().chain(strangers.iter().map(|p| &p.id)).filter(|id| !ours.contains(id)) {
        tx.execute(
            "INSERT INTO providers(id, name, protocol, base_url, enabled, profile_json, created_at, updated_at) VALUES (?1, ?1, '', '', 0, '{}', ?2, ?2)
             ON CONFLICT(id) DO UPDATE SET enabled = 0",
            params![id, at],
        )?;
    }
    Ok(all.iter().filter(|a| a.2).count())
}

/// In every project models may read without a question, and the file can name any folder. On another computer in the
/// network a mere look at it would already sign the user in there. So nothing of it is opened before the user says where
/// the folder is.
fn projects(tx: &Transaction) -> Result<usize> {
    let all: Vec<[String; 3]> = {
        let mut s = tx.prepare("SELECT id, permission_mode, settings_json FROM projects")?;
        s.query_map([], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]))?.collect::<std::result::Result<_, _>>()?
    };
    for [id, mode, settings] in &all {
        let old: ProjectSettings = serde_json::from_str(settings).unwrap_or_default();
        let new = ProjectSettings { commands: Default::default(), env: vec![], ..old };
        let less = if mode == "READ_ONLY" { "READ_ONLY" } else { "ASK_BEFORE_WRITE" };
        tx.execute(
            "UPDATE projects SET confirmed = 0, permission_mode = ?2, settings_json = ?3 WHERE id = ?1",
            params![id, less, serde_json::to_string(&new)?],
        )?;
    }
    Ok(all.len())
}

/// Nothing of the file starts here by itself. What a job saw elsewhere says nothing about the files and allowances here.
fn planned(tx: &Transaction, at: i64) -> Result<usize> {
    let all: Vec<[String; 3]> = {
        let mut s = tx.prepare("SELECT id, when_json, ways_json FROM planned_jobs")?;
        s.query_map([], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]))?.collect::<std::result::Result<_, _>>()?
    };
    for [id, when, ways] in all {
        let good = serde_json::from_str::<When>(&when).is_ok_and(|w| w.check().is_ok());
        if !good || serde_json::from_str::<Ways>(&ways).is_err() {
            tx.execute("DELETE FROM planned_jobs WHERE id = ?1", [id])?;
        }
    }
    tx.execute("UPDATE planned_jobs SET since = ?1, seen_json = 'null'", [at])?;
    Ok(tx.execute("UPDATE planned_jobs SET is_on = 0 WHERE is_on", [])?)
}

/// They get new names as well, for the same reason as accounts: secret values are kept by name.
fn servers(tx: &Transaction) -> Result<usize> {
    let all: Vec<[String; 2]> = {
        let mut s = tx.prepare("SELECT id, config_json FROM mcp_servers")?;
        s.query_map([], |r| Ok([r.get(0)?, r.get(1)?]))?.collect::<std::result::Result<_, _>>()?
    };
    for [id, config] in &all {
        let old: Config = serde_json::from_str(config).unwrap_or_default();
        let new = Config { always: false, free: false, trust: false, ask: Default::default(), ..old };
        tx.execute(
            "UPDATE mcp_servers SET id = ?2, config_json = ?3, enabled = 0, approved_at = NULL, approved_hash = NULL, found_json = '{}', status = 'OFF', status_note = NULL WHERE id = ?1",
            params![id, new_id("srv"), serde_json::to_string(&new)?],
        )?;
    }
    Ok(all.len())
}

/// Nothing goes on by itself, and nothing that tools did to files elsewhere can be "taken back" here.
fn work(tx: &Transaction, at: i64) -> Result<usize> {
    let list = |all: Vec<&str>| all.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>().join(", ");
    let runs = list(RunStatus::ALL.iter().filter(|s| s.is_final()).map(|s| s.as_str()).collect());
    let tasks = list(TaskStatus::ALL.iter().filter(|s| s.is_final()).map(|s| s.as_str()).collect());
    let ended = tx.execute(
        &format!(
            "UPDATE runs SET status = 'CANCELLED', error = 'It was not finished when the backup was made.', completed_at = ?1 WHERE status NOT IN ({runs})"
        ),
        [at],
    )?;
    tx.execute(
        &format!("UPDATE tasks SET status = 'CANCELLED', completed_at = ?1 WHERE status NOT IN ({tasks})"),
        [at],
    )?;
    tx.execute("DELETE FROM checkpoints", [])?;
    tx.execute("UPDATE errands SET status = 'CANCELLED', ended_at = ?1 WHERE status = 'OPEN'", [at])?;
    let mut with_files = Vec::new();
    {
        let mut s = tx.prepare("SELECT id, result_json FROM tool_executions WHERE result_json IS NOT NULL")?;
        let mut rows = s.query([])?;
        while let Some(row) = rows.next()? {
            let result: Value = serde_json::from_str(&row.get::<_, String>(1)?).unwrap_or_default();
            if result["changes"].as_array().is_none_or(|c| !c.is_empty()) {
                with_files.push(row.get::<_, String>(0)?);
            }
        }
    }
    for id in with_files {
        let text: String =
            tx.query_row("SELECT result_json FROM tool_executions WHERE id = ?1", [&id], |r| r.get(0))?;
        let mut result: Value = serde_json::from_str(&text).unwrap_or_default();
        if let Some(o) = result.as_object_mut() {
            o.remove("changes");
        }
        tx.execute("UPDATE tool_executions SET result_json = ?2 WHERE id = ?1", params![id, result.to_string()])?;
    }
    Ok(ended)
}

/// Descriptions of providers among the files. One for a provider that comes with the app could send a key elsewhere, so it
/// is taken away. Returns the others, and the names of those that were taken away.
fn providers_of(files: &Path) -> Result<(Vec<Profile>, Vec<String>)> {
    let ours: Vec<String> = built_in().into_iter().map(|p| p.id).collect();
    let (mut strangers, mut changed) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(files.join("providers")).into_iter().flatten().flatten() {
        let path = entry.path();
        let profile = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Profile::parse(&t));
        match profile {
            Ok(p) if !ours.contains(&p.id) && !p.simulated && p.id != PRACTICE && !is_own_pc(&p.id) => {
                strangers.push(p);
            }
            other => {
                changed.extend(other.ok().map(|p| p.name));
                if path.is_dir() { std::fs::remove_dir_all(&path)? } else { std::fs::remove_file(&path)? }
            }
        }
    }
    strangers.sort_by(|a, b| a.name.cmp(&b.name));
    changed.sort();
    Ok((strangers, changed))
}
