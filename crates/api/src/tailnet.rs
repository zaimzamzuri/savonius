//! The way to the app from the user's other devices. Tailscale connects those with each other, so nothing has to be
//! reachable from the internet. Its command passes on what comes to one port of this computer in the user's own network,
//! and only for as long as it runs: nothing of it stays behind when the app is closed, not even after a crash.
//! Everything Tailscale says is checked with its own status. The end of the command says nothing: it ends well as well
//! after it only told what is missing.

use crate::app::{App, held};
use crate::door;
use engine::settings;
use local::server::Program;
use serde::Serialize;
use serde_json::Value;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::Notify;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;
use tools::process::{Launch, Started, execute, find_program, start};

/// Seconds between two looks. Soon: something is missing, and the user is probably at it.
const AT_ONCE: u64 = 1;
const SOON: u64 = 4;
const LATER: u64 = 60;

/// Where other devices find the app, or what is missing for that.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Way {
    #[default]
    Off,
    /// Tailscale is not on this computer.
    Missing,
    SignedOut,
    Stopped,
    /// The names of its network are switched off, and without a name there is no certificate.
    NoNames,
    /// Its network has no certificates yet. Its owner switches them on at this address.
    NoHttps {
        link: String,
    },
    Starting,
    Open {
        address: String,
        /// This computer could not open the address itself.
        problem: Option<String>,
    },
    Trouble {
        why: String,
    },
}

#[derive(Default)]
pub struct Tailnet {
    way: Mutex<Way>,
    /// The only name the door for other devices answers to, with its port.
    name: Mutex<Option<String>>,
    /// The port it is open for, and how it is closed.
    open: tokio::sync::Mutex<Option<(u16, CancellationToken)>>,
    again: Notify,
}

impl Tailnet {
    pub fn way(&self) -> Way {
        held(&self.way).clone()
    }
    pub fn name(&self) -> Option<String> {
        held(&self.name).clone()
    }
    pub fn is_on(&self) -> bool {
        self.way() != Way::Off
    }
    /// Somebody has just done what was missing.
    pub fn look(&self) {
        self.again.notify_one();
    }

    fn say(&self, app: &App, way: Way) {
        let before = std::mem::replace(&mut *held(&self.way), way.clone());
        if before != way {
            tracing::info!("other devices: {way:?}");
            app.desk.hub.changed("devices");
        }
    }
}

/// Opens, closes or moves the door for other devices, as the settings say.
pub async fn follow(app: &Arc<App>, wanted: &settings::Away) {
    let net = &app.tailnet;
    let mut open = net.open.lock().await;
    if wanted.remote && open.as_ref().is_some_and(|o| o.0 == wanted.port) {
        return;
    }
    if let Some((_, stop)) = open.take() {
        stop.cancel();
        *held(&net.name) = None;
        app.devices.shut_all();
    }
    if !wanted.remote {
        return net.say(app, Way::Off);
    }
    let stop = app.stop.child_token();
    match door::for_devices(app, stop.clone()).await {
        // The window is not there yet. Whoever opens it comes here again.
        Ok(None) => {}
        Ok(Some(here)) => {
            net.say(app, Way::Starting);
            tokio::spawn(keep(app.clone(), here, wanted.port, stop.clone()));
            *open = Some((wanted.port, stop));
        }
        Err(e) => net.say(app, Way::Trouble { why: format!("The door for other devices could not be opened: {e}") }),
    }
}

/// Holds the way open until it is no longer wanted.
async fn keep(app: Arc<App>, here: u16, port: u16, stop: CancellationToken) {
    let mut pause = SOON;
    loop {
        let missing = tokio::select! {
            _ = stop.cancelled() => return,
            missing = hold(&app, here, port) => missing,
        };
        app.tailnet.say(&app, missing);
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = app.tailnet.again.notified() => pause = SOON,
            // Not for ever as often as at first.
            _ = sleep(Duration::from_secs(pause)) => pause = (pause + 1).min(LATER),
        }
    }
}

/// This computer as Tailscale knows it.
#[derive(Debug, PartialEq)]
struct Me {
    name: String,
    ip: Option<IpAddr>,
}

fn program(app: &App) -> Option<Program> {
    if let Some(stand_in) = &app.tailscale {
        return Some(stand_in.clone());
    }
    let installed = if cfg!(target_os = "macos") {
        Some(PathBuf::from("/Applications/Tailscale.app/Contents/MacOS/Tailscale"))
    } else {
        std::env::var_os("ProgramFiles").map(|p| Path::new(&p).join("Tailscale").join("tailscale.exe"))
    };
    let exe = installed.filter(|p| p.is_file()).or_else(|| find_program("tailscale"))?;
    // On a Mac its window and its command are one program. Without this it opens the window when no terminal is there.
    let command = ("TAILSCALE_BE_CLI".to_string(), "1".to_string());
    Some(Program { exe, set: if cfg!(target_os = "macos") { vec![command] } else { vec![] }, ..Default::default() })
}

fn launch(app: &App, program: &Program, args: &[&str]) -> Launch {
    let mut launch = Launch::new(program.exe.clone(), args, &app.desk.data);
    launch.args.splice(0..0, program.before.iter().cloned());
    launch.set = program.set.clone();
    launch
}

/// Asks its command for something in JSON.
async fn ask(app: &App, program: &Program, args: &[&str]) -> Result<Value, String> {
    let mut launch = launch(app, program, args);
    (launch.apart, launch.timeout) = (true, Duration::from_secs(20));
    let done = execute(&launch, &app.stop).await.map_err(|e| e.message)?;
    let raw = done.raw.unwrap_or_default();
    // A warning may stand before it.
    let from = raw.iter().position(|b| *b == b'{').unwrap_or(0);
    serde_json::from_slice(&raw[from..]).map_err(|_| {
        let said = if done.errors.trim().is_empty() { done.output } else { done.errors };
        let first: String = said.trim().lines().next().unwrap_or("nothing").chars().take(300).collect();
        format!("Tailscale says: {first}")
    })
}

fn me(said: &Value) -> Result<Me, Way> {
    match said["BackendState"].as_str().unwrap_or("") {
        "Running" => {}
        "NeedsLogin" | "NoState" => return Err(Way::SignedOut),
        "Stopped" => return Err(Way::Stopped),
        "Starting" => return Err(Way::Starting),
        "NeedsMachineAuth" => {
            let why = "The owner of your Tailscale network has to accept this computer first.";
            return Err(Way::Trouble { why: why.into() });
        }
        other => return Err(Way::Trouble { why: format!("Tailscale is in a state this app does not know: {other}.") }),
    }
    let name = said["Self"]["DNSName"].as_str().unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
    if name.is_empty() || said["CurrentTailnet"]["MagicDNSEnabled"] == false {
        return Err(Way::NoNames);
    }
    let ips = said["Self"]["TailscaleIPs"].as_array().into_iter().flatten();
    let ip = ips.filter_map(|ip| ip.as_str()?.parse().ok()).find(IpAddr::is_ipv4);
    Ok(Me { name, ip })
}

/// Whether what comes to this name is passed on to us, and to nobody else.
fn passes_on(said: &Value, name: &str, to: &str) -> bool {
    let running = said["Foreground"].as_object().into_iter().flatten().map(|(_, s)| s);
    let mut all = running.chain([said]);
    all.any(|s| s["Web"][name]["Handlers"]["/"]["Proxy"].as_str() == Some(to))
}

/// The address at which the owner of the network switches something on.
fn link(said: &str) -> Option<String> {
    said.split_whitespace().find(|w| w.starts_with("https://login.tailscale.com/")).map(str::to_string)
}

fn listen(from: Option<impl AsyncRead + Unpin + Send + 'static>, into: &Arc<Mutex<String>>) {
    let into = into.clone();
    tokio::spawn(async move {
        let Some(mut from) = from else { return };
        let mut buffer = [0u8; 2_048];
        while let Ok(n @ 1..) = from.read(&mut buffer).await {
            let mut all = held(&into);
            // What it says at first is what counts.
            if all.len() < 16_384 {
                all.push_str(&String::from_utf8_lossy(&buffer[..n]));
            }
        }
    });
}

/// Keeps the way open. Comes back as soon as it is not, with what is missing.
async fn hold(app: &Arc<App>, here: u16, port: u16) -> Way {
    let net = &app.tailnet;
    let Some(program) = program(app) else { return Way::Missing };
    let status = async || match ask(app, &program, &["status", "--json", "--peers=false"]).await {
        Ok(said) => me(&said),
        Err(why) => Err(Way::Trouble { why }),
    };
    let own = match status().await {
        Ok(own) => own,
        Err(missing) => return missing,
    };
    let (name, to) = (format!("{}:{port}", own.name), format!("http://127.0.0.1:{here}"));
    *held(&net.name) = Some(name.clone());
    // It ends with these two: when this ends, and when the app does.
    let command = launch(app, &program, &["serve", &format!("--https={port}"), &to]);
    let Started { mut child, job: _job } = match start(&command) {
        Ok(started) => started,
        Err(e) => return Way::Trouble { why: e.message },
    };
    let said = Arc::new(Mutex::new(String::new()));
    listen(child.stdout.take(), &said);
    listen(child.stderr.take(), &said);
    let (mut open, mut looks) = (false, 0);
    loop {
        let pause = match looks {
            _ if open => LATER,
            0..5 => AT_ONCE,
            _ => SOON,
        };
        looks += 1;
        tokio::select! {
            _ = child.wait() => {
                // The last words may still be on their way.
                sleep(Duration::from_millis(100)).await;
                let said = held(&said).clone();
                return match link(&said) {
                    Some(link) => Way::NoHttps { link },
                    None => {
                        let words = said.lines().map(str::trim).filter(|l| !l.is_empty());
                        let words: String = words.collect::<Vec<_>>().join(" ").chars().take(400).collect();
                        let words = if words.is_empty() { "nothing about why it stopped".into() } else { words };
                        Way::Trouble { why: format!("Tailscale says: {words}") }
                    }
                };
            }
            _ = net.again.notified() => {}
            _ = sleep(Duration::from_secs(pause)) => {}
        }
        match status().await {
            Ok(now) if now.name == own.name => {}
            // This computer has another name now, so the way leads nowhere.
            Ok(_) => return Way::Starting,
            Err(missing) => {
                net.say(app, missing);
                continue;
            }
        }
        if ask(app, &program, &["serve", "status", "--json"]).await.is_ok_and(|s| passes_on(&s, &name, &to)) {
            if !matches!(net.way(), Way::Open { .. }) {
                net.say(app, Way::Open { address: format!("https://{name}"), problem: None });
            }
            if !std::mem::replace(&mut open, true) {
                tokio::spawn(first_visit(app.clone(), name.clone(), own.ip, port));
            }
        } else if open {
            // It was there and is gone, although the command still runs.
            return Way::Starting;
        } else {
            let missing = link(&held(&said));
            net.say(app, missing.map_or(Way::Starting, |link| Way::NoHttps { link }));
        }
    }
}

/// Opens the address once from here. The certificate is only made at the first visit and takes a while, and nobody should
/// have to wait for it with a telephone in the hand.
async fn first_visit(app: Arc<App>, name: String, ip: Option<IpAddr>, port: u16) {
    if app.tailscale.is_some() {
        return;
    }
    let host = name.split(':').next().unwrap_or("").to_string();
    let mut client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(90));
    if let Some(ip) = ip {
        client = client.resolve(&host, (ip, port).into());
    }
    let Ok(client) = client.build() else { return };
    let problem = match client.get(format!("https://{name}/")).send().await {
        Ok(r) if r.status().is_success() => return,
        Ok(r) => format!("it answers with {}", r.status()),
        Err(e) => {
            let mut why: &dyn std::error::Error = &e;
            while let Some(deeper) = why.source() {
                why = deeper;
            }
            why.to_string()
        }
    };
    if let Way::Open { address, .. } = app.tailnet.way()
        && app.tailnet.name() == Some(name)
    {
        app.tailnet.say(&app, Way::Open { address, problem: Some(problem) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// As its command says it, from its sources (1.107).
    fn status(state: &str) -> Value {
        json!({
            "Version": "1.107.0", "TUN": true, "BackendState": state, "HaveNodeKey": true, "AuthURL": "",
            "TailscaleIPs": ["100.101.102.103", "fd7a:115c:a1e0::1"],
            "Self": { "ID": "n1", "HostName": "Tea-PC", "DNSName": "Tea-PC.tail1a2b.ts.net.", "TailscaleIPs": ["fd7a:115c:a1e0::1", "100.101.102.103"] },
            "Health": [], "MagicDNSSuffix": "tail1a2b.ts.net",
            "CurrentTailnet": { "Name": "tea@example.com", "MagicDNSSuffix": "tail1a2b.ts.net", "MagicDNSEnabled": true },
            "CertDomains": ["tea-pc.tail1a2b.ts.net"], "Peer": null, "User": null, "ClientVersion": null,
        })
    }

    #[test]
    fn what_tailscale_says_about_this_computer_is_understood() {
        let own = me(&status("Running")).unwrap();
        assert_eq!((own.name.as_str(), own.ip), ("tea-pc.tail1a2b.ts.net", "100.101.102.103".parse().ok()));
        for (state, way) in [
            ("NeedsLogin", Way::SignedOut),
            ("NoState", Way::SignedOut),
            ("Stopped", Way::Stopped),
            ("Starting", Way::Starting),
        ] {
            assert_eq!(me(&status(state)), Err(way));
        }
        assert!(
            matches!(me(&status("NeedsMachineAuth")), Err(Way::Trouble { why }) if why.contains("accept this computer"))
        );
        assert!(matches!(me(&status("Something")), Err(Way::Trouble { why }) if why.contains("Something")));
        let mut off = status("Running");
        off["CurrentTailnet"]["MagicDNSEnabled"] = false.into();
        assert_eq!(me(&off), Err(Way::NoNames));
    }

    #[test]
    fn only_a_way_that_leads_to_this_app_counts() {
        let (name, to) = ("tea-pc.tail1a2b.ts.net:7443", "http://127.0.0.1:50123");
        let web = |to: &str| json!({ "TCP": { "7443": { "HTTPS": true } }, "Web": { name: { "Handlers": { "/": { "Proxy": to } } } } });
        assert!(passes_on(&json!({ "Foreground": { "session": web(to) } }), name, to));
        assert!(passes_on(&web(to), name, to));
        assert!(!passes_on(&json!({ "Foreground": { "session": web("http://127.0.0.1:3000") } }), name, to));
        assert!(!passes_on(&json!({ "Foreground": { "session": web(to) } }), "other.ts.net:7443", to));
        assert!(!passes_on(&json!({}), name, to) && !passes_on(&Value::Null, name, to));
        let said = "\nServe is not enabled on your tailnet.\nTo enable, visit:\n\n         https://login.tailscale.com/f/serve?node=n1\n\n";
        assert_eq!(link(said).as_deref(), Some("https://login.tailscale.com/f/serve?node=n1"));
        assert_eq!(link("Available within your tailnet: https://tea-pc.tail1a2b.ts.net:7443/"), None);
    }
}
