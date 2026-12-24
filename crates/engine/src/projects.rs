//! Project folders with their rules: what may happen in them, what a model should know, which programs test them.

use domain::clock::SharedClock;
use domain::ids::new_id;
use domain::route::Sensitivity;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use store::{Db, Error, Result, Row, params};
use tools::permission::PermissionMode;
use tools::{Commands, Workspace};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSettings {
    /// Commands for tests, checks and the build. An empty one is worked out from the files.
    pub commands: Commands,
    /// Tools that are switched off in this project.
    pub off: Vec<String>,
    /// Environment variables that programs may see here besides the harmless ones.
    pub env: Vec<String>,
    pub prefer: Vec<String>,
    pub avoid: Vec<String>,
    /// The most requests one run may make here. 0: as in the general settings.
    pub run_requests: u32,
    /// Files are not read into the search index.
    pub no_index: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub root: String,
    /// The user chose this folder on this computer. Otherwise it is only what a backup from elsewhere says.
    pub confirmed: bool,
    pub description: String,
    pub instructions: String,
    pub permission_mode: PermissionMode,
    pub sensitivity: Sensitivity,
    pub settings: ProjectSettings,
    pub archived: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Project {
    pub fn workspace(&self) -> std::result::Result<Workspace, String> {
        if !self.confirmed {
            return Err(format!(
                "The project \"{}\" came with a backup from another computer. Choose its folder under Projects, then it can go on.",
                self.name
            ));
        }
        Workspace::open(std::path::Path::new(&self.root))
            .map_err(|e| format!("The folder of the project \"{}\" cannot be opened: {e}", self.name))
    }
}

/// What the user fills in. A missing field stays as it is.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ProjectInput {
    pub name: Option<String>,
    pub root: Option<String>,
    pub description: Option<String>,
    pub instructions: Option<String>,
    pub permission_mode: Option<PermissionMode>,
    pub sensitivity: Option<Sensitivity>,
    pub settings: Option<ProjectSettings>,
    pub archived: Option<bool>,
}

pub struct Projects {
    db: Arc<Db>,
    clock: SharedClock,
}

fn read(r: &store::rusqlite::Row) -> store::rusqlite::Result<Project> {
    let word = |name: &str| -> store::rusqlite::Result<serde_json::Value> { Ok(r.get::<_, String>(name)?.into()) };
    Ok(Project {
        id: r.get("id")?,
        name: r.get("name")?,
        root: r.get("root")?,
        confirmed: r.get("confirmed")?,
        description: r.get("description")?,
        instructions: r.get("instructions")?,
        // Something unreadable falls back to the careful side.
        permission_mode: r.get::<_, String>("permission_mode")?.parse().unwrap_or(PermissionMode::ReadOnly),
        sensitivity: serde_json::from_value(word("sensitivity")?).unwrap_or(Sensitivity::NoTraining),
        settings: r.json("settings_json")?,
        archived: r.get("archived")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}

impl Projects {
    pub fn new(db: Arc<Db>, clock: SharedClock) -> Self {
        Self { db, clock }
    }

    pub fn list(&self) -> Result<Vec<Project>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached("SELECT * FROM projects ORDER BY archived, updated_at DESC")?;
            let rows = s.query_map([], read)?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    pub fn get(&self, id: &str) -> Result<Project> {
        let found = self.db.read(|c| {
            store::optional(c.prepare_cached("SELECT * FROM projects WHERE id = ?1")?.query_row([id], read))
        })?;
        found.ok_or_else(|| Error::other("This project is no longer there."))
    }

    pub fn create(&self, input: &ProjectInput) -> Result<Project> {
        let root = input.root.as_deref().unwrap_or("").trim().to_string();
        let folder = check_root(&root)?;
        let name = input.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
            folder.root().file_name().map_or_else(|| "Project".into(), |n| n.to_string_lossy().into_owned())
        });
        if let Some(same) = self.list()?.into_iter().find(|p| p.root == folder.root().to_string_lossy()) {
            return Err(Error::other(format!("This folder already belongs to the project \"{}\".", same.name)));
        }
        let id = new_id("proj");
        let now = self.clock.now();
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO projects(id, name, root, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                params![id, name.trim(), folder.root().to_string_lossy(), now],
            )?;
            Ok(())
        })?;
        self.change(&id, &ProjectInput { name: None, root: None, ..input.clone() })
    }

    pub fn change(&self, id: &str, input: &ProjectInput) -> Result<Project> {
        let mut p = self.get(id)?;
        if let Some(root) = &input.root {
            p.root = check_root(root.trim())?.root().to_string_lossy().into_owned();
            p.confirmed = true;
        }
        if let Some(name) = input.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            p.name = name.to_string();
        }
        p.description = input.description.clone().unwrap_or(p.description);
        p.instructions = input.instructions.clone().unwrap_or(p.instructions);
        p.permission_mode = input.permission_mode.unwrap_or(p.permission_mode);
        p.sensitivity = input.sensitivity.unwrap_or(p.sensitivity);
        p.settings = input.settings.clone().unwrap_or(p.settings);
        p.archived = input.archived.unwrap_or(p.archived);
        let sensitivity = serde_json::to_value(p.sensitivity)?;
        self.db.write(|tx| {
            tx.execute(
                "UPDATE projects SET name = ?2, root = ?3, description = ?4, instructions = ?5, permission_mode = ?6, sensitivity = ?7,
                   settings_json = ?8, archived = ?9, updated_at = ?10, confirmed = ?11 WHERE id = ?1",
                params![
                    id, p.name, p.root, p.description, p.instructions, p.permission_mode.as_str(), sensitivity.as_str(),
                    serde_json::to_string(&p.settings)?, p.archived, self.clock.now(), p.confirmed
                ],
            )?;
            Ok(())
        })?;
        self.get(id)
    }

    /// Forgets the project with its conversations. The folder itself is not touched.
    pub fn remove(&self, id: &str) -> Result<()> {
        self.db.write(|tx| {
            tx.execute("DELETE FROM projects WHERE id = ?1", [id])?;
            Ok(())
        })
    }
}

fn check_root(text: &str) -> Result<Workspace> {
    let path = std::path::Path::new(text);
    if text.is_empty() || !path.is_absolute() {
        return Err(Error::other("Choose the folder of the project."));
    }
    Workspace::open(path).map_err(|e| Error::other(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::clock::ManualClock;

    #[test]
    fn a_project_keeps_what_was_not_changed() {
        let folder = std::env::temp_dir().join(new_id("savproj"));
        std::fs::create_dir_all(&folder).unwrap();
        let projects = Projects::new(Arc::new(Db::memory().unwrap()), ManualClock::at(5));
        let root = Some(folder.to_string_lossy().into_owned());
        let made = projects.create(&ProjectInput { root: root.clone(), ..Default::default() }).unwrap();
        assert!(made.name.starts_with("savproj") && made.permission_mode == PermissionMode::AskBeforeWrite);
        let input: ProjectInput = serde_json::from_str(
            r#"{"instructions":"Use tabs","permission_mode":"READ_ONLY","sensitivity":"no_training"}"#,
        )
        .unwrap();
        let now = projects.change(&made.id, &input).unwrap();
        assert_eq!((now.name.as_str(), now.instructions.as_str()), (made.name.as_str(), "Use tabs"));
        assert_eq!((now.permission_mode, now.sensitivity), (PermissionMode::ReadOnly, Sensitivity::NoTraining));
        assert!(
            projects.create(&ProjectInput { root, ..Default::default() }).unwrap_err().to_string().contains("already")
        );
        projects.remove(&made.id).unwrap();
        assert!(folder.exists() && projects.get(&made.id).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_drive_or_a_whole_account_is_no_project() {
        let projects = Projects::new(Arc::new(Db::memory().unwrap()), ManualClock::at(5));
        let mut bad = vec!["".to_string(), "relative/x".into(), "Z:\\not\\there".into()];
        bad.extend(["USERPROFILE", "SystemRoot", "SystemDrive", "HOME"].iter().filter_map(|v| std::env::var(v).ok()));
        if let Ok(home) = std::env::var("USERPROFILE") {
            bad.push(std::path::Path::new(&home).parent().unwrap().to_string_lossy().into_owned());
        }
        for root in bad {
            assert!(
                projects.create(&ProjectInput { root: Some(root.clone()), ..Default::default() }).is_err(),
                "{root}"
            );
        }
    }
}
