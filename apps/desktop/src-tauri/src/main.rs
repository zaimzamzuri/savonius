//! The app on the desktop: the engine, one window that shows what the engine serves, and an icon beside the clock.
//! Everything that is about models, tools or data is in the engine, which knows nothing about this program.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod awake;
mod behind;
mod frame;
#[cfg(target_os = "macos")]
mod menu;
mod shell;
mod system;

use api::app::{App, StartError, knock, usual_folder, where_open};
use api::backup;
use domain::brand::{VERSION, brand};
use domain::clock::{Clock, SystemClock, local_moment};
use domain::event::RunEvent as Happened;
use shell::Desktop;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{RunEvent, Url};
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;

#[cfg(target_os = "macos")]
use cli::told_to_end;
/// Windows ends a program with a window without telling it.
#[cfg(not(target_os = "macos"))]
use std::future::pending as told_to_end;

/// A message of the system, for the time before there is a window.
pub fn tell(text: &str) {
    tracing::error!("{text}");
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(&brand().name).set_description(text).show();
}

/// macOS will ask whether this version may read the keys that an older one has kept, and it does not say why.
fn announce_question() {
    let name = &brand().name;
    let about = format!(
        "This is a new version of {name}. macOS now asks once whether it may use the API keys you have saved, and wants the password of this Mac for that. Choose \"Allow\".\n\nIf you choose \"Deny\", your keys stay where they are, and {name} asks again at its next start."
    );
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Info).set_title(name).set_description(about).show();
}

/// The data cannot be read any more. Offers the newest backup in its place. False: the user does not want it.
fn offer_backup(data: &Path) -> Result<bool, String> {
    let Some(newest) = backup::newest_good(data) else { return Ok(false) };
    let made = local_moment(newest.made_at, SystemClock.now());
    let chats = if newest.conversations == 1 { "1 chat".into() } else { format!("{} chats", newest.conversations) };
    let answer = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title(&brand().name)
        .set_description(format!(
            "The app's data is damaged and cannot be opened.\n\nBring back the backup from {made}, with {chats}? \
             The damaged files are kept in a folder of their own."
        ))
        .set_buttons(rfd::MessageButtons::OkCancelCustom("Bring it back".into(), "Cancel".into()))
        .show();
    let yes = match answer {
        rfd::MessageDialogResult::Ok => true,
        rfd::MessageDialogResult::Custom(text) => text == "Bring it back",
        _ => false,
    };
    if yes {
        backup::plan(data, &newest.path).map_err(|e| e.to_string())?;
    }
    Ok(yes)
}

struct Wishes {
    data: PathBuf,
    /// Starts without a window, only with the icon beside the clock.
    background: bool,
    /// Only takes away what the app left in the system, and ends. Some: also the keys, or not.
    clean_up: Option<bool>,
}

fn wishes() -> Result<Wishes, String> {
    let mut out = Wishes { data: usual_folder(), background: false, clean_up: None };
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "--background" => out.background = true,
            "--clean-up" => out.clean_up = Some(false),
            "--with-keys" if out.clean_up.is_some() => out.clean_up = Some(true),
            "--data" => out.data = args.next().map(PathBuf::from).ok_or("After --data comes a folder.")?,
            other => return Err(format!("\"{other}\" is not known. There are --data FOLDER and --background.")),
        }
    }
    Ok(out)
}

/// The engine with the address of its window. No engine: another program has it open and lets us in.
async fn open_engine(
    data: &Path,
    shell: Arc<Desktop>,
    quietly: bool,
) -> Result<Option<(Option<(Arc<App>, JoinHandle<()>)>, String)>, String> {
    for _ in 0..40 {
        match App::usual(data.into(), shell.clone(), cfg!(debug_assertions)).await {
            Ok(app) => {
                // Before anybody can know that the app is open, or somebody who ends it right away leaves a note behind that
                // says it still is.
                let told_to_end = tokio::spawn(told_to_end());
                let address = api::open(&app, Arc::new(pages::Carried), 0).await;
                return match address {
                    Ok(address) => Ok(Some((Some((app, told_to_end)), address))),
                    Err(e) => Err(format!("The app cannot open an address on this computer: {e}")),
                };
            }
            Err(StartError::AlreadyOpen(_)) => {}
            Err(StartError::Damaged(why)) => {
                if offer_backup(data)? {
                    continue;
                }
                return Err(format!(
                    "The app's data is damaged and cannot be opened ({why}).\n\nIf you have a backup in another place, \
                     this command brings it back:\n{} restore FILE",
                    brand().slug
                ));
            }
            Err(e) => return Err(e.to_string()),
        }
        if quietly {
            return Ok(None);
        }
        match knock(data).await {
            Some(true) => return Ok(None),
            Some(false) => {
                if let Some((address, token)) = where_open(data) {
                    return Ok(Some((None, format!("{address}/#{token}"))));
                }
            }
            // It is just starting, or just ending.
            None => {}
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let place = if cfg!(target_os = "macos") { "Activity Monitor" } else { "Task Manager" };
    Err(format!("{} is open already, but it does not answer. End it in the {place} and start it again.", brand().name))
}

/// Tells the user about what happens while they are in another window.
async fn watch(app: Arc<App>, desktop: Arc<Desktop>, handle: tauri::AppHandle) {
    let mut next = app.desk.hub.watch(None).next;
    loop {
        let item = tokio::select! {
            _ = app.stop.cancelled() => return,
            item = next.recv() => item,
        };
        let calls = match item {
            Ok(item) => {
                matches!(item.envelope.event, Happened::ApprovalRequested { .. } | Happened::RunCompleted { .. })
            }
            // Too much happened at once, so something may have been missed. The next event counts again.
            Err(RecvError::Lagged(_)) => false,
            Err(RecvError::Closed) => return,
        };
        if calls && app.desk.settings.get().desktop.call {
            let desktop = desktop.clone();
            let _ = handle.run_on_main_thread(move || desktop.call());
        }
    }
}

fn start() -> Result<i32, String> {
    let wishes = wishes()?;
    if let Some(keys) = wishes.clean_up {
        // The uninstaller waits for this, so no message may stand in its way.
        return Ok(system::clean_up(keys).is_err().into());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| e.to_string())?;
    let desktop = Arc::new(Desktop::default());
    #[cfg(target_os = "macos")]
    system::tidy();
    if api::will_ask_for_keys(&brand().identifier) {
        announce_question();
    }
    let Some((engine, address)) = runtime.block_on(open_engine(&wishes.data, desktop.clone(), wishes.background))?
    else {
        return Ok(0);
    };
    let (engine, told_to_end) = engine.unzip();
    let address: Url = address.parse().map_err(|e| format!("{address}: {e}"))?;
    tauri::async_runtime::set(runtime.handle().clone());
    let background = wishes.background && engine.is_some();
    desktop.away.store(background, Ordering::Relaxed);
    let builder = tauri::Builder::default().manage(desktop.clone()).on_menu_event(|a, e| Desktop::chosen(a, &e));
    // In the background it must not take the keyboard from the app that is in front.
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu::make).activate_ignoring_other_apps(!background);
    #[allow(unused_mut)]
    let mut app =
        builder.build(tauri::generate_context!()).map_err(|e| format!("The window could not be prepared: {e}"))?;
    // Right away: at the very first start it can take seconds until there is a window.
    behind::protect();
    desktop.knows(app.handle().clone(), engine.clone(), address, &wishes.data);
    if let Some(engine) = &engine {
        tracing::info!("the desktop window of {} {VERSION}", brand().name);
        runtime.spawn(watch(engine.clone(), desktop.clone(), app.handle().clone()));
    }
    // The usual end, and not a sudden one, also when somebody ends it from a terminal.
    if let Some(told_to_end) = told_to_end {
        let handle = app.handle().clone();
        runtime.spawn(async move {
            let _ = told_to_end.await;
            handle.exit(0);
        });
    }
    #[cfg(target_os = "macos")]
    let _fast = awake::Awake::at_full_speed();
    // Not in the Dock, until its window comes.
    #[cfg(target_os = "macos")]
    if background {
        app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    }
    let code = app.run_return({
        let (desktop, engine, inside) = (desktop.clone(), engine.clone(), runtime.handle().clone());
        move |_, event| match event {
            RunEvent::Ready => {
                if background {
                    desktop.icon(true);
                } else {
                    desktop.bring();
                }
                if let Some(engine) = &engine {
                    api::Shell::dress(&*desktop, &engine.desk.settings.get());
                }
                // The web part has brought some of its own.
                behind::protect();
            }
            RunEvent::MainEventsCleared => desktop.look_at_frame(),
            // A click on the app in the Dock, or somebody opens it once more.
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => desktop.bring(),
            // The end, also when Windows shuts down or an installer wants the files. Then nothing below is reached.
            RunEvent::Exit => {
                desktop.keep_frame();
                if let Some(engine) = &engine {
                    let _inside = inside.enter();
                    engine.close();
                }
            }
            // In the background there may be no window at all, and that is no reason to end.
            RunEvent::ExitRequested { code: None, api, .. } if desktop.away.load(Ordering::Relaxed) => {
                api.prevent_exit()
            }
            _ => {}
        }
    });
    // Tool servers and answers on their way get a moment to end well.
    runtime.shutdown_timeout(Duration::from_millis(1_500));
    let new = desktop.setup.get().map(|setup| system::install(setup, &wishes.data));
    if let Some(Err(e)) = &new {
        // This version starts once more and says that the new one is not here.
        tracing::error!("the new version could not be put in the place of this one: {e}");
    }
    if desktop.again.load(Ordering::Relaxed) || matches!(new, Some(Err(_))) {
        let same = std::env::args_os().skip(1).filter(|a| a != "--background").collect();
        system::start_again(same)
            .map_err(|e| format!("The app could not start again by itself: {e}. Please start it once more."))?;
    }
    Ok(code)
}

fn main() -> ExitCode {
    // The app started itself a second time, with administrator rights, to run programs for the user. Then that is all it does.
    if let Some(code) = api::help_if_asked() {
        return ExitCode::from(code);
    }
    #[cfg(target_os = "macos")]
    if let Some(code) = system::other_work() {
        return code;
    }
    std::panic::set_hook(Box::new(|info| {
        tracing::error!("the app made a mistake: {info}");
        eprintln!("{info}");
    }));
    match std::panic::catch_unwind(start) {
        Ok(Ok(code)) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Ok(Err(message)) => {
            tell(&message);
            ExitCode::FAILURE
        }
        Err(_) => {
            tell("The app made a mistake and has to end. What happened is in its log.");
            ExitCode::FAILURE
        }
    }
}
