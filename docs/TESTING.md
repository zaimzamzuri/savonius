# Tests

```
cargo test --locked                               the engine. No keys, no internet
cargo clippy --locked --all-targets
cargo test --locked -p desktop                    the desktop program, needs the system's web view

cd apps/desktop
npm run check                                     types of the window
npm test                                          the logic of the window
```

## How it is tested

- **Rules** are plain functions with plain values: what is free, when an allowance starts again, which state may follow which.
- **Everything with a provider** runs against `crates/mock`, a small server on this computer that speaks the real protocol. A test tells it what to do: answer, cut the line in mid-sentence, send broken tool calls, ask for a pause, stay silent, report a cost.
- **Time** is a dependency. Tests set the clock and jump over midnight, a week or the end of a promotion.
- **The browser of agents** is tried with the Edge or Chrome of the computer, on pages that the test serves itself. `TEST_BROWSER` names another one. Without any, these tests say so and end.
- **Crashes** are acted out by starting the engine again on the same data.
- **Every fault that was fixed** has a test that would have caught it.
- **The documents too:** links must lead somewhere, commands must exist, and the example profile must load.

## Where to find what

| | Tests |
|---|---|
| What providers send | `providers/tests/wire.rs`, both adapters against the stand-in |
| Allowances | `engine/quota_tests.rs`, `domain/quota.rs`, `domain/cost.rs`, `engine/gateway_tests.rs` |
| Choosing a model | `engine/router_tests.rs`, `engine/gateway_tests.rs` |
| Tools | next to each tool in `tools/src`, `tools/browser/tests.rs`, `engine/toolbox_tests.rs`, `engine/agent_tests.rs` |
| Teams | `engine/modes_tests.rs`, `engine/runs_tests.rs`, `engine/tasks.rs` |
| Safety | `api/tests/doors.rs`, `engine/registry_tests.rs`, `engine/servers_tests.rs`, `engine/backup_tests.rs`, `domain/redact.rs`, `api/log.rs`, `tools/path.rs`, `tools/web.rs`, `tools/browser/gate.rs` |
| Real providers | *Full check* in the app or `savonius try` |

## Tests with real providers

They use your allowance, so nothing starts them by itself. Connect an account, then:

```
savonius try               all connected accounts
savonius try openrouter    one provider
```

At most four small questions for each account, on free models only and with all rules about money in force: an answer in pieces, a tool there and back, a fixed format. The result stays visible under *Providers*.

After such a check, write its date and outcome into [the status](IMPLEMENTATION_STATUS.md). Until then an adapter is called "implemented, awaiting credentials".

## Checks of the window and the installer

The pages are also checked in a hidden browser, with a stand-in provider: every page in the light and the dark theme, contrast of all texts, keyboard, narrow windows, and the whole way of a job with tools and a team. The installer is tried on a Windows desktop nobody sees: install, start, update over an older version with data, remove with and without data. These scripts are not part of the repository yet.

The installer has a second test, and that one is here: `scripts/try-install.ps1`. It refuses a download that was changed, installs, opens the app, asks a question in the terminal, updates, and removes everything again.

## On every change

GitHub runs all tests of this page on a fresh Windows with Microsoft's compiler ([ci.yml](../.github/workflows/ci.yml)), builds the installer, and puts it through `try-install.ps1`. A release goes out only when all of it passed ([release.yml](../.github/workflows/release.yml)). Afterwards the app is installed from the website in one line, like a user would do it.
