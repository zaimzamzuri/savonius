//! The menu of the app at the top of a Mac's screen. Copying and pasting with the keys only works there when the menu has
//! these entries.

use domain::brand::{VERSION, brand};
use tauri::menu::{AboutMetadataBuilder, Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Result, Wry};

pub fn make(app: &AppHandle) -> Result<Menu<Wry>> {
    let name = &brand().name;
    let about = AboutMetadataBuilder::new()
        .name(Some(name))
        .version(Some(VERSION))
        .website(Some(&brand().website))
        .copyright(app.config().bundle.copyright.clone())
        .build();
    // Not the entry that macOS offers for this: that one ends the app at once, also when something is at work.
    let quit = MenuItemBuilder::with_id("quit", format!("Quit {name}")).accelerator("Cmd+Q").build(app)?;
    let own = SubmenuBuilder::new(app, name)
        .about(Some(about))
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .item(&quit)
        .build()?;
    let edit = SubmenuBuilder::new(app, "Edit").undo().redo().separator().cut().copy().paste().select_all().build()?;
    let step = |id: &str, text: &str, keys: &str| MenuItemBuilder::with_id(id, text).accelerator(keys).build(app);
    let view = SubmenuBuilder::new(app, "View")
        .item(&step("usual", "Actual Size", "Cmd+0")?)
        .item(&step("larger", "Zoom In", "Cmd+=")?)
        .item(&step("smaller", "Zoom Out", "Cmd+-")?)
        .separator()
        .fullscreen()
        .build()?;
    let window = SubmenuBuilder::new(app, "Window").minimize().maximize().separator().close_window().build()?;
    MenuBuilder::new(app).items(&[&own, &edit, &view, &window]).build()
}
