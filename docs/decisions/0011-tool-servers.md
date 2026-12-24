# 11. Tool servers from outside (Model Context Protocol)

2026-12-24

**Context.** Many programs offer their tools through MCP. Such a server is somebody else's program that runs with the user's rights, or somebody else's address that gets what models write. Its descriptions are read by models. The protocol changed a lot in 2026 (no handshake any more), and most servers still speak an older version.

**Decision.**

- An own small client, `crates/mcp`, for the version of 2026-07-28 and the four before it, over pipes and over HTTP. It uses the process code and the HTTP library that are here already.
- A server is greeted in one way at a time. The new greeting comes first. The old one follows when the new one is refused or stays unanswered for 15 seconds, and then its answer counts. The version a server spoke the last time is tried first.
- Nothing is started or reached before the user has seen exactly what it is: the resolved path of the program, its arguments, folder and variables, or the address. The yes is stored with a hash of all that, and any change needs a new one. Shells are refused, because a yes to a shell is a yes to everything.
- Its tools pass the same gate as all others: written down first, asked about, limited in time and size, marked as text from outside. What a server says about its tools makes a question stricter by itself, and milder only when the user says that they believe this server.
- A new or changed tool is not offered to models before the user has looked at it.
- In strict free mode a server is used only when the user has said that it costs nothing. The app cannot see that.
- Models get a server's tools when its name is said, when they ask for them, or always if the user wants that, because descriptions of tools cost allowance with every request.
- Values of secret variables and headers are in the credential manager. The database knows only their names.

**Consequences.** Signing in through a web page (OAuth) does not work yet, a token as a header does. The transport of the first generation (HTTP with SSE) and servers that ask questions back during a call are refused with a clear message. Prompts and resources of servers are not used.

One lesson is worth keeping: a server that knows both ways switches to its older mode when it hears the old greeting after the new one. A client that says both and takes the first answer then works with the wrong list of tools. We saw it with a program that started slowly.

**Tried with** the protocol authors' own `server-everything` 2.5.0 (as a program, through npx and over HTTP) and `server-filesystem` 2.5.0, on 2026-12-24. Servers that need an account were not tried.
