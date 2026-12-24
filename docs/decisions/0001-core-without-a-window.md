# 1. The core knows nothing about the window; the window speaks HTTP

2026-12-23

**Context.** The plan asks for a core that does not depend on Tauri or React, an HTTP interface for other programs, and a desktop app. Tauri offers its own way to call Rust from the window.

**Decision.** The engine is a library. `api` puts an HTTP interface over it: `/api/*` for the window, on a random port of this computer with a random key for each start, and `/v1/*` for other programs on a port of its own that is off until the user switches it on. The window is a web page that uses `/api/*`. One stream of server-sent events carries everything that happens. The Tauri shell only opens the window.

**Why not Tauri's own calls?** They only exist inside of Tauri. With HTTP the same window runs in a browser (`serve`), can be tested without a desktop, and a crash of one side does not take the other along.

**Consequences.** A web page in the user's browser could try to reach the port. So every request needs the key of this start, `Host` must be a loopback name, `Origin` must be the page itself, and no cross-origin headers are ever sent.
