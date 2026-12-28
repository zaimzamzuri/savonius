//! Behaves like the command of Tailscale 1.107, as far as the app uses it. What its service would know is in a folder.
//! The test program starts itself a second time to play it, so that a real program starts, talks and ends.

use local::server::Program;
use serde_json::{Value, json};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const FOLDER: &str = "PRETEND_TAILNET";
pub const NAME: &str = "tea-pc.tail1a2b.ts.net";
pub const LINK: &str = "https://login.tailscale.com/f/serve?node=nPretend";

/// The part that is played: what the user did with Tailscale on this computer.
pub struct Stage(PathBuf);

impl Stage {
    pub fn new(folder: &Path) -> Self {
        let stage = Self(folder.join("tailnet"));
        std::fs::create_dir_all(&stage.0).unwrap();
        stage.set("state", "Running");
        stage.set("name", NAME);
        stage
    }
    /// "state": how its service stands. "name": of this computer. "https": empty when there are certificates, "ask" when
    /// the command only says how to get them, "wait" when it waits for them. "broken": what it says instead of working.
    pub fn set(&self, what: &str, to: &str) {
        std::fs::write(self.0.join(what), to).unwrap();
    }
    /// Where it sends what comes from the network now. None: nowhere.
    pub fn leads_to(&self) -> Option<String> {
        served(&self.0).map(|s| s["to"].as_str().unwrap().to_string())
    }
    /// `before`: the arguments with which this program plays the part.
    pub fn program(&self, before: &[&str]) -> Program {
        Program {
            exe: std::env::current_exe().unwrap(),
            before: before.iter().map(Into::into).chain(["--".into()]).collect(),
            set: vec![(FOLDER.into(), self.0.to_string_lossy().into_owned())],
            ..Default::default()
        }
    }
}

/// Not a test: the others start it.
pub const PLAY: [&str; 5] = ["--exact", "away::tailscale::play", "--ignored", "--nocapture", "--test-threads=1"];
#[test]
#[ignore = "started by another test"]
fn play() {
    part();
}

/// What a command that still runs has asked for. Its service forgets it as soon as the command is gone.
fn served(folder: &Path) -> Option<Value> {
    let all: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("served")).ok()?).ok()?;
    TcpStream::connect((Ipv4Addr::LOCALHOST, all["alive"].as_u64()? as u16)).ok()?;
    Some(all)
}

/// Plays it, if the program was started for that.
pub fn part() {
    let Ok(folder) = std::env::var(FOLDER).map(PathBuf::from) else { return };
    let read = |what: &str| std::fs::read_to_string(folder.join(what)).unwrap_or_default();
    let end = |code: i32| -> ! { std::process::exit(code) };
    if !read("broken").is_empty() {
        eprintln!("{}", read("broken"));
        end(1);
    }
    let (state, name) = (read("state"), read("name"));
    let args: Vec<String> = std::env::args().skip_while(|a| a != "--").skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["status", "--json", "--peers=false"] => {
            let full = if name.is_empty() { String::new() } else { format!("{name}.") };
            print!(
                "{:#}",
                json!({ "Version": "1.107.0", "BackendState": state, "TailscaleIPs": ["100.101.102.103"],
                    "Self": { "DNSName": full, "TailscaleIPs": ["100.101.102.103"] },
                    "CurrentTailnet": { "MagicDNSSuffix": "tail1a2b.ts.net", "MagicDNSEnabled": true } })
            );
            end(0)
        }
        ["serve", "status", "--json"] => {
            let session = served(&folder).map(|s| {
                let web = json!({ "Handlers": { "/": { "Proxy": s["to"] } } });
                json!({ "session": { "TCP": { s["port"].as_str().unwrap(): { "HTTPS": true } }, "Web": { s["at"].as_str().unwrap(): web } } })
            });
            print!("{:#}", session.map_or(json!({}), |s| json!({ "Foreground": s })));
            end(0)
        }
        ["serve", port, to] => {
            let port = port.strip_prefix("--https=").expect("the port");
            if !read("https").is_empty() {
                println!("\nServe is not enabled on your tailnet.\nTo enable, visit:\n\n         {LINK}\n");
                if read("https") == "ask" {
                    end(0);
                }
                while !read("https").is_empty() {
                    std::thread::sleep(Duration::from_millis(20));
                }
                println!("Success.");
            }
            let alive = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let at = format!("{name}:{port}");
            println!("Available within your tailnet:\n\nhttps://{at}/\n|-- proxy {to}\n\nPress Ctrl+C to exit.");
            let all = json!({ "alive": alive.local_addr().unwrap().port(), "port": port, "at": at, "to": to });
            std::fs::write(folder.join("served"), all.to_string()).unwrap();
            loop {
                let _ = alive.accept();
            }
        }
        _ => {
            eprintln!("flag provided but not defined: {args:?}");
            end(2)
        }
    }
}
