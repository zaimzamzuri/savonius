//! The command line. It uses the same door as the window. On a Mac it is not a program of its own but the app under another
//! name: macOS lets only the program that wrote the keys read them without a question.

mod args;
mod ask;
mod backups;
mod engine;
mod lists;

use api::app::{Plain, where_open};
use api::{App, Pages, StartError};
use args::Args;
use domain::brand::{VERSION, brand};
use engine::Engine;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

const HELP: &str = "
  serve                   starts the app, with its window in the browser, until Ctrl+C
      --open              opens the window right away
      --port N            uses this port instead of a free one
  ask \"QUESTION\"          answers here
      --mode MODE         instant, smart, coding, deep-work or consensus
      --model NAME        only this model
      --project FOLDER    with the files of this folder, or a project by its name
      --json              every event as one line of JSON
  run \"GOAL\"              gives a larger job to a team of agents (deep-work)
  providers               who can be connected, and what they give for free
  connect PROVIDER        connects an account and asks for its key
      --plan PLAN         the plan the account has
      --label NAME        your own name for it
  try [PROVIDER]          asks your connected providers up to four small questions, to see what works
  models [NAME]           the models that can answer now
      --all               also those that cannot, with the reason
  usage                   what was used today and what is left
      --days N            for more than today
  backup                  makes a copy of everything except your keys
  backups                 the copies there are
  restore FILE            brings a copy back, also on another computer
  check FILE              reads a provider profile and says what is wrong with it
  version, help

  --data FOLDER           keeps everything in another folder
  --verbose               shows the log as well

  With text from another program: type notes.txt | SLUG ask -
";

/// Waits until this program is wanted no longer: Ctrl+C and, except on Windows, also a terminal that was closed, the end of
/// the session, or somebody's `kill`.
pub async fn told_to_end() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let other = |kind| async move {
            match signal(kind) {
                Ok(mut signal) => drop(signal.recv().await),
                Err(_) => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            () = other(SignalKind::terminate()) => {}
            () = other(SignalKind::hangup()) => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

/// Starts the engine in this program.
async fn open(data: &Path, verbose: bool) -> Result<Arc<App>, StartError> {
    if api::will_ask_for_keys(&brand().identifier) {
        eprintln!(
            "This is a new version. macOS now asks once whether it may use the API keys you have saved, and wants the\n\
             password of this Mac for that. Choose \"Allow\".\n"
        );
    }
    App::usual(data.into(), Arc::new(Plain), verbose).await
}

async fn serve(args: &Args, data: PathBuf) -> Result<(), String> {
    let port = match args.value("port") {
        Some(p) => p.parse().map_err(|_| "--port is a number up to 65535.")?,
        None => 0,
    };
    let show = |address: &str| {
        println!("{} is open at\n\n  {address}\n", brand().name);
        if args.has("open")
            && let Err(e) = api::outside::show(address, true)
        {
            eprintln!("The browser could not be opened: {e}");
        }
    };
    let app = match open(&data, args.has("verbose")).await {
        Ok(app) => app,
        Err(StartError::AlreadyOpen(_)) => {
            let (address, token) = where_open(&data).ok_or("It is already open, but not ready yet. Try again.")?;
            show(&format!("{address}/#{token}"));
            return Ok(());
        }
        Err(e @ StartError::Damaged(_)) => return Err(backups::damaged(&data, &e)),
        Err(e) => return Err(e.to_string()),
    };
    let window: Arc<dyn Pages> = match args.value("pages") {
        Some(folder) => Arc::new(pages::Folder(folder.into())),
        None => Arc::new(pages::Carried),
    };
    // Before anybody can know that the app is open, or somebody who ends it right away leaves a note behind that says it still is.
    let told_to_end = tokio::spawn(told_to_end());
    let address = api::open(&app, window, port).await.map_err(|e| format!("Port {port} cannot be used: {e}"))?;
    show(&address);
    println!("Keep the part behind the # to yourself: it is the key to this window.\nCtrl+C ends the app.");
    let _ = told_to_end.await;
    app.close();
    Ok(())
}

async fn work(args: &Args) -> Result<u8, String> {
    let data = args.value("data").map(PathBuf::from).unwrap_or_else(api::app::usual_folder);
    let command = args.command();
    if args.has("version") || command == "version" {
        println!("{} {VERSION}", brand().name);
        return Ok(0);
    }
    if args.has("help") || matches!(command, "" | "help") {
        println!("{} {VERSION}. {}\n{}", brand().name, brand().tagline, HELP.replace("SLUG", &brand().slug));
        return Ok(0);
    }
    match command {
        "serve" => return serve(args, data).await.map(|_| 0),
        "check" => {
            let text = std::fs::read_to_string(args.rest()).map_err(|e| format!("{}: {e}", args.rest()))?;
            let p = providers::Profile::parse(&text)?;
            println!("{} ({}) is fine: {} plans, {} models by name.", p.name, p.id, p.tier.len(), p.model.len());
            return Ok(0);
        }
        "restore" => return backups::restore(&data, args).await.map(|_| 0),
        "ask" | "run" | "providers" | "connect" | "try" | "models" | "usage" | "backup" | "backups" => {}
        other => return Err(format!("\"{other}\" is not a command. The word \"help\" shows all of them.")),
    }
    let engine = Engine::reach(&data, args.has("verbose")).await?;
    let result = match command {
        "ask" => ask::ask(&engine, args, "smart").await,
        "run" => ask::ask(&engine, args, "deep-work").await,
        "providers" => lists::providers(&engine).await.map(|_| 0),
        "connect" => lists::connect(&engine, args).await.map(|_| 0),
        "try" => lists::try_out(&engine, args).await,
        "models" => lists::models(&engine, args).await.map(|_| 0),
        "backup" => backups::backup(&engine).await.map(|_| 0),
        "backups" => backups::list(&engine).await.map(|_| 0),
        _ => lists::usage(&engine, args).await.map(|_| 0),
    };
    engine.close();
    result
}

/// Does what the arguments of this program say.
pub fn run() -> ExitCode {
    // The app started itself a second time, with administrator rights, to run programs for the user. Then that is all it does.
    match api::help_if_asked() {
        Some(code) => ExitCode::from(code),
        None => start(),
    }
}

#[tokio::main]
async fn start() -> ExitCode {
    let result = match Args::parse(std::env::args().skip(1)) {
        Ok(args) => work(&args).await,
        Err(e) => Err(e),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
