# 13. The desktop program and its installer

2026-12-24

**Context.** The engine must not know the window ([decision 1](0001-core-without-a-window.md)). A window needs a few things that a page in a browser cannot do: a folder chooser, an icon beside the clock, a place on the screen that it remembers, a start together with Windows.

**Decision.**

- The desktop program is small: it starts the engine and shows the address the engine serves in one window of the web part that Windows already has (WebView2). The page has no bridge into the program. What only a program can do goes through the `Shell` trait of the engine's interface, so the command line runs the same window in a browser.
- The address changes at every start, and a new secret stands behind its `#`. The page keeps it only for this window. So nothing that should last may be stored in the page: it goes to the engine.
- One program works on the data at a time, held by a lock on a file. A second start asks the first one to show its window. Calls to this computer never go through a proxy, which could read the secret.
- Closing the window asks only when something is at work. The user can let it go on in the background, with an icon beside the clock.
- The installer is made with NSIS, for one user, without administrator rights. It carries the command line too. The command line comes into the PATH only when the user switches that on.
- Removing the app closes it first and only then cleans up, so that "Cancel" loses nothing. Data and keys stay unless the user ticks the box.

**Alternatives.** Electron brings a whole browser of its own. Tauri's own calls between page and program would have made a second door besides HTTP. An MSI package needs administrator rights for the usual place.

**Consequences.** The installer is not signed yet, so Windows shows a warning at the first start. Without WebView2 (some old Windows 10) the installer has to download it. The window needs no build of its own for a browser: `serve --open` shows the same thing.
