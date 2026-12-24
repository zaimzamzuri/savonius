//! Looks into SQLite files of a project.

use crate::{Access, Change, Ctx, Failure, Output, Plan, Result, hash, text_of};
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

fn failed(e: rusqlite::Error) -> Failure {
    Failure::failed(format!("SQLite: {e}"))
}

fn open(path: &Path, write: bool, seconds: u64) -> Result<Connection> {
    let flags = if write { OpenFlags::SQLITE_OPEN_READ_WRITE } else { OpenFlags::SQLITE_OPEN_READ_ONLY };
    let mut c = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(failed)?;
    c.busy_timeout(Duration::from_secs(5)).map_err(failed)?;
    alone(&c)?;
    let until = Instant::now() + Duration::from_secs(seconds);
    c.progress_handler(10_000, Some(move || Instant::now() > until)).map_err(failed)?;
    Ok(c)
}

/// Otherwise ATTACH could open any other file on the computer.
fn alone(c: &Connection) -> Result<()> {
    c.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0).map(|_| ()).map_err(failed)
}

pub fn plan(name: &str, args: &Value, ctx: &Ctx) -> Result<Plan> {
    let w = ctx.workspace()?;
    let path = w.existing(text_of(args, "path"))?;
    let shown = w.show(&path);
    let sql = text_of(args, "sql");
    let mut plan = match name {
        "inspect_schema" => Plan::new(Access::Read, format!("Look at the tables of {shown}")),
        "execute_read_query" => {
            let mut plan = Plan::new(Access::Read, format!("Read from {shown}"));
            plan.details = json!({ "sql": sql });
            plan
        }
        _ => {
            let mut plan = Plan::new(Access::Commit, format!("Change the database {shown}"));
            plan.risk = Some("Changes data in a database.".into());
            plan.details = json!({ "sql": sql });
            plan
        }
    };
    plan.about = vec![shown];
    Ok(plan)
}

/// Runs a query that somebody else wrote on a database that only exists for this moment.
pub fn try_query(setup: &str, sql: &str, seconds: u64) -> std::result::Result<Vec<Vec<Value>>, String> {
    let said = |e: rusqlite::Error| e.to_string();
    let mut c = Connection::open_in_memory().map_err(said)?;
    c.execute_batch(setup).map_err(said)?;
    alone(&c).map_err(|e| e.message)?;
    // No value of a gigabyte, and no query without an end.
    c.set_limit(Limit::SQLITE_LIMIT_LENGTH, 1_000_000).map_err(said)?;
    let until = Instant::now() + Duration::from_secs(seconds);
    c.progress_handler(10_000, Some(move || Instant::now() > until)).map_err(said)?;
    let mut s = c.prepare(sql).map_err(said)?;
    if !s.readonly() || s.column_count() == 0 {
        return Err("only a SELECT was asked for".into());
    }
    let columns = s.column_count();
    let mut rows = s.query([]).map_err(said)?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(said)? {
        let value = |i| match row.get_ref(i) {
            Ok(ValueRef::Integer(n)) => Value::from(n),
            Ok(ValueRef::Real(n)) => Value::from(n),
            Ok(ValueRef::Text(t)) => Value::from(String::from_utf8_lossy(t)),
            Ok(ValueRef::Blob(b)) => Value::from(format!("({} bytes)", b.len())),
            _ => Value::Null,
        };
        out.push((0..columns).map(value).collect());
        if out.len() > 1_000 {
            return Err("it gives more than a thousand rows".into());
        }
    }
    Ok(out)
}

fn cell(value: ValueRef) -> String {
    match value {
        ValueRef::Null => "NULL".into(),
        ValueRef::Integer(n) => n.to_string(),
        ValueRef::Real(n) => n.to_string(),
        ValueRef::Text(t) => {
            String::from_utf8_lossy(t).chars().take(500).collect::<String>().replace(['\n', '\r', '|'], " ")
        }
        ValueRef::Blob(b) => format!("({} bytes)", b.len()),
    }
}

pub fn run(name: &str, args: &Value, ctx: &Ctx) -> Result<Output> {
    let w = ctx.workspace()?;
    let path = w.existing(text_of(args, "path"))?;
    let shown = w.show(&path);
    let sql = text_of(args, "sql");
    match name {
        "inspect_schema" => {
            let c = open(&path, false, ctx.seconds)?;
            let mut s = c.prepare("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' ORDER BY tbl_name, type DESC").map_err(failed)?;
            let all: Vec<String> = s
                .query_map([], |r| r.get(0))
                .map_err(failed)?
                .collect::<std::result::Result<_, _>>()
                .map_err(failed)?;
            let text = if all.is_empty() { "The database has no tables.".into() } else { all.join(";\n") + ";" };
            Ok(Output::new(format!("{} tables and indexes", all.len()), text))
        }
        "execute_read_query" => {
            let c = open(&path, false, ctx.seconds)?;
            let mut s = c.prepare(sql).map_err(failed)?;
            if !s.readonly() || s.column_count() == 0 {
                return Err(Failure::refused("Only a SELECT is allowed here. To change data use execute_write_query."));
            }
            let most = args["max_rows"].as_u64().unwrap_or(100) as usize;
            let names: Vec<String> = s.column_names().map(str::to_string).collect();
            let mut out = format!("| {} |\n|{}\n", names.join(" | "), " --- |".repeat(names.len()));
            let mut rows = s.query([]).map_err(failed)?;
            let mut n = 0;
            while let Some(row) = rows.next().map_err(failed)? {
                n += 1;
                if n > most {
                    out.push_str("… there are more rows.\n");
                    break;
                }
                let cells: Vec<String> =
                    (0..names.len()).map(|i| row.get_ref(i).map(cell).unwrap_or_default()).collect();
                out.push_str(&format!("| {} |\n", cells.join(" | ")));
            }
            Ok(Output { untrusted: true, ..Output::new(format!("{} rows", n.min(most)), out) })
        }
        _ => {
            // Through SQLite itself, so that a database in use is copied whole.
            let copy = std::env::temp_dir().join(format!("{}.db", domain::ids::new_id("before")));
            let c = open(&path, true, ctx.seconds)?;
            // SQLite attaches the copy for a moment. The words of the model come after that.
            c.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 1).map_err(failed)?;
            c.execute("VACUUM INTO ?1", [copy.to_string_lossy()]).map_err(failed)?;
            alone(&c)?;
            let bytes = std::fs::read(&copy).map_err(|e| Failure::failed(e.to_string()));
            let _ = std::fs::remove_file(&copy);
            let before = ctx
                .keep
                .keep(&shown, "application/vnd.sqlite3", &bytes?)
                .map_err(|e| Failure::failed(format!("No copy could be kept, so nothing was changed: {e}")))?;
            let mut s = c.prepare(sql).map_err(failed)?;
            let rows = if s.column_count() > 0 {
                s.query([]).map_err(failed)?.next().map(|_| 0).map_err(failed)?
            } else {
                s.execute([]).map_err(failed)?
            };
            drop(s);
            drop(c);
            let after = std::fs::read(&path).map(|b| hash(&b)).ok();
            Ok(Output {
                changes: vec![Change { path: shown.clone(), before: Some(before), after_hash: after }],
                ..Output::new(format!("{rows} rows changed"), format!("{rows} rows changed in {shown}."))
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Folder;

    fn shop() -> Folder {
        let f = Folder::new(&[]);
        let c = Connection::open(f.workspace.root().join("shop.db")).unwrap();
        c.execute_batch("CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL); INSERT INTO items(name, price) VALUES ('tea', 4.5), ('milk | cow', NULL);").unwrap();
        f
    }

    #[tokio::test]
    async fn reads_without_changing() {
        let f = shop();
        assert!(
            f.call("inspect_schema", json!({ "path": "shop.db" })).await.unwrap().text.contains("CREATE TABLE items")
        );
        let rows = f
            .call("execute_read_query", json!({ "path": "shop.db", "sql": "SELECT * FROM items ORDER BY id" }))
            .await
            .unwrap();
        assert_eq!(
            rows.text,
            "| id | name | price |\n| --- | --- | --- |\n| 1 | tea | 4.5 |\n| 2 | milk   cow | NULL |\n"
        );
        for bad in [
            "DELETE FROM items",
            "ATTACH DATABASE 'other.db' AS o",
            "SELECT 1; DROP TABLE items",
            "PRAGMA journal_mode = DELETE",
            "VACUUM INTO 'x.db'",
            "nonsense",
        ] {
            assert!(f.call("execute_read_query", json!({ "path": "shop.db", "sql": bad })).await.is_err(), "{bad}");
        }
        assert!(!f.has("other.db") && !f.has("x.db"));
        assert!(
            f.call("execute_read_query", json!({ "path": "shop.db", "sql": "SELECT * FROM items", "max_rows": 1 }))
                .await
                .unwrap()
                .text
                .contains("more rows")
        );
    }

    #[test]
    fn a_strangers_query_runs_on_nothing_real() {
        let setup = "CREATE TABLE t(a INTEGER, b TEXT); INSERT INTO t VALUES (1, 'x'), (2, NULL);";
        let rows = try_query(setup, "SELECT b, a * 1.5 FROM t ORDER BY a;", 5).unwrap();
        assert_eq!(rows, vec![vec![json!("x"), json!(1.5)], vec![Value::Null, json!(3.0)]]);
        for bad in [
            "",
            "DELETE FROM t",
            "SELECT 1; DELETE FROM t",
            "ATTACH DATABASE 'other.db' AS o",
            "SELECT length(randomblob(2000000))",
            "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT x FROM n",
            "nonsense",
        ] {
            assert!(try_query(setup, bad, 1).is_err(), "{bad}");
        }
        let begun = Instant::now();
        let endless = "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT max(x) FROM n";
        assert!(try_query(setup, endless, 1).unwrap_err().contains("interrupted"));
        assert!(begun.elapsed() < Duration::from_secs(4));
    }

    #[tokio::test]
    async fn an_endless_query_is_stopped() {
        let f = shop();
        let mut ctx = f.ctx();
        ctx.seconds = 1;
        let args = json!({ "path": "shop.db", "sql": "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT max(x) FROM n" });
        let begun = Instant::now();
        assert!(run("execute_read_query", &args, &ctx).unwrap_err().message.contains("interrupted"));
        assert!(begun.elapsed() < Duration::from_secs(4));
    }

    #[tokio::test]
    async fn a_change_keeps_a_copy() {
        let f = shop();
        let plan =
            plan("execute_write_query", &json!({ "path": "shop.db", "sql": "DELETE FROM items" }), &f.ctx()).unwrap();
        assert!(plan.risk.is_some());
        assert!(
            f.call("execute_write_query", json!({ "path": "shop.db", "sql": "ATTACH DATABASE 'other.db' AS o" }))
                .await
                .is_err()
                && !f.has("other.db")
        );
        let out = f
            .call("execute_write_query", json!({ "path": "shop.db", "sql": "DELETE FROM items WHERE id = 1" }))
            .await
            .unwrap();
        assert_eq!(out.summary, "1 rows changed");
        assert!(f.kept(out.changes[0].before.as_deref().unwrap()).starts_with(b"SQLite format 3"));
        assert!(
            !f.call("execute_read_query", json!({ "path": "shop.db", "sql": "SELECT name FROM items" }))
                .await
                .unwrap()
                .text
                .contains("tea")
        );
    }
}
