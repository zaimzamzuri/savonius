//! What only a program on the desktop can do: a window, an icon beside the clock, the system's folder chooser.

use crate::awake::Awake;
use crate::frame::{Area, Frame};
use crate::{behind, system};
use api::{App, Shell};
use domain::brand::brand;
use engine::settings::Settings;
use futures_util::future::{BoxFuture, FutureExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::utils::config::Color;
use tauri::webview::{NewWindowResponse, PermissionKind, PermissionResponse};
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Theme, Url, UserAttentionType, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

const WINDOW: &str = "main";
const ICON: &str = "beside-the-clock";
/// The colours of the page's background, so that no white flash comes before it.
const DAY: Color = Color(0xf3, 0xf6, 0xf5, 0xff);
const NIGHT: Color = Color(0x0c, 0x11, 0x10, 0xff);

/// The program around the engine. It is made first, and learns about the engine and the window when they are there.
#[derive(Default)]
pub struct Desktop {
    handle: OnceLock<AppHandle>,
    /// None inside: the engine belongs to another program, and this one is only a window to it.
    engine: OnceLock<Option<Arc<App>>>,
    address: OnceLock<Url>,
    data: OnceLock<PathBuf>,
    frame: Mutex<Option<Frame>>,
    /// When the user was last asked whether the window may close although something is at work.
    asked: Mutex<Option<Instant>>,
    /// The window is closed and the app goes on.
    pub away: AtomicBool,
    /// The window was moved or changed its size, and nobody has looked at it since.
    moved: AtomicBool,
    /// After its end the program starts once more.
    pub again: AtomicBool,
    /// After its end this installer puts a new version in its place.
    pub setup: OnceLock<PathBuf>,
    /// There as long as Windows must not put the computer to sleep.
    awake: Mutex<Option<Awake>>,
}

impl Shell for Desktop {
    fn pick_folder(&self) -> Option<BoxFuture<'static, Option<PathBuf>>> {
        let dialog = rfd::AsyncFileDialog::new().set_title("Choose a folder").set_parent(&self.window()?);
        let choice = dialog.pick_folder();
        Some(async move { choice.await.map(|f| f.path().to_path_buf()) }.boxed())
    }

    fn is_desktop(&self) -> bool {
        true
    }

    fn show(&self) -> bool {
        let Some(handle) = self.handle.get() else { return false };
        // Windows and icons belong to the first thread.
        handle
            .run_on_main_thread({
                let handle = handle.clone();
                move || handle.state::<Arc<Desktop>>().bring()
            })
            .is_ok()
    }

    fn leave(&self, stay: bool) {
        let Some(handle) = self.handle.get().cloned() else { return };
        let _ = handle.clone().run_on_main_thread(move || {
            let me = handle.state::<Arc<Desktop>>();
            if stay { me.go_away() } else { me.end() }
        });
    }

    fn restart(&self) -> bool {
        self.again.store(true, Ordering::Relaxed);
        self.end_soon()
    }

    fn cannot_update(&self) -> Option<&'static str> {
        (!system::is_installed())
            .then_some("This copy was not put here by the installer. Get the new version from the website.")
    }

    fn install(&self, setup: PathBuf) -> Result<(), String> {
        if system::line_is_busy() {
            return Err("The command line is still at work in a terminal. End it there and try again.".into());
        }
        if !self.end_soon() {
            return Err("The app is still starting. Try again in a moment.".into());
        }
        let _ = self.setup.set(setup);
        Ok(())
    }

    fn dress(&self, settings: &Settings) {
        let Some(handle) = self.handle.get().cloned() else { return };
        let (look, desktop) = (settings.look.clone(), settings.desktop.clone());
        let _ = handle.clone().run_on_main_thread(move || {
            let me = handle.state::<Arc<Desktop>>();
            if let Some(window) = me.window() {
                let _ = window.set_theme(theme(&look.theme));
                paint(&window);
            }
            me.icon(desktop.stay || me.away.load(Ordering::Relaxed));
        });
        if let Some(data) = self.data.get()
            && let Err(e) = system::autostart(settings.desktop.autostart, data)
        {
            tracing::warn!("the start together with Windows could not be changed: {e}");
        }
        if let Err(e) = system::terminal(settings.desktop.terminal) {
            tracing::warn!("the command line could not be put into the PATH, or taken out of it: {e}");
        }
    }

    fn stay_awake(&self, yes: bool) {
        let mut awake = self.awake.lock().unwrap();
        *awake = match awake.take() {
            now if !yes => {
                drop(now);
                None
            }
            Some(now) => Some(now),
            None => Awake::new()
                .inspect_err(|e| tracing::warn!("Windows may put the computer to sleep in the middle of work: {e}"))
                .ok(),
        };
    }
}

fn theme(name: &str) -> Option<Theme> {
    match name {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    }
}

fn paint(window: &WebviewWindow) {
    let dark = window.theme().is_ok_and(|t| t == Theme::Dark);
    let _ = window.set_background_color(Some(if dark { NIGHT } else { DAY }));
}

/// The window never leaves the app's own address. Whatever else a link leads to opens in the user's browser.
fn stays_here(url: &Url, home: &Url) -> bool {
    url.origin() == home.origin() || url.as_str() == "about:blank"
}

fn open_outside(url: &Url) {
    if matches!(url.scheme(), "http" | "https")
        && let Err(e) = api::outside::show(url.as_str(), true)
    {
        tracing::warn!("a link could not be opened: {e}");
    }
}

/// The user was asked so long ago whether the window may close, and now it is closed again. Whether to ask, and whether to
/// note this moment (true), to forget the last one (false), or to leave it (None).
fn second_time(asked: Option<Duration>) -> (bool, Option<bool>) {
    match asked {
        // A double click, or a program that closes everything it finds here, one after the other. That is one wish.
        Some(ago) if ago < Duration::from_millis(700) => (true, None),
        Some(ago) if ago < Duration::from_secs(20) => (false, Some(false)),
        _ => (true, Some(true)),
    }
}

impl Desktop {
    pub fn knows(&self, handle: AppHandle, engine: Option<Arc<App>>, address: Url, data: &Path) {
        let _ = self.handle.set(handle);
        let _ = self.address.set(address);
        let _ = self.data.set(data.into());
        *self.frame() = engine.as_ref().and_then(|a| a.desk.db.setting::<Frame>("window").ok().flatten());
        let _ = self.engine.set(engine);
    }

    fn frame(&self) -> std::sync::MutexGuard<'_, Option<Frame>> {
        self.frame.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn engine(&self) -> Option<&Arc<App>> {
        self.engine.get()?.as_ref()
    }

    /// The page gets its answer first. False: the program is not that far yet.
    fn end_soon(&self) -> bool {
        let Some(handle) = self.handle.get().cloned() else { return false };
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            let _ = handle.clone().run_on_main_thread(move || handle.state::<Arc<Desktop>>().end());
        });
        true
    }

    fn window(&self) -> Option<WebviewWindow> {
        self.handle.get()?.get_webview_window(WINDOW)
    }

    /// Shows the window, and makes it if there is none yet.
    pub fn bring(&self) {
        self.away.store(false, Ordering::Relaxed);
        let window = match self.window() {
            Some(window) => window,
            None => match self.make() {
                Ok(window) => window,
                Err(e) => return crate::tell(&format!("The window could not be opened: {e}")),
            },
        };
        let _ = window.show();
        if window.is_minimized().unwrap_or(false) {
            let _ = window.unminimize();
        }
        let _ = window.set_focus();
        self.icon(self.engine().is_some_and(|a| a.desk.settings.get().desktop.stay));
    }

    fn make(&self) -> tauri::Result<WebviewWindow> {
        let handle = self.handle.get().expect("the app is there before its window");
        let home = self.address.get().expect("the engine is open before the window").clone();
        let look = self.engine().map(|a| a.desk.settings.get().look.clone()).unwrap_or_default();
        let here = home.clone();
        let mut builder = WebviewWindowBuilder::new(handle, WINDOW, WebviewUrl::External(home))
            .title(&brand().name)
            .inner_size(1280.0, 840.0)
            .min_inner_size(680.0, 480.0)
            .center()
            .prevent_overflow()
            .visible(false)
            .theme(theme(&look.theme))
            .background_color(if look.theme == "light" { DAY } else { NIGHT })
            // The page takes files itself.
            .disable_drag_drop_handler()
            .zoom_hotkeys_enabled(true)
            // Nothing that is typed here, such as a key, is kept by the browser part.
            .general_autofill_enabled(false)
            .on_navigation(move |url| {
                let stays = stays_here(url, &here);
                if !stays {
                    open_outside(url);
                }
                stays
            })
            .on_new_window(|url, _| {
                open_outside(&url);
                NewWindowResponse::Deny
            })
            .on_document_title_changed(|window, title| {
                let _ = window.set_title(&title);
            })
            // Only the app's own page is ever shown here, and it listens only after a click on its microphone.
            .on_permission_request(|_, kind| match kind {
                PermissionKind::ClipboardRead => PermissionResponse::Default,
                PermissionKind::Microphone => PermissionResponse::Allow,
                _ => PermissionResponse::Deny,
            });
        if let Some(data) = self.data.get() {
            builder = builder.data_directory(data.join("webview"));
        }
        #[cfg(windows)]
        {
            builder = builder.window_classname(behind::OWN);
        }
        let window = builder.build()?;
        paint(&window);
        self.place(&window);
        window.on_window_event({
            let (handle, window) = (handle.clone(), window.clone());
            move |event| handle.state::<Arc<Desktop>>().happened(&window, event)
        });
        Ok(window)
    }

    /// Puts the window where it was the last time.
    fn place(&self, window: &WebviewWindow) {
        let Some(frame) = *self.frame() else { return };
        let screens: Vec<Area> = window
            .available_monitors()
            .unwrap_or_default()
            .iter()
            .map(|m| m.work_area())
            .map(|a| Area { x: a.position.x, y: a.position.y, width: a.size.width, height: a.size.height })
            .collect();
        if !frame.is_within_reach(&screens) {
            return;
        }
        // Twice, because a window that arrives on a screen that is enlarged differently is given another size. That may
        // happen at the first step, or only when the new size makes it belong to the other screen.
        for _ in 0..2 {
            let _ = window.set_position(PhysicalPosition::new(frame.x, frame.y));
            let _ = window.set_size(PhysicalSize::new(frame.width, frame.height));
        }
        if frame.full {
            let _ = window.maximize();
        }
    }

    fn happened(&self, window: &WebviewWindow, event: &WindowEvent) {
        match event {
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => self.moved.store(true, Ordering::Relaxed),
            WindowEvent::Focused(false) => self.keep_frame(),
            WindowEvent::Focused(true) => {
                let _ = window.request_user_attention(None);
            }
            WindowEvent::ThemeChanged(_) => paint(window),
            WindowEvent::CloseRequested { api, .. } => {
                self.keep_frame();
                let stays = self.engine().is_some_and(|a| a.desk.settings.get().desktop.stay);
                if stays {
                    api.prevent_close();
                    self.go_away();
                } else if self.has_to_ask() {
                    api.prevent_close();
                    if let Some(engine) = self.engine() {
                        engine.desk.hub.changed("leaving");
                    }
                }
            }
            _ => {}
        }
    }

    /// Something is at work, waits for its allowance or can be asked from elsewhere, and the user has not been asked just
    /// now. Closing the window once more always closes it, even if the page cannot ask.
    fn has_to_ask(&self) -> bool {
        let Some(engine) = self.engine() else { return false };
        if engine.unfinished() == 0 && !engine.is_reached() {
            return false;
        }
        let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        let (ask, note) = second_time(asked.map(|t| t.elapsed()));
        if let Some(keep) = note {
            *asked = keep.then(Instant::now);
        }
        ask
    }

    /// Notes where the window is now. Not while it is moving: a window that is about to fill the screen says that it has
    /// moved before it says that it fills the screen, and its old place would be lost.
    pub fn look_at_frame(&self) {
        if !self.moved.swap(false, Ordering::Relaxed) {
            return;
        }
        let Some(window) = self.window() else { return };
        if window.is_minimized().unwrap_or(true) || !window.is_visible().unwrap_or(false) {
            return;
        }
        let full = window.is_maximized().unwrap_or(false);
        let mut frame = self.frame();
        if full {
            if let Some(frame) = frame.as_mut() {
                frame.full = true;
            }
            return;
        }
        if let (Ok(at), Ok(size)) = (window.outer_position(), window.inner_size()) {
            *frame = Some(Frame { x: at.x, y: at.y, width: size.width, height: size.height, full: false });
        }
    }

    pub fn keep_frame(&self) {
        self.look_at_frame();
        let (Some(frame), Some(engine)) = (*self.frame(), self.engine()) else { return };
        if engine.desk.db.setting::<Frame>("window").ok().flatten() != Some(frame)
            && let Err(e) = engine.desk.db.set_setting("window", &frame)
        {
            tracing::warn!("the place of the window could not be kept: {e}");
        }
    }

    fn go_away(&self) {
        self.away.store(true, Ordering::Relaxed);
        self.icon(true);
        if let Some(window) = self.window() {
            let _ = window.hide();
        }
        // The page lives on where nobody sees it, so it must not go on listening.
        if let Some(engine) = self.engine() {
            engine.desk.hub.changed("away");
        }
    }

    pub fn end(&self) {
        self.keep_frame();
        self.away.store(false, Ordering::Relaxed);
        if let Some(handle) = self.handle.get() {
            handle.exit(0);
        }
    }

    /// The icon beside the clock is there while it is needed, and only then.
    pub fn icon(&self, wanted: bool) {
        let Some(handle) = self.handle.get() else { return };
        let there = handle.tray_by_id(ICON).is_some();
        if wanted == there {
            return;
        }
        if !wanted {
            handle.remove_tray_by_id(ICON);
            return;
        }
        if let Err(e) = self.make_icon(handle) {
            tracing::warn!("the icon beside the clock could not be made: {e}");
            // Without it nobody could bring the window back.
            if self.away.swap(false, Ordering::Relaxed) {
                self.bring();
            }
        }
    }

    fn make_icon(&self, handle: &AppHandle) -> tauri::Result<()> {
        let name = &brand().name;
        let open = MenuItemBuilder::with_id("open", format!("Open {name}")).build(handle)?;
        let quit = MenuItemBuilder::with_id("quit", "Quit").build(handle)?;
        let menu = MenuBuilder::new(handle).item(&open).separator().item(&quit).build()?;
        let mut icon = TrayIconBuilder::with_id(ICON)
            .tooltip(name)
            .menu(&menu)
            .show_menu_on_left_click(false)
            .on_menu_event(|handle, event| {
                let me = handle.state::<Arc<Desktop>>();
                match event.id().as_ref() {
                    "open" => me.bring(),
                    _ if me.engine().is_some_and(|a| a.unfinished() > 0) => ask_to_end(handle.clone()),
                    _ => me.end(),
                }
            })
            .on_tray_icon_event(|icon, event| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } =
                    event
                {
                    icon.app_handle().state::<Arc<Desktop>>().bring();
                }
            });
        if let Some(image) = handle.default_window_icon() {
            icon = icon.icon(image.clone());
        }
        icon.build(handle)?;
        behind::protect();
        Ok(())
    }

    /// Something is done or has a question. If the user is elsewhere, the window blinks in the taskbar.
    pub fn call(&self) {
        let Some(window) = self.window() else {
            // The app was started in the background and has no window yet.
            return self.bring();
        };
        if self.away.swap(false, Ordering::Relaxed) {
            let _ = window.minimize();
            let _ = window.show();
        }
        if !window.is_focused().unwrap_or(false) {
            let _ = window.request_user_attention(Some(UserAttentionType::Critical));
        }
    }
}

/// The icon's own question, because there may be no window that could ask.
fn ask_to_end(handle: AppHandle) {
    const YES: &str = "Quit";
    tauri::async_runtime::spawn(async move {
        let answer = rfd::AsyncMessageDialog::new()
            .set_level(rfd::MessageLevel::Info)
            .set_title(&brand().name)
            .set_description(
                "Something is still at work. If you quit now, jobs stop where they are. You can let them go on after the \
                 next start.",
            )
            .set_buttons(rfd::MessageButtons::OkCancelCustom(YES.into(), "Cancel".into()))
            .show()
            .await;
        let yes = match answer {
            rfd::MessageDialogResult::Ok => true,
            rfd::MessageDialogResult::Custom(text) => text == YES,
            _ => false,
        };
        if yes {
            let _ = handle.clone().run_on_main_thread(move || handle.state::<Arc<Desktop>>().end());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_second_wish_closes_without_a_question() {
        let after = |ms| second_time(Some(Duration::from_millis(ms)));
        assert_eq!(second_time(None), (true, Some(true)));
        assert_eq!(after(0), (true, None));
        assert_eq!(after(400), (true, None));
        assert_eq!(after(900), (false, Some(false)));
        assert_eq!(after(19_000), (false, Some(false)));
        assert_eq!(after(21_000), (true, Some(true)));
    }

    #[test]
    fn the_window_stays_at_the_apps_own_address() {
        let home: Url = "http://127.0.0.1:51234/#token".parse().unwrap();
        for (url, here) in [
            ("http://127.0.0.1:51234/models?provider=groq", true),
            ("about:blank", true),
            ("http://127.0.0.1:51235/", false),
            ("https://127.0.0.1:51234/", false),
            ("http://localhost:51234/", false),
            ("https://example.com/", false),
            ("file:///C:/Windows/System32/calc.exe", false),
            ("data:text/html,<script>1</script>", false),
            ("blob:http://127.0.0.1:51234/1", true),
        ] {
            assert_eq!(stays_here(&url.parse().unwrap(), &home), here, "{url}");
        }
    }
}
