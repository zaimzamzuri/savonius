# 7. One way for every tool

2026-12-23

**Decision.** Built-in tools, tools of the engine (search index, other agents) and tools of MCP servers go the same way: exact name, arguments checked against the schema, a plan that changes nothing, the permissions, a line in the ledger, then the work, with a time limit and a size limit for the result. Programs start without a shell, so that a file name can never become a command.

Permissions of a project: look only; ask first; may change files; may work alone, which adds the project's own tests, checks and builds. Deleting, any other program, the web and lasting changes such as commits ask in every mode until the user has allowed exactly that, for the conversation, the project or everywhere. What is dangerous (pushing code, deleting whole folders, anything outside of the project) asks every time, whatever was allowed before. There is no mode that allows everything.

**Isolation.** Paths are resolved, including links and junctions, and must end inside of the project. Programs run in a Windows job object, so that stopping one stops its children too, and they do not get the environment of the app. This is not a sandbox: a program the user allows can do what the user can. The app says so.

**Consequences.** After a crash a call that was "requested" can be done, one that was "running" is only told as unknown and never repeated by itself.
