# 10. Building on a PC without Visual Studio

2026-12-23

**Context.** The first developer's PC has no Microsoft C++ build tools and little room on C:, and Windows' Controlled folder access keeps new programs from writing under Documents.

**Decision.** Rust with the GNU toolchain and w64devkit, all in one folder outside of the system PATH. The build folder is there too. `Cargo.lock` and formatting go through a copy that is brought back with tools the protection knows. Release builds come from GitHub Actions with the Microsoft toolchain, which is what Tauri recommends for Windows.

**Consequences.** Both toolchains are tested. The protection stays on, and the app explains it when it meets it on a user's PC.
