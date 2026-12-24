# Status

Updated on 24 December 2026, version 0.1.0, the first release.

**In one sentence:** everything that was planned for the first version is built and tested against stand-ins, but no provider has been tried with a real account, so the app must not be called "fully integrated" yet.

## Finished

| Milestone | What there is |
|---|---|
| 0 Foundation | Rust workspace, SQLite with migrations, settings, log, practice provider, [decisions](decisions/README.md) |
| 1 Basic inference | One format for messages, two protocols (Chat Completions, Gemini), answers in pieces, keys in the Windows Credential Manager |
| 2 Quota engine | Every allowance held before a request and settled after it, in every kind of time window, strict free mode, pauses after refusals |
| 3 Providers | Profiles for all eleven. **Implemented, awaiting credentials**, see below |
| 4 Routing | Reasons first, then points, no model call to choose a model, an explanation for every choice, other providers of the same model as a way out |
| 5 Tools | 48 tools with checked arguments, permissions, a ledger that is written before a tool starts, a way back for changed files. The browser tools were tried with Edge and Chrome, on test pages and on public ones |
| 6 Teams | Plans with dependencies, agents side by side in a copy of the project, a check by another line of models, repairs, one question at the end |
| 7 Context and recovery | A budget for every request, project search, notes, summaries, going on after a crash or an empty allowance without doing anything twice |
| 8 Window | Chat, Projects, Agent runs, Models, Providers, Tools, Playground, Benchmarks, Usage, Settings, all on the real engine |
| 9 Interface for other programs | OpenAI's Chat Completions with tools and answers in pieces, its own keys, the same money rules; a command line; tool servers (MCP) |
| 10 Benchmarks | 36 tests with fixed rules, their own budget, results that move the starting guesses |
| 11 Packaging and release | An installer, one line to install and update, builds on GitHub, a public repository under the AGPL-3.0, [the website](https://zaimzamzuri.my/savonius/) |

## Packaging and release

| | |
|---|---|
| Windows installer | Works: install, start, update over an older version with its data, remove with and without data. Not signed |
| One line | Downloads the newest installer, compares its SHA-256, installs it for the user, opens the app. It refuses a changed download and an app that is open |
| Fresh Windows | Every build is installed, opened, updated and removed on a fresh Windows Server 2025 at GitHub. A fresh Windows 10 or 11 was not tried yet |
| Settings and database from older versions | Migrations run in one step after a copy of the database was made. Unknown or missing settings do not stop the start |
| Backup, bringing back, chats as text | Finished. A file from another computer brings everything along except what was allowed there |
| Review of the code | Three reviews, for money, for safety and for the browser of agents, all by AI models that had not written the code. What they found is fixed, with tests. No person outside of the project has reviewed it |
| Where the files come from | GitHub builds them from the public code, with a checksum and a [proof of origin](https://docs.github.com/en/actions/concepts/security/artifact-attestations) |

## Providers: what was really checked

"Pages" means that the public pages and, where there is one without a key, the public model list were read on 23 December 2026. "Account" means a check with a real key.

| Provider | Pages | Account | State |
|---|---|---|---|
| OpenRouter | yes | never | Implemented, awaiting credentials |
| Groq | yes | never | Implemented, awaiting credentials |
| Google AI Studio | yes, exact limits only visible after signing in | never | Implemented, awaiting credentials |
| Kenari | yes | never | Implemented, awaiting credentials |
| Inferaft | yes | never | Implemented, awaiting credentials |
| dl.new | yes | never | Implemented, awaiting credentials |
| Experiential Labs | yes | never | Implemented, awaiting credentials |
| NVIDIA NIM | yes, it publishes no limit | never | Implemented, awaiting credentials. Off by default |
| NovAI | yes, its pages disagree about money | never | Implemented, awaiting credentials |
| AIHubMix | yes | never | Implemented, awaiting credentials |
| LLM Gateway | yes, no free model at the moment | never | Implemented, awaiting credentials |

What the offers are worth stands in [PROVIDERS.md](PROVIDERS.md). There are no benchmark results of real models either.

**You can help with this.** Connect an account, press *Full check* (or run `savonius try`), and [tell us](https://github.com/zaimzamzuri/savonius/issues/new/choose) what it said. It asks at most four small questions, on free models only. Never post your key.

## Remaining

1. A check of every provider with a real key. Each result goes into the table above with its date.
2. Updates from inside the app.
3. The checks of the window in the repository.

What comes after that is in the [roadmap](ROADMAP.md).

## Known faults and limits

No fault is known that is not fixed. These limits are:

- The installer is not signed, so Windows warns before it runs.
- The first start after installing can take a few seconds longer, because the virus scanner looks at the new program.
- Where Windows' *Controlled folder access* is on, projects in Documents, Pictures and similar folders cannot be changed until the app is allowed there. The app says so.
- Only Windows is supported. The code avoids what only Windows has, but it was never built on another system, and there is no safe place for keys there yet.
- Tool servers that need a sign-in page (OAuth) or ask back during a call do not work yet.
- The browser tools give models the page as text. The picture of a page is only for the user. What the app cannot recognise on a page stands in [Security](SECURITY.md).
- Not tried by hand: a click on the icon beside the clock (its menu commands were tried), opening a link in the everyday browser, and saving a file from inside the desktop window (it works in Chrome).

## Blockers

Real checks need keys from people who have an account at a provider. Nothing else in the code waits for them.

## Tests last executed

On 24 December 2026, on Windows 11 with Rust 1.100 and Node.js 26.2, and by GitHub on Windows Server 2025 with Microsoft's compiler:

| | |
|---|---|
| `cargo test --locked` | 456 passed, 0 failed |
| `cargo test --locked -p desktop` | 5 passed |
| `cargo clippy --locked --all-targets`, also for the desktop program | nothing to report |
| `npm run check`, `npm test` | types are right, 21 passed |

The four tests that Cargo calls "ignored" are not skipped checks: they are small servers that other tests start.

## Next recommended action

Connect OpenRouter and Groq with real keys, run *Full check* on both, and write the outcome into the table above.
