# Architecture

One engine in Rust, one local database, and a web page as the window. The engine knows nothing about the window.

```
 window (React)   command line    your phone    your main PC    editors, scripts
       | /api, a secret |             | /api, a key   | a key        | /v1, a key
       | for each start |             | for each      | for each     | for each
       +--------+-------+             |               |              |
                |                     |               |              |
  +-------------v---------------------v---------------v--------------v-------------+
  |  api        the four doors, events, log                                        |
  +--------------------------------------------------------------------------------+
  |  engine                                                                        |
  |     runs --> modes ----------> agents -----> toolbox                           |
  |      ^                            |              |                             |
  |      |                         gateway      permissions                        |
  |      |                            |              |                             |
  |      |          router  quotas  registry         |                             |
  +------+--------------+-------------+--------+-----+----------+-----------+------+
         |              |             |        |                |           |
        bots        providers       local     link         tools, mcp     store
         |              |             |        |                |           |
     Telegram,     the internet   llama.cpp   your        this computer   SQLite
      Discord                              other PCs
```

## The parts

| Crate | What it does | Knows about |
|---|---|---|
| `domain` | Rules and types: what is free, how windows of allowances work, states, errors, events, hiding keys | Nothing. No files, network or database |
| `store` | SQLite, migrations, the safe of the system for keys | `domain` |
| `providers` | Three protocols (Chat Completions, Messages, Gemini), one data file per provider | `domain` |
| `mock` | A provider on this computer that speaks the real protocol. Tests use it to act out trouble, the app uses it for practice answers | `domain` |
| `tools` | What models may do here: files, programs, git, web, a browser, documents, SQLite files. The rules for permissions | `domain` |
| `mcp` | The Model Context Protocol from both sides: a client for tool servers, and what the app needs to be one itself | `tools` |
| `local` | Models on this computer: what the computer has, what fits, model files and where they come from, llama.cpp, MLX, OpenVINO, Strata and Betelgeuse, finding the best settings, and the programs for pictures, sounds and videos | `tools` |
| `film` | What a film is and what can be done with it: clips, lines that are said, pauses, titles, sounds. The same as a text for models, and as a command for FFmpeg | `tools` |
| `link` | The encrypted line between the user's PCs: their keys, the code for the first time, finding each other | `domain` |
| `bots` | Bots at Telegram and Discord: fetching what is written to them, and putting an answer into the form of each | Nothing |
| `engine` | Everything that decides and works: accounts and routes, allowances, routing, requests, context, agents, teams, benchmarks, backups | all above |
| `api` | Starts the engine and opens its doors over HTTP | `engine` |
| `pages` | Carries the built window inside the program | `api` |
| `cli` | The command line | `api`, `pages` |
| `desktop` ([apps/desktop/src-tauri](../apps/desktop/src-tauri)) | A window, an icon beside the clock or in the menu bar, start when the user signs in. What differs between Windows and the Mac is in `windows.rs` and `mac.rs` | `api`, `pages` |

The window is in [apps/desktop/src](../apps/desktop/src): React, TypeScript, Tailwind. It uses only `/api`, so it also runs in a browser.

Knowledge that changes is data, not code: [config/](../config) holds provider profiles, starting guesses about models, the words that show what a question is about, roles, tool groups, everything the app says to models, and the benchmark tests. A file of the same kind in the data folder replaces or adds to each of them.

## What happens to a question

1. **A run is written down** (`runs.rs`). Every question is one. It can be stopped, paused and carried on.
2. **The mode decides who works** (`modes.rs`): one agent, a team with a plan, or several voices.
3. **The agent gathers what the model should read** (`context.rs`): the rules, the project, notes and places in the files that fit, the conversation. Older parts are summed up when it gets long. It never sends more than fits.
4. **The gateway asks for a route** (`gateway.rs`, `router.rs`). See [Routing](ROUTING.md).
5. **The allowance is held** (`quota.rs`), the cost rules are checked once more, and the request goes out.
6. **The answer streams** as events of one kind, whatever the provider's protocol is.
7. **Tool calls** go through the gate (`toolbox.rs`). See [Tools](TOOL_CALLING.md). Then the model is asked again, until it is done or a limit is reached.
8. **The hold is settled** with what was really used, the message is stored, and the run ends.

Every finished step is written down before the next one starts. That is what makes the way back after a crash possible.

## What the app remembers

The models never change. What grows is a notebook beside them ([why](decisions/0029-a-notebook-that-learns.md)).

1. **`engine/brain.rs` keeps the notes:** each a sentence or two, for one project or for all of them. A note is on, waits for a yes, or is off.
2. **`brain/learn.rs` writes them.** When a conversation has rested for three minutes, a small model reads what is new in it and writes down what will still help later. If something from elsewhere was read there, the notes wait.
3. **`brain/meaning.rs` finds the ones that fit a question,** by their words and, with a small model on this computer, by what they mean ([why](decisions/0030-finding-by-meaning.md)). The model reads each note once, while nothing else is at work.
4. **`library.rs` and `library/meaning.rs` do the same for the files of a project.** Files are cut into pieces, and only pieces that say something new are read again. Then two lists become one: the pieces that fit by their words, and those that fit by what they mean.
5. **`brain/carry.rs` takes it all to another computer** in one file, and merges what comes from there.

## Instructions for one kind of work

A skill is a folder with a `SKILL.md`, as [agentskills.io](https://agentskills.io) describes it ([why](decisions/0036-skills.md)).

1. **`engine/skills.rs` knows which ones there are:** the user's own in the data folder, and those that lie in a project and have the user's yes for exactly what is in them. `skills/format.rs` reads and writes the file, and `skills/carry.rs` brings skills in and gives them away.
2. **Every model learns the names** and what each skill is for. The list depends only on the skills, never on the question. So a local model does not read it twice.
3. **A model reads one** with the tool `use_skill`, or the user calls it with `/name`. Then its words go along with the question, as they were at that moment.
4. **The words stay whole** (`context.rs`, `agent.rs`) while the results of other tools get shorter around them.
5. **Programs get its files by name.** `tools/process.rs` puts the real place there only at the start, and takes it out of whatever the program says.

## Long work

The app holds the session, never the model ([why](decisions/0031-long-work-with-changing-models.md)).

1. **`card.rs` writes the handover card** out of the app's own records: the goal, the plan, decisions, what was done, changed files, what failed. It goes to a model that takes over, and it stands in for steps that had to make room.
2. **`agent.rs` puts the first steps away** when it gets tight, after a model has written down what the job needs from them. `context.rs` shows as many new results whole as there is room for, and the others wait until they are asked for again. `results.rs` opens every earlier result.
3. **Another model comes in between two steps.** `runs.rs` takes the wish, `router.rs` looks whether the new one has the room and the tools, and `form.rs` rewrites the steps if its server refuses them as they are.
4. **`tools/mirror.rs` sees what programs have changed.** `toolbox/back.rs` works out what going back would do to each file, and does it.
5. **`warm.rs` knows what a local model has read already** and puts what is new at the end, so that it reads nothing twice ([why](decisions/0032-read-once-at-home.md)).

## Jobs that start by themselves

No model has a say in when something starts ([why](decisions/0035-jobs-that-start-by-themselves.md)).

1. **`domain/when.rs` works out the next moment** from what the user said, by the clock on the wall.
2. **`engine/planned.rs` looks every fifteen seconds** whether something is due: by the clock, because files of a project are no longer as they were, or because an allowance is back. It starts one job after the other.
3. **What starts is a run like any other** (`runs.rs`), with the job it belongs to in its options. From there `crew.rs`, `modes.rs` and `toolbox.rs` know that it may only look, that it never costs money, and that it gets no administrator rights.
4. **The ledger tells whose changes those were.** Whatever planned jobs have changed is put into the list of files the job compares with, so that they do not start each other for ever.

## A model on this computer

To the router and the gateway it is a provider like any other, with the id `this-pc` and [a profile](../config/providers/this-pc.toml). What is different happens between the choice and the request (`local_models.rs`):

1. **Is it in memory?** If not, the app reads what is free on the card and in RAM. What a model needs is worked out from its file, and after its first start it is known.
2. **Does it fit beside the others?** If not, the model that was not used for longest leaves, after it has finished its answers.
3. **It starts** in a `llama-server` of its own, with a port and a key that nobody else knows, and with the settings that Optimize or the user chose. It ends together with the app, also after a crash.
4. **The request goes there.** Afterwards the model stays until nobody has asked it for a while.

llama.cpp has one fixed version for each version of the app ([config/llama.toml](../config/llama.toml)). The models the app recommends, with their exact state, are data too ([config/local-models.toml](../config/local-models.toml)).

On a Mac there is a second program, MLX ([why](decisions/0042-mlx-beside-llama-cpp.md)). `local/mlx.rs` reads its models, which are folders, and starts `mlx/serve.py`, a small server that speaks as `llama-server` does. So everything above holds for both, and only the model says which one it is. Its versions stand in [config/mlx.toml](../config/mlx.toml).

On Windows with a chip by Intel the second program is OpenVINO ([why](decisions/0043-openvino-beside-llama-cpp.md)). `local/openvino.rs` reads its models and starts Intel's own server, whose version stands in [config/openvino.toml](../config/openvino.toml). What the two have in common, models that are folders, is in `local/whole.rs`.

With a graphics card there can be two more. **Strata** ([why](decisions/0044-strata-for-large-models.md)) runs models that are larger than the card. `local/strata.rs` has its list of models ([config/strata.toml](../config/strata.toml)), starts its setup, which brings a model and makes it ready, and its server. Each model lies in a folder of its own with a note (`savonius.json`) about what it was made ready for. **Betelgeuse** ([why](decisions/0045-betelgeuse-in-the-place-of-llama-cpp.md)) runs the files of llama.cpp where the user chose it (`local/betelgeuse.rs`, [config/betelgeuse.toml](../config/betelgeuse.toml)). So for a GGUF file the setting of the model says which program runs it, and for all others the model itself.

## A picture or a sound

Models that make something have programs of their own ([why](decisions/0039-pictures-and-sounds.md)). Which ones, and everything that is known about them, stands in [config/media.toml](../config/media.toml): the files, the values a user can change, and where the program takes each of them.

1. **`engine/media.rs` keeps the line and the gallery.** An order is written down first, then one is made after the other. After a restart nothing begins by itself.
2. **`local_models/lend.rs` gives it the graphics card.** Models that answer finish what they are at and leave. As long as something is being made, none is loaded.
3. **`local/media.rs` writes the command and starts the program,** in a folder that is there for this one job. It reads from its output how far it is, and what went wrong.
4. **The result goes to the shelf** (`shelf.rs`), where all files of chats lie. It belongs to the gallery and not to the chat, so it stays when the chat goes.
5. **A model in a chat** does the same through tools (`media/asked.rs`), and waits for the result. A file for the project is written like every other change.
6. **Speech** takes the voice that also reads answers aloud (`media/aloud.rs`), piece by piece, and joins them into one file.
7. **A workflow of the user's own ComfyUI** is one more model ([why](decisions/0041-the-users-own-comfyui.md)). `local/comfy.rs` reads it, fills it in and speaks with ComfyUI, and `engine/media/flows.rs` keeps it. From there on it goes the same way as everything else.

## A video that is cut

A film is a small list: which parts of which files, titles, sounds, subtitles ([why](decisions/0040-a-video-editor-that-models-can-read.md)). The crate `film` knows what can be done with it and nothing else, no database and no window.

1. **A file is added.** `ffprobe` says what it is. FFmpeg then makes a small copy for the window, its sound as plain numbers, a row of stills and the borders of its scenes, all in one go and in the folder `film\` of the app.
2. **A change** is a wish such as `{"do": "tighten"}`. The buttons of the window and the tool `edit_video` send the same ones to `engine/films.rs`, which works them out (`film/change.rs`) and writes the new state down as a whole, with who did it and what it was.
3. **The words** come from Whisper through the program for sounds (`media/listen.rs`). `film/lines.rs` sets them right with the silences that were measured, marks the ums, and makes lines that can be read. A line belongs to the file, so it moves along with every cut.
4. **What a model reads** is written by `film/text.rs`: the timeline, the words, or the scenes, with all times in seconds.
5. **The window plays the small copies** in two players that take turns, so that a cut is not seen. The words over it are placed by the same measures as in the finished video (`ffmpeg::LAYOUT`).
6. **The finished video** is made from the real files by one FFmpeg command (`film/ffmpeg.rs`), first in the app's own folder. Then it is moved to where the user wants it, under a name that is still free.

## A model on another PC of the user

The same app runs there, and what it needs for that is a fourth door ([why](decisions/0028-the-users-other-pcs.md)).

1. **`link` makes the line.** A key proves who is at the other end, and everything is encrypted. What goes through it is HTTP, as at every other door.
2. **`api/helping.rs` is the door on the helper.** It leads to the models there and to the page about them, and to nothing else.
3. **`engine/pcs.rs` keeps a line to each helper** on the main PC, hears what is new there, and looks for the ones that are away.
4. **To the router every helper is a provider,** with an id that begins with `pc_`, and its models are routes like those of `this-pc`. So choosing, ways out and usage work as for all others.
5. **A request gets a turn first** (`engine/pcs/way.rs`): the helper loads the model and keeps it for as long as the main PC is on the line. Then the request goes to the `llama-server` there. If the PC disappears in the middle, the next route takes over.
6. **The page about its models is the one for this PC.** What it asks is passed on, from `/api/pcs/ID/local` here to `/local` there.

## A question that the user takes to a website

`engine/websites.rs` reads the list of them ([config/websites.toml](../config/websites.toml)), and `engine/errands.rs` does the rest ([why](decisions/0033-websites-by-hand.md)). They are no routes: the router, the helpers and the ledger of allowances do not know them, so nothing can choose one by itself.

1. **It is a run like any other,** with a website in the place of a model. Whether the question may go there is decided before anything is written.
2. **The text is written:** the question alone and what is new, if the last chat there still fits, or everything that matters for a new one.
3. **The run waits** (`WAITING_FOR_ANSWER`). It is not at work, so it holds nothing up, and a new start of the app changes nothing.
4. **The answer comes back** through the window. It is only taken if the conversation is still where it was when the text was written. In one step it becomes a message, and the app notes what the chat there knows from now on.

## Speaking and listening

The window records and plays, and models on this computer do the rest ([why](decisions/0025-speaking-and-listening.md)). Which ones there are stands in [config/small-models.toml](../config/small-models.toml).

1. **`lib/ear.ts` finds out where somebody speaks.** While they do, it has the whole phrase written down again and again, because a word is often clear only from the next. After a pause the phrase is complete.
2. **`engine/local_models/voice.rs` keeps the two models:** each in a `llama-server` of its own. They start when somebody wants to speak, stay beside the model that answers, and leave when nobody has needed them for a while or when a model that answers needs the room.
3. **`local/voice.rs` speaks with them.** Sound goes in only in the one form that the window records. If the user gave this work to another PC, the same happens there.
4. **`lib/spoken.ts` cuts an answer into pieces** that can be read aloud, while it is still being written. `lib/aloud.ts` fetches each piece shortly before it is its turn, plays it, and stops when somebody else speaks.

The words belong to the chat that was open when they were said. They stand in the message, and the user sends it.

## A chat through a messenger

`bots` speaks with the two services, and `engine/away.rs` decides what happens ([why](decisions/0026-chats-from-elsewhere.md)).

1. **Fetching.** The app asks Telegram again and again whether there is something new, and each time Telegram waits up to 50 seconds with its answer. At Discord it keeps a line open.
2. **Writing down.** What the owner sent goes into the database, in one step with how far everything was read. Everybody else is left out before that.
3. **Asking** (`away/talk.rs`). Messages that belong together become one question, in the chat that is open at that place. From here on it is a run like any other, with a note that says where it came from. That note is what makes the gate for tools stricter.
4. **Answering** (`away/answer.rs`). While the answer is written, a preview grows. Questions of an agent come with buttons. The end is sent in parts, and each part is written down, so that after a crash none is missing and none comes twice.

## The app on another device

It is the same window and the same `/api`, through a third door that is closed until the user opens it ([why](decisions/0027-the-app-on-other-devices.md)).

1. **`api/tailnet.rs` holds the way open:** it runs the command of Tailscale that leads to the door, looks after it, and says what is missing.
2. **`api/devices.rs` knows the devices.** A code from the PC becomes a key, and the key becomes a pass for each page.
3. **`api/door.rs` lets them in** and marks what they ask for, so that a few things that belong to the PC are refused from there.
4. **The window learns from its page** that it is on another device (`far` in `lib/api.ts`), and from the browser how large the screen is and whether a finger is used (`lib/screen.ts`).

## Another program

`/v1` is the second door, with a key for each program ([why](decisions/0034-what-other-programs-can-rely-on.md)). The formats differ, and the way is the same:

1. **`api/v1/once.rs` looks whether the request was here before.** Then it tells the same answer again, also while that is still being written.
2. **`v1/openai.rs`, `v1/responses.rs` and `v1/anthropic.rs` read the request** and refuse by name what nobody here can do.
3. **What was said before is put in front of it,** if it goes on from an answer, or from a conversation with a name (`v1/named.rs`). `api/answers.rs` keeps them.
4. **A plain question goes straight to the gateway.** Work of the app itself, and questions that the user takes to a website, become runs (`v1/work.rs`).
5. **`v1/reply.rs` writes the answer** in the format of the program, whole or piece by piece.

`/mcp` stands beside it, for other AIs that hand in jobs ([why](decisions/0037-jobs-from-other-ais.md)). `api/jobs.rs` looks who asks and does what the four tools say, and `mcp/serve.rs` knows the protocol. A job is a run with a note from which program it came, so everything that holds for runs holds for it.

## A command with administrator rights

The app itself runs with the rights of the user. For a chat that needs more, `tools/admin.rs` starts the same program once more, through the box in which Windows asks the user. This helper only runs what the app names and sends back the outcome, over a pipe that nobody else can use. `engine/admin.rs` knows which chat has one, and ends it. More in [Tools](TOOL_CALLING.md#administrator-rights) and [Security](SECURITY.md#administrator-rights).

## The page beside the chat

It runs in a hidden browser, and the window shows a picture of it ([why](decisions/0024-a-live-view.md)).

1. **`engine/live.rs` decides which page it is:** that of an agent who has one open, or the user's own. For the user's own it knows the programs that run in the project and the pages in its folder, and it loads the page again when files have changed.
2. **`tools/browser/view.rs` makes the pictures** while something changes, and a sharp one as soon as the page rests. The other way it takes the mouse, the keys and the finger to the page.
3. **`tools/browser/site.rs` shows a project from its folder,** without a server and without a port. It is reached only through the gate, which is the one way out of every browser of this app.
4. **`api/window/live.rs` sends it all to the window** as one long answer with pictures and news in it. When nobody reads it any more, the browser is closed.

What the user points at is kept like a file and becomes text for the model.

## Deep Work

1. A strong model writes a plan: tasks with a role, a goal and what they depend on. A plan that does not hold together is sent back with the reasons.
2. The project is copied. Agents work in the copy, several at the same time where the tasks do not touch the same files.
3. Each agent gets its own task and the reports it depends on, and hands in a report in a fixed form.
4. The engine compares the copy with the project, runs the project's tests, and lets a model of another family check the result against the goal. Faults become repair tasks, at most twice.
5. You are asked once, with all changes in view. If the project allows changes without a question, only deletions and files you changed yourself in the meantime are asked about. All files are written or none.

The limits (agents at once, depth, time, requests) are settings. An agent cannot raise them.

## Events

Everything that happens is one stream of server-sent events (`GET /api/events`). Each event has an id, the run and the task it belongs to, and a type such as `route_selected`, `text_delta`, `tool_execution_completed` or `run_completed`. The single words of an answer only pass by. Everything else is kept, so a window that was closed can catch up.

## Time and states

All times are UTC milliseconds. Time is passed in as a dependency, so tests can jump to the next day. Runs, tasks and tool calls change their state only through one function that knows which changes are allowed.

## Why it is like this

The reasons are in the [decisions](decisions/README.md). The most important ones: [the core knows no window](decisions/0001-core-without-a-window.md), [allowances are counted from a ledger](decisions/0002-sqlite-and-the-ledger.md), [how zero cost is kept](decisions/0003-how-zero-cost-is-kept.md), [one way for every tool](decisions/0007-tools-and-permissions.md), [teams work in a copy](decisions/0008-a-copy-for-teams.md) and [models on this computer](decisions/0018-models-on-this-computer.md).
