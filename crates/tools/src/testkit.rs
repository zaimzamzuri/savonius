//! A project folder that disappears after the test.

use crate::browser::Browsers;
use crate::process::Processes;
use crate::web::Web;
use crate::{Commands, Ctx, Keep, Output, Result, Workspace, plan, read_arguments, run};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Shelf(Mutex<Vec<Vec<u8>>>);

impl Keep for Shelf {
    fn keep(&self, _: &str, _: &str, bytes: &[u8]) -> std::result::Result<String, String> {
        let mut shelf = self.0.lock().unwrap();
        shelf.push(bytes.to_vec());
        Ok((shelf.len() - 1).to_string())
    }
}

pub struct Folder {
    base: PathBuf,
    pub workspace: Workspace,
    shelf: Arc<Shelf>,
    pub browsers: Arc<Browsers>,
}

impl Drop for Folder {
    fn drop(&mut self) {
        self.browsers.stop_all();
        // A browser holds its files for a moment after its end.
        for _ in 0..80 {
            if std::fs::remove_dir_all(&self.base).is_ok() || !self.base.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

impl Folder {
    pub fn new(files: &[(&str, &str)]) -> Self {
        let base = std::env::temp_dir().join(domain::ids::new_id("savtool"));
        let root = base.join("project");
        std::fs::create_dir_all(&root).unwrap();
        for (name, text) in files {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let browsers = Arc::new(Browsers::new(base.join("browser")));
        Self { workspace: Workspace::open(&root).unwrap(), base, shelf: Arc::default(), browsers }
    }

    pub fn ctx(&self) -> Ctx {
        Ctx {
            workspace: Some(self.workspace.clone()),
            commands: Commands::default(),
            seconds: 20,
            max_output: 64 * 1024,
            cancel: Default::default(),
            processes: Arc::new(Processes::default()),
            web: Arc::new(Web::new("test/1").unwrap()),
            browsers: self.browsers.clone(),
            // To test with another one than the first that is found.
            browser: std::env::var("TEST_BROWSER").unwrap_or_default(),
            site: None,
            search: None,
            admin: None,
            skills: None,
            hosts: vec![],
            keep: self.shelf.clone(),
            owner: "test".into(),
            agent: String::new(),
            env: vec![],
        }
    }

    /// A place next to the project, removed with it.
    pub fn beside(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.workspace.root().join(name)).unwrap_or_else(|e| format!("({e})"))
    }
    pub fn has(&self, name: &str) -> bool {
        self.workspace.root().join(name).exists()
    }
    pub fn kept(&self, id: &str) -> Vec<u8> {
        self.shelf.0.lock().unwrap()[id.parse::<usize>().unwrap()].clone()
    }

    /// The whole way of a call, as if the user had agreed.
    pub async fn call(&self, name: &str, args: Value) -> Result<Output> {
        let ctx = self.ctx();
        let args = read_arguments(name, &args.to_string())?;
        let plan = plan(name, &args, &ctx).await?;
        run(name, &args, &plan, &ctx).await
    }
}
