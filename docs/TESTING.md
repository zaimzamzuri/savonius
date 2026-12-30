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
- **Models on this computer** are acted out by a stand-in that speaks like llama-server, like the app's own server for MLX, or like those of OpenVINO, Strata and Betelgeuse, and that runs out of memory, never gets ready or ends in mid-answer when a test says so. The computer is made up as well, so the tests know a card of 12 GB on a machine that has none. No test loads a real model or downloads one by itself. Two do when they are asked to, see below.
- **Administrator rights** are acted out by a helper inside the test. One test, only on Windows, starts the real program as its own helper, just without the question of Windows. That question needs a person, see below.
- **New versions** are offered by a small server of the test, with a note that is signed by a key made only for tests.
- **The browser of agents** is tried with the Edge or Chrome of the computer, on pages that the test serves itself. `TEST_BROWSER` names another one. Without any, these tests say so and end.
- **The live view** is tried in the same way: its pictures point by point, the mouse, the keys, a finger, and clicks in the very moment in which a picture is made. What a browser rarely does, such as never answering, is tried with a browser that is none.
- **Speaking and listening** is tried with models that are none: a recording has its words written inside, and the stand-in reads them. In the window the sound is made of numbers, so a test knows to the piece where somebody speaks, pauses, coughs or interrupts.
- **Bots** talk to stand-ins that answer as the documentation of Telegram and Discord says. They keep messages, refuse what is too long or has a wrong form, ask for a pause and cut the line.
- **Other devices** come in through a stand-in for the command of Tailscale. It says what the real one would say, and leads to the door for as long as it runs. The device is a client that sends exactly what a browser would send, or what somebody would try who should not come in.
- **Finding by meaning** is tried with a stand-in that knows a few groups of words with the same meaning, such as shop, store, kedai and Laden. How well the real model finds things was measured, see below.
- **Long work** is done by a stand-in with so little room that it has to put steps away. The model is changed before a step, between steps, while a tool is at work, while an allowance is used up, and after a crash.
- **The user's other PCs** are several engines in one test, each with a door of its own at 127.0.0.1. Their models are the same stand-ins as above. They come and go, change their address, fall silent in mid-answer, and strangers knock with a wrong key or a line that was recorded. Nobody in the real network is asked.
- **Websites that the user works with by hand** are never opened by a test either. The test plays the user: it takes the text, and brings answers that are whole, broken off, too late, doubled or for another question. What would go to the network is counted, and has to be nothing.
- **Other programs** are played by requests in the shape that the official libraries send. They break off in mid-answer, read too slowly, ask twice, and ask for things that nobody here can do. The libraries themselves were tried by hand, see [the status](IMPLEMENTATION_STATUS.md#other-programs-and-websites-by-hand-what-was-really-checked).
- **Planned jobs** start by a clock that only the test moves: a minute, a night without the app, a month back. The files they compare are real ones, and so are the programs that write some of them.
- **Skills** lie in real folders and come out of real zip files, also out of some that want to write somewhere else or hide something. The programs in them really run. What a model gets of a skill is read in the requests that a stand-in receives.
- **Pictures and sounds** are made by a stand-in for both programs. It reads the same command, counts its steps in the same way, writes a real file, and can fail as the real ones do: no graphics card, too little memory, nothing at the end. Real models were tried by hand, see [the status](IMPLEMENTATION_STATUS.md#pictures-and-sounds-what-was-really-checked).
- **Videos** are a few lines of text that say what would be in them: how long they are, when somebody speaks, where a scene changes. A stand-in for FFmpeg reads the same command as the real one and makes such a file again. What a cut does to pictures and sound was tried with the real FFmpeg, see below.
- **Crashes** are acted out by starting the engine again on the same data.
- **Every fault that was fixed** has a test that would have caught it.
- **The documents too:** links must lead somewhere, commands must exist, and the example profile must load.

## Where to find what

| | Tests |
|---|---|
| What providers send | `providers/tests/wire.rs`, all three adapters against the stand-in |
| Allowances | `engine/quota_tests.rs`, `domain/quota.rs`, `domain/cost.rs`, `engine/gateway_tests.rs` |
| Choosing a model | `engine/router_tests.rs`, `engine/gateway_tests.rs` |
| Models on this computer | `local/src`, next to each part, `engine/local_models/tests.rs` |
| Web search | `tools/tavily.rs`, `engine/search_tests.rs` |
| Administrator rights | `tools/admin.rs`, `engine/admin_tests.rs`, `cli/tests/admin.rs` |
| New versions | `api/update.rs`, `api/tests/doors.rs` |
| Tools | next to each tool in `tools/src`, `tools/browser/tests.rs`, `engine/toolbox_tests.rs`, `engine/agent_tests.rs` |
| The live view | `tools/browser/view_tests.rs`, `tools/browser/site.rs`, `engine/live_tests.rs`, `api/tests/doors.rs`, `src/lib/pane.test.ts` and `src/lib/beside.test.tsx` of the window |
| Speaking and listening | `local/voice.rs`, `engine/local_models/voice.rs`, `api/tests/doors.rs`, and in the window `src/lib/ear.test.ts`, `src/lib/spoken.test.ts`, `src/lib/aloud.test.ts` and `src/lib/voice.test.tsx` |
| Chats through a messenger | `bots/src`, next to each part, `engine/away_tests.rs`, `engine/away/words.rs` |
| Other devices | `api/devices.rs`, `api/tailnet.rs`, `api/tests/away/mod.rs`, `src/lib/away.test.tsx` of the window |
| The user's other PCs | `link/src/tests.rs`, `engine/pcs/tests.rs`, `engine/router_tests.rs`, `api/tests/pcs/mod.rs`, `src/lib/pcs.test.tsx` of the window |
| The Brain | `engine/brain/tests.rs`, `engine/brain/meaning.rs`, `api/tests/brain/mod.rs`, `src/lib/brain.test.tsx` of the window |
| Finding places in files | `engine/library.rs`, `engine/library/meaning.rs`, `engine/context_tests.rs` |
| Long work, and models that change | `engine/agent_tests.rs`, `engine/card.rs`, `engine/runs_tests.rs`, `engine/halfway.rs`, `engine/results_tests.rs`, `src/lib/plan.test.tsx` of the window |
| Going back | `tools/mirror.rs`, `engine/toolbox/back_tests.rs`, `api/tests/doors.rs` |
| What a local model reads only once | `engine/warm_tests.rs` |
| Websites by hand | `engine/errands_tests.rs`, `engine/websites.rs`, `api/tests/by_hand/mod.rs`, `src/lib/by-hand.test.tsx` of the window |
| Other programs | `api/tests/programs`, `api/answers.rs`, next to each part in `api/v1`, `src/lib/outside.test.tsx` of the window |
| Jobs of other AIs | `mcp/serve/tests.rs`, `api/tests/jobs/mod.rs`, `api/jobs.rs`, `src/lib/outside.test.tsx` of the window |
| Planned jobs | `domain/when.rs`, `engine/planned_tests.rs`, `api/tests/planned/mod.rs`, `src/lib/planned.test.tsx` of the window |
| Skills | `engine/skills/tests.rs`, `engine/skills/format.rs`, `tools/process.rs`, `api/tests/skills/mod.rs`, `src/lib/skills.test.tsx` of the window |
| Pictures, videos, music and sounds | `local/media.rs`, `local/comfy.rs` with a pretend ComfyUI, `local/wav.rs`, `engine/media/tests.rs`, `api/tests/media/mod.rs`, `src/lib/media.test.tsx` of the window |
| The video editor | `film/src`, next to each part, `engine/films/tests.rs`, `api/tests/films/mod.rs`, `src/lib/film.test.ts` and `src/lib/film-words.test.tsx` of the window |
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

## Tests with a real model on this computer

Two tests start the real llama.cpp with models that are already here. They ask questions, use a tool, fill in a form, show a picture, stop in mid-answer, and run Optimize. They keep the graphics card busy, so nothing starts them by itself. `REAL_ONLY=qwen,gemma-4-12b` takes only the models whose names begin like that:

```
REAL_LLAMA=<path of llama-server> REAL_MODELS=<folder of models> cargo test --locked -p engine --lib local_models::real -- --ignored --nocapture --test-threads 1
```

Two more measure how well notes and places in files are found, with the small model that the app would download. `it_finds_notes` asks 55 questions about 30 notes and 20 about something else. `it_finds_places` asks 80 questions about this project's own files, 20 of them in other languages, and looks for 120 names that stand in one file only. The questions are in [tests/fixtures/finding](../tests/fixtures/finding). Put the model into `Qwen/Qwen3-Embedding-0.6B-GGUF` below `REAL_MODELS`, as the app does. The second test wants `REAL_FOLDER`, an unpacked copy of this repository, and takes long on a slow processor. Without that model it only measures the search by words, which is done in less than a minute.

The last three try what a model of your own makes of the Brain, of skills and of a long job. `it_learns` shows what it writes into the notebook after five short chats, one of which holds nothing worth a note. `it_follows_skills` asks ten questions beside four skills, and counts how often the model reads the right one by itself, leaves them alone when none fits, and does what they say. `it_keeps_a_long_job_together` has it read sixteen reports one after the other with a memory that is far too small for them, and compares the table it writes at the end with the truth. `REAL_CONTEXT` and `REAL_REPORTS` change the size of both. With two models in the folder, `REAL_CHANGE=1` lets the other one do the steps in the middle.

`REAL_COMPUTER=48,12` says how many GB of RAM and of graphics memory they may count on, and `REAL_MINUTES=5` how long Optimize may take. On Windows' PowerShell, set these with `$env:NAME = "value"` first.

## Tests with the real FFmpeg

```
REAL_FFMPEG=<path of ffmpeg, with ffprobe beside it> cargo test --locked -p film --test real -- --ignored --nocapture
```

They make their own small videos. In one a flash and a tone come at the same moment every second. It is cut into many parts, and in the finished film each flash and its tone still have to come together, in the very picture that was worked out. The others open all kinds of videos, and lists of files that pretend to be one.

## Checks of the window and the installer

The pages are also checked in a hidden browser, with a stand-in provider: every page in the light and the dark theme, contrast of all texts, keyboard, narrow windows, and the whole way of a job with tools and a team. The same pages are looked at as phones show them, upright and sideways: nothing may be wider than the screen or stand out of its card, and what a finger has to hit must be large enough. The installer is tried on a Windows desktop nobody sees: install, start, update over an older version with data, remove with and without data. These scripts are not part of the repository yet.

Three more tests are here, and all of them need a computer on which the app is not installed. `scripts/try-install.ps1` for Windows and `scripts/try-mac.mjs` for a Mac refuse a download that was changed, install, open the app, ask a question in the terminal, update, and remove everything again. `scripts/try-update.mjs`, for both systems, lets an installed app find a new version, install it and come back, the way a click does it. They leave a computer alone on which the app is really in use.

**Speaking** needs a person as well, in the installed app, with loudspeakers and not with headphones:

1. Click on the microphone. Say a long sentence, pause in the middle, and change a word with the keyboard while you go on.
2. Ask for a long answer. The voice must not be stopped by itself, by a cough or by a door. It must stop when you talk, and your words have to be in the message.
3. Forbid the app to use the microphone, in the settings of the system. The app has to say so. Pull the microphone out while it listens. The app has to say that too.
4. Take VoxCPM2 as the voice while a model on the graphics card answers. Both have to fit, or the app says why not.

**Bots** need an account at Telegram or Discord, so this is tried by hand, in the installed app:

1. Make a bot as *On the go* describes it and connect it. At Telegram, tell it who you are with the picture. At Discord, connect it before it shares a server with you: the app has to say what is missing.
2. Ask something with a picture. Begin a new chat with `/new`, go back to the first one with `/chats`, and stop an answer. Everything has to be in the app too.
3. Open a project for bots, let an agent change a file there, and say yes in the messenger. Then let it delete one: there only *No* may be offered, and the app has to ask.
4. Close the app, write two messages, and open it again. Each has to be answered once.
5. Write to the bot from another account. It must not answer.

**The app on another device** needs Tailscale on this PC and on a phone:

1. Switch on *Open the app for my other devices* before Tailscale is installed, then install it and sign in. The app has to say each time what is missing, and go on by itself.
2. Let a phone in with its camera. Ask something, answer a question of an agent, speak, look at the live view, and turn the phone. Then lock it for some minutes and go on.
3. Shut the phone out while an answer is being written. It has to be cut off at once.
4. Close the app, and look with `tailscale serve status`: nothing of it may be left.
5. Try the address from another account's device in the same network, and from outside of it.

**Several PCs** need at least two with the app:

1. Switch on *Help another PC* on the second one. When the system asks about the network, say no. Look for it from the main PC with *Add a PC*: it must not be found. Then let it through: on Windows press *Let my network through* there and say yes, on a Mac use the settings for the local network. Look again.
2. Pair the two, first with a wrong code. Bring a model to the helper from the main PC, optimize it, and give it a kind of work. Ask something of that kind: the usage page has to name the helper.
3. Ask for something long, and switch the helper off in the middle. Another model has to go on. Switch it on again: it has to be back without a click, also after its router gave it a new address.
4. Let the helper alone for longer than it takes until it falls asleep, with the main PC connected. It has to stay awake. Close the main PC: now it has to fall asleep.
5. Let two agents work at the same time, one on each PC, and read an answer aloud with the voice of the helper.
6. Try it through Tailscale, with the helper in another network.

**Another AI** such as Claude Code needs an account of yours there, so this is tried by hand:

1. Make an API for *MCP* with two projects, one that may change files and one that asks first. Copy the line, and look with `claude mcp list` whether it is connected.
2. Let it hand in a job in each of them that writes a file. In the first one the file has to be there, and in the second one it must not. Both stand under *Agent runs* with the name of the program.
3. Let it start a long job and go on with something else. Later it has to find the answer. Then stop one here in the app: the other AI has to hear that.
4. Delete the API. It must not be connected any more.

**The app on a Mac** has a few things that only a person can see, so this is tried by hand, in the installed app:

1. Install it with the line, open it, and connect an account. Update it with the line: macOS has to ask once for the password because of the keys, and never again after *Always Allow*.
2. Close the window while a job is at work and let it go on. Its icon has to be in the menu bar and not in the Dock. Open it from there, and quit it there.
3. Speak to it. macOS has to ask for the microphone once, with the reason. Then bring a model and ask something with a picture.
4. Save a chat as a file, choose a folder in Documents for a project, and copy with Cmd+C and paste with Cmd+V.
5. Let it help another PC, and look for a helper from it. macOS has to ask about the local network once.

**Windows' question for administrator rights** can only be answered by a person, so this is tried by hand, in the installed app:

1. Switch the rights on with the shield above a chat. The box of Windows has to come to the front. Say no: the app says so, and the rights are off.
2. Switch them on again and say yes. Ask the agent to run `net session` as administrator, which fails without the rights.
3. Switch them off, and close the app while they are on. In both cases no second `savonius` may be left in the Task Manager.
4. Update the app while the rights are on.

## On every change

GitHub runs all tests of this page on a fresh Windows with Microsoft's compiler and on a Mac with a chip by Apple ([ci.yml](../.github/workflows/ci.yml)). Two that need administrator rights run only there: one makes the rule for Windows' firewall and takes it away again, the other one asks `powercfg` who keeps the PC awake. Then GitHub builds both apps, and puts them through `try-install.ps1` and `try-mac.mjs`. For a release, each installed app also has to update itself with the new one. They go out only when all of it passed ([release.yml](../.github/workflows/release.yml)). Afterwards both are installed from the website in one line, like a user would do it. GitHub has few Macs, and gives up on a job that waited too long for one. [again.yml](../.github/workflows/again.yml) then starts that part of the release once more.
