//! The product's name. It comes from config/brand.json and is written nowhere else in the engine.

use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Brand {
    pub name: String,
    pub slug: String,
    pub tagline: String,
    pub about: String,
    /// The name of the app's own folder, and of the app in Windows.
    pub identifier: String,
    pub website: String,
    /// Where its own code is. The licence wants that everybody who uses the app can find it.
    pub source: String,
    /// Where the note about the newest version is, and the public half of the key it is signed with. Whoever publishes the
    /// app under another name needs a key of their own. Without one the app does not look for new versions.
    pub updates: String,
    pub update_key: String,
    pub licence: String,
}

static BRAND: LazyLock<Brand> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../config/brand.json")).expect("config/brand.json is part of the build")
});

pub fn brand() -> &'static Brand {
    &BRAND
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::brand;

    /// Tauri and the lines for installing cannot read the name from there, so scripts/brand.mjs writes it into them.
    #[test]
    fn the_installer_has_the_same_name() {
        let conf = include_str!("../../../apps/desktop/src-tauri/tauri.conf.json");
        let conf: serde_json::Value = serde_json::from_str(conf).unwrap();
        for name in [&conf["productName"], &conf["mainBinaryName"]] {
            assert_eq!(name, brand().name.as_str(), "run: node scripts/brand.mjs");
        }
        assert_eq!(conf["identifier"], brand().identifier.as_str());
        assert_eq!(conf["bundle"]["shortDescription"], brand().about.as_str());
        assert_eq!(conf["bundle"]["homepage"], brand().website.as_str());
        let repo = brand().source.replace("https://github.com/", "");
        let windows = include_str!("../../../scripts/install.ps1");
        let mac = include_str!("../../../scripts/install.sh");
        for (line, part) in [
            (windows, format!("irm {}win | iex\n", brand().website)),
            (windows, format!("$name = '{}'", brand().name)),
            (windows, format!("$repo = '{repo}'\n")),
            (mac, format!("curl -fsSL {}mac | sh\n", brand().website)),
            (mac, format!("\nname='{}'", brand().name)),
            (mac, format!("\nid='{}'\n", brand().identifier)),
            (mac, format!("\nrepo='{repo}'\n")),
        ] {
            assert!(line.contains(&part), "{part} is missing, run: node scripts/brand.mjs");
        }
        // A shell on a Mac cannot run a file with the line ends of Windows.
        assert!(!mac.contains('\r'), "scripts/install.sh has to keep its line ends");
        let slug = &brand().slug;
        assert!(slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{slug} is a command");
    }
}
