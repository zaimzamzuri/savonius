# Status

Updated on 31 December 2026, for version 0.15.0.

**In short:** models on your own PC work with the real llama.cpp, and other programs and AIs reach the app through the official libraries of OpenAI, Anthropic and MCP. The providers in the cloud, Telegram, Discord and Tailscale were only tested against stand-ins and never with a real account, and several PCs were only played on a single computer. So the app must not be called "fully integrated" yet.

## Finished

| Milestone | What there is |
|---|---|
| 0 Foundation | Rust workspace, SQLite with migrations, settings, log, practice provider, [decisions](decisions/README.md) |
| 1 Basic inference | One format for messages, two protocols (Chat Completions, Gemini), answers in pieces, keys in the Windows Credential Manager or in the keychain of a Mac |
| 2 Quota engine | Every allowance held before a request and settled after it, in every kind of time window, strict free mode, pauses after refusals |
| 3 Providers | Profiles for all eleven. **Implemented, awaiting credentials**, see below |
| 4 Routing | Reasons first, then points, no model call to choose a model, an explanation for every choice, other providers of the same model as a way out |
| 5 Tools | 61 tools with checked arguments, permissions, a ledger that is written before a tool starts, a way back for changed files. The browser tools were tried with Edge and Chrome, on test pages and on public ones |
| 6 Teams | Plans with dependencies, agents side by side in a copy of the project, a check by another line of models, repairs, one question at the end |
| 7 Context and recovery | A budget for every request, project search, notes, summaries, going on after a crash or an empty allowance without doing anything twice |
| 8 Window | Chat, Projects, Agent runs, Media, Video editor, Brain, Models, Providers, Tools, Playground, Benchmarks, Usage, Settings, all on the real engine |
| 9 Interface for other programs | OpenAI's Chat Completions with tools and answers in pieces, its own keys, the same money rules; a command line; tool servers (MCP) |
| 10 Benchmarks | 36 tests with fixed rules, their own budget, results that move the starting guesses |
| 11 Packaging and release | An installer, one line to install and update, builds on GitHub, a public repository under the AGPL-3.0, [the website](https://zaimzamzuri.my/savonius/) |
| 12 Models on your own PC | llama.cpp as a program beside the app, several models at once, downloads from Hugging Face, a list of what fits, Optimize, work that goes on at home when the cloud is used up |
| 13 Connections of your own | Services with an address and a key in OpenAI's or Anthropic's format, and as many APIs for other programs as you like, each with its own key, format and model |
| 14 Web search with a free account | Tavily, with its monthly allowance counted. **Implemented, awaiting credentials** |
| 15 Updates from inside the app | A signed note about each version, one click, never in the middle of work |
| 16 Administrator rights for one chat | A helper that Windows asks the user for, one tool that asks every time, an end by click, by time and with the app. **The helper was tried on Windows without its rights.** Windows' own question was not tried yet |
| 17 A live view beside the chat | The page of the project or of an agent as it changes, with mouse, keys, finger, lists and questions, pages straight from the folder, and pointing at something for the next question. **Tried by hand with Chrome on a Mac.** On Windows its tests pass with a real browser |
| 18 Speaking and listening | A microphone in the chat, words that appear while somebody speaks, answers that are read aloud and can be interrupted, four models to choose from, all of it on the PC. **Tried on a Mac with recorded sentences in the place of a person**, and the models also on Windows |
| 19 Chats through Telegram and Discord | A bot of the user's own at each, new chats and old ones, pictures and files both ways, an answer that grows, questions with two buttons, nothing lost or asked twice when the app was closed. **Implemented, awaiting credentials** |
| 20 The whole app on other devices | A third door, reached through Tailscale, a code for each new device, shutting one out at once, and pages that fit a phone. **Tried with a stand-in for Tailscale, and with Chrome showing a phone** |
| 21 Several PCs together | The user's other PCs run models for the main one: paired with a code, an encrypted line, all models looked after from one page, kinds of work given to a PC, others that take over when one is off, and no PC that falls asleep at work. **Played by four copies of the app on one computer so far**, not yet by real PCs |
| 22 The Brain | Notes that a small model takes after a chat, a yes for whatever came from outside, private ones that stay at home, one page for all of them, one file to take along to another PC, and finding by meaning in notes and in the files of a project. **Finding was measured with the real model** |
| 23 Long jobs | A plan that the user sees, a card for the model that takes over, another model at any time, reading on in long results, a way back to any step with files and words, and local models that read everything only once. **The tests change the model at every point of a job, with models that play their part** |
| 24 Chat websites by hand | The app writes a text for ChatGPT, Qwen, DeepSeek, Kimi or GLM, the user takes it there and brings the answer back. One conversation over many chats there, and questions that wait for a day. **Tried with a test in the place of the user.** No text was taken to a real website yet |
| 25 An interface that programs can rely on | OpenAI's Responses beside the other two formats, conversations that go on, the same request twice without doing anything twice, errors that say whether to ask again. **Tried with the official libraries, against practice models** |
| 26 Jobs that start by themselves | At a time, when files of a project have changed, or when a free allowance is back. They may only look unless the user allows more, never cost money, and never run twice at once. **Tested with a clock that the tests move**, not yet over real days |
| 27 Skills | Instructions for one kind of work in the open format of [agentskills.io](https://agentskills.io): models read them when they fit, the user calls one by its name, those that came with a project wait for a yes, and they come in and go out as files |
| 28 Jobs from other AIs | An AI such as Claude Code hands in a whole job over MCP, looks after it and reads the answer, with a key of its own and only in the projects that the user has ticked. **Tried with the official libraries, against practice models** |
| 29 The app on a Mac | For Apple's own chips and macOS 15 or newer: one line to install it, one click to update it, keys in the keychain, models on the graphics part of the chip. **Tried on one Mac, an M1 with 8 GB, without its window being seen** |
| 30 Pictures, videos, music and sounds | Two more programs that run open models on the computer, a page with a form for each kind, a line in which one thing is made after the other, a gallery, tools with which a chat has something made, and texts read aloud into a file. **All four kinds were made on Windows without a graphics card, and all but music on a Mac.** With a graphics card on Windows nothing was made yet |
| 31 A video editor that the AI can use | A timeline beside the chat that the user and models change in the same way, words written down with their times, pauses and ums cut out, titles, music, subtitles in several languages, the format for telephones, every step taken back, and a finished file. **Tried on Windows and on a Mac with the real FFmpeg, the real Whisper and a small real model** |
| 32 The user's own ComfyUI | Its workflows as models of the app: taken over from what ComfyUI has made or from a file, with their own values, limits and choices, progress, stopping, several results at once, orders from chats, and a refusal of paid nodes. **[Tried with the real ComfyUI](#comfyui-what-was-really-checked) on Windows, without a graphics card** |
| 33 MLX on Macs | A second program for models that answer, beside llama.cpp: brought with one click with a Python of its own, its models searched and loaded from Hugging Face, conversations, tools, thinking, two answers at the same time, going on with what was read before. **[Tried with the real MLX](#mlx-what-was-really-checked) on Macs of GitHub** |
| 34 OpenVINO with a chip by Intel | The same for Windows, with Intel's own server: brought with one click, its models searched and loaded from Hugging Face, conversations, pictures, tools, thinking, answers in a given form, two answers at the same time. **[Tried with the real OpenVINO](#openvino-what-was-really-checked) on PCs of GitHub, on processors only** |
| 35 Strata for models larger than the card | A list of eleven models for text and pictures, which of them fit, and one click for the program and the model. Its own setup brings and prepares them, with progress, stopping and going on. **[Tried with the real Strata](#strata-what-was-really-checked) on computers of GitHub: everything but its engine, which needs a graphics card** |
| 36 Betelgeuse for the RTX 30 series | A copy of llama.cpp for these cards, brought with one click, and a choice in the settings of each model. **Built and tested with stand-ins. The program itself was never started** |

## Packaging and release

| | |
|---|---|
| Windows installer | Works, tried by hand with 0.13.0 on Windows 11: install, start, update from 0.1.0 with its data and while the app is open, remove with and without data. Not signed |
| App for the Mac | A zip file of 19 MB that the one line puts into Applications. Not signed by Apple |
| One line | Downloads the newest installer, compares its SHA-256, installs it for the user, opens the app. It refuses a changed download and an app that is open |
| New versions with one click | Tried with 0.13.0 on Windows 11 with the real key, and by GitHub before every release, on Windows and on a Mac: the app finds the new version, refuses a changed download, installs the right one and opens again. The new version was the same installer under a higher number |
| Fresh Windows | Every build is installed, opened, updated and removed on a fresh Windows Server 2025 at GitHub. A fresh Windows 10 or 11 was not tried yet |
| Settings and database from older versions | Migrations run in one step after a copy of the database was made. Unknown or missing settings do not stop the start |
| Backup, bringing back, chats as text | Finished. A file from another computer brings everything along except what was allowed there |
| Review of the code | Three reviews, for money, for safety and for the browser of agents, all by AI models that had not written the code. What they found is fixed, with tests. No person outside of the project has reviewed it |
| Where the files come from | GitHub builds them from the public code, with a checksum and a [proof of origin](https://docs.github.com/en/actions/concepts/security/artifact-attestations) |

## The app on a Mac: what was really checked

On 26 December 2026, on an M1 with 8 GB and macOS 27.2. So that nobody was disturbed there, the packed app ran in a folder and with a keychain of its own, and its window stayed hidden:

| | |
|---|---|
| Install, open, the command line, start at sign-in, update and remove with the one line, and a download that was changed | Works. 0.9 seconds from opening it to the first answer of its engine |
| The update with one click, with a real signature | Works. A damaged download is refused, and the app opens again in the new version |
| A saved key | It is there after both kinds of update. After the one with a click nobody is asked |
| The end of the app, also after a crash and when somebody ends it from outside | Whatever it had started ends too |
| llama.cpp, brought by the app itself, and Qwen3.5 4B with it | Works. It reads about 200 tokens a second and writes about 18, with a memory of 32,768 tokens, and takes 4.7 GB |
| The pages in Chrome and in the browser part of macOS: menus, dialogs, the Tab key, text boxes that grow, both themes | Work |
| Safeguards for the keys, the models, the programs and the desktop program | 95 were taken out one by one. Each time a test failed |

**Still to be tried:** the window as a person sees it, with its menu, its icon in the Dock and in the menu bar, and saving a file. The question of macOS about the keys, the microphone and the local network. macOS 15, and other chips than the M1. GitHub installs, opens, updates and removes the app on a Mac of its own before every release.

## Models on your own PC: what was really checked

With the real llama.cpp, in the version that the app installs (b13692), and Qwen3.5 0.8B, on 25 December 2026 on a Mac with an M1:

| | |
|---|---|
| Questions, answers in pieces, the count of tokens | Works |
| A long text, and the same one again | Works. The second time llama.cpp takes it from its memory |
| Tools: a call, the answer to it, and what the model makes of it | Works |
| A fixed format (JSON schema) | Works |
| Thinking: none, much, and a limit so that an answer always comes | Works |
| A picture | Works |
| Stopping in mid-answer, and the next question after that | Works |
| Optimize, with and without a graphics card | Works. Two rounds of the same settings differ by less than 1% |
| What llama.cpp writes into its log | Nothing of what was asked or answered |
| What the app says to every model | Worded anew after what Qwen3.5 4B made of it: 8 of 20 answers repeated parts of it, and now none does |

On 27 December 2026 on Windows 11, with a GeForce RTX 3080 Ti that has 12 GB and is held at 60% of its power, a Ryzen 7 5700X3D and 48 GB of RAM. Nothing was downloaded that day: the models came from the folder of LM Studio, and so did llama.cpp, in its version b13632. The llama.cpp that the app installs ran on Windows too, but [without a graphics card](#on-windows-without-a-graphics-card-what-was-really-checked).

| | |
|---|---|
| The folder of another program | Works. 23 models were found in 4 seconds, and nothing in the folder was changed |
| All of it on the card: LFM3 1.7B and Gemma 4 12B | They write 315 and 57 tokens a second |
| Larger than the card, with experts that lie in RAM: Gemma 4 26B, Qwen4 35B and gpt-oss 20B | They write 91, 54 and 46 tokens a second |
| Larger than the card and without experts: Qwen3.8 27B | It writes 3 tokens a second. The app had said before that it is slow |
| A text of 7,300 tokens, until the answer begins | 0.6 to 4.3 seconds, 18 with Qwen4 35B and 22 with Qwen3.8 27B |
| Two at once: LFM3 and gpt-oss 20B | Both stay in memory and answer at the same time |
| Two models that are too large for this PC, and one that is too new for that llama.cpp | The app says so, with the numbers and with what to do |
| The card afterwards | All of its memory is free again |

Everything else about it runs against a stand-in so far. **Still to be tried:** the llama.cpp that the app installs with a graphics card on Windows, Optimize there, and a small model that guesses ahead for a large one.

## Speaking and listening: what was really checked

With the same llama.cpp, Qwen3-ASR 0.6B and Kokoro on the processor, on 25 December 2026 on the same Mac, in Chrome with a microphone that played recorded sentences:

| | |
|---|---|
| Words appear in the message while somebody speaks | Works. The first ones after 1.5 seconds, the whole sentence 0.4 seconds after its last word |
| An answer is read while it is written | Works. The voice begins 1.7 seconds after Enter if the model answers at once |
| Interrupting it | Works. It is silent 1.6 to 1.7 seconds after somebody begins to speak |
| The microphone hears the voice of the app | Works with a softer copy of the voice. The reading goes on, and nothing of it gets into the message |
| Speaking and typing at the same time | Works |
| Qwen3-ASR 1.7B and VoxCPM2 | Tried alone and not inside the app. On this Mac VoxCPM2 needs about twice as long for a sentence as it takes to say it |

On Windows the voices came with one click and [understood each other](#on-windows-without-a-graphics-card-what-was-really-checked). **Still to be tried:** the microphone on Windows, a person, a real microphone and loudspeakers, and VoxCPM2 on a graphics card. How quick it is there is not known yet.

## On the go: what was really checked

On 25 December 2026, on the same Mac:

| | |
|---|---|
| A chat through Telegram or Discord, from connecting the bot to the last button | Works against stand-ins that answer as the documentation of both services says |
| The door for other devices: signing in, being shut out in the middle of an answer, strangers, an older backup | Works with a client that sends exactly what a browser sends. Ten of its safeguards were taken out one by one, and each time a test failed |
| Tailscale | A stand-in for its command. What the real one says was read in its source, version 1.107 |
| The pages on a phone | Every page in Chrome, as a phone with 390 and with 360 pixels shows it, upright, sideways, light and dark |

**Still to be tried:** a real bot at both services, a real Tailscale, and a real phone, above all an iPhone. Speaking from a phone belongs to that too.

## Several PCs together: what was really checked

On 25 December 2026, on the same Mac, and in the tests also on Windows since 27 December. Up to four copies of the app ran at once, each of them a PC of its own, with stand-ins for their models:

| | |
|---|---|
| Finding each other, a wrong code, pairing, the page about another PC, giving it work, an answer from there | Works, in the tests and in Chrome |
| A PC that goes away in the middle of an answer, falls silent, comes back, or has a new address | Works. Another model goes on, and the PC is back by itself |
| Strangers with a wrong key, a wrong code or a recorded line, and other programs on the main PC | Refused. 22 safeguards were taken out one by one. Each time a test failed, except for one that a second safeguard covers |
| Windows' firewall, and staying awake | GitHub runs both on a fresh Windows Server 2025 for every version, and they work. The question that Windows asks before it was not tried yet |

**Still to be tried:** two real PCs in a real network, the question of Windows' firewall, a helper that nobody touches for an hour, and Tailscale between two PCs. How quick answers are over a network was not measured.

## The Brain and long jobs: what was really checked

On 25 and 26 December 2026, on the same Mac, with the real llama.cpp and, where nothing else is said, Qwen3.5 4B:

| | |
|---|---|
| Finding the right note among 30, for 55 questions | 51, with Qwen3 Embedding 0.6B. By words alone 8 |
| Finding the right file for 80 questions about 468 files, among the first six places | 69. By words alone 35 ([decision 30](decisions/0030-finding-by-meaning.md)) |
| What the model writes into the notebook after five short chats | The right things, and nothing from the chat in which nothing was said. Two of its notes were of little use |
| A job much longer than the memory of the model: sixteen reports with room for 12,288 tokens | Right in six of six rounds, down to the last number |
| Reading everything only once: a job of 40 steps | 20 to 53 % less to read where the model has room for 32,000 tokens or more. With 16,000 it depends on the model, and can be nothing ([decision 32](decisions/0032-read-once-at-home.md)) |
| Another model at every point of a job, and a crash at every point | Works, with practice models |
| The page *Brain*, the plan, another model in the middle, and going back, in Chrome, also as a phone shows it | Works |
| Safeguards | 306 were taken out one by one. Each time a test failed, except for two that a second safeguard covers |

**Still to be tried:** a real job of some hours in which the model changes, notes by a model of the usual size, and all of it on Windows.

## Other programs and websites by hand: what was really checked

On 26 December 2026, on the same Mac, with practice models:

| | |
|---|---|
| OpenAI's library for JavaScript (7.82.1): the list of models, whole answers and streams, tools that it runs itself, Responses with everything around them, errors, and a line that breaks twice | Works |
| Anthropic's library for JavaScript (1.25.0): whole answers and streams, counting, a tool, errors | Works |
| Requests as DeepSeek Harness sends them, in both of OpenAI's formats, with a tool and its result | Works. They were written after its source code. The program itself was not started |
| Safeguards | 190 were taken out one by one. Each time a test failed |
| The five websites | Never opened, neither by the app nor by a test. What the app says about them comes from their public pages, as far as those can be read without a browser |

**Still to be tried:** a person who takes a question to each of the websites, and DeepSeek Harness itself.

## Planned jobs: what was really checked

On 26 December 2026, on the same Mac, with practice models:

| | |
|---|---|
| Times: the day on which summer time begins, short months, a PC that moves to another country, a clock that is set back | Works, with a clock that the tests move |
| Files that change, also by programs that a planned job has started, and while the app was closed | Works, with real files |
| An allowance that is back, and one of a service that does not say how much is left | Works against stand-ins |
| The page in Chrome, also as a phone shows it: planning, changing, starting by hand, and the question before the window closes | Works |
| Safeguards | 110 were taken out one by one. Each time a test failed |

**Still to be tried:** some real days and nights on a Windows PC, one that was asleep at the time of a job, and the start together with Windows.

## Skills: what was really checked

On 26 December 2026, on the same Mac, with practice models unless it says otherwise:

| | |
|---|---|
| Making one, changing it, switching it off, deleting it, bringing it in from a file and from a folder, giving it away, and the yes for one that came with a project | Works, in the tests and in Chrome, also as a phone shows it |
| Calling one with `/`: in the chat, for a team, through a bot, and for a question that goes to a website by hand | Works. The bots and the websites were played by tests |
| Work that is longer than the memory of the model | The instructions still stand there at the end, whole or not at all |
| Programs that belong to a skill | Work, with Node.js. What they say does not tell a model where they lie on the PC |
| Ten questions beside four skills, three times, for a real small model, Qwen3.5 4B | It read the right one, or none where none fitted, in 28 of 30 answers, and did what the skill says in 27. In the others it looked into the files of the project instead, or left out the first line that the skill asks for |
| Safeguards | 206 were taken out one by one. Each time a test failed |

**Still to be tried:** skills with larger models, and on Windows.

## Jobs from other AIs: what was really checked

On 26 December 2026, on the same Mac, with practice models:

| | |
|---|---|
| Both of MCP's official libraries for JavaScript (`@modelcontextprotocol/sdk` 1.32.3 and `@modelcontextprotocol/client` 2.6.0), in the versions 2025-11-25 and 2026-07-28 of the protocol: the tools, a job from its start to its answer, two at once, stopping one while somebody waits for it, a wrong key | Works |
| The app's own client for tool servers in the place of the other AI | Works |
| What a job may do in a project with each of the four rights, and what becomes of it when its project or its key is taken away | Works, in the tests |
| Making a key, the lines to copy, changing and deleting it, and a job as the user sees it, in Chrome, also as a phone shows it | Works |
| Safeguards | 128 were taken out one by one. Each time a test failed |

**Still to be tried:** Claude Code, Codex and Gemini CLI themselves.

## Providers: what was really checked

"Pages" means that the public pages and, where there is one without a key, the public model list were read on 23 December 2026. "Account" means a check with a real key.

| Provider | Pages | Account | State |
|---|---|---|---|
| OpenRouter | yes | never | Implemented, awaiting credentials |
| Groq | yes | never | Implemented, awaiting credentials |
| Google AI Studio | yes, the limits are those that Google showed for a free project on 27 December 2026 | never | Implemented, awaiting credentials. Gemma 4 with tools follows Google's page about it |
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

## Pictures and sounds: what was really checked

On 26 and 27 December 2026, on the same Mac with 8 GB, with the real programs in the versions that the app installs:

| | |
|---|---|
| The program for pictures, brought from GitHub with one click | Works |
| A picture with Z-Image-Turbo, the smaller one, 512 × 512 in 8 steps | Works, in 87 seconds from the click. The words on the sign can be read. Six pictures of 0.5 to 0.6 million pixels, such as 768 × 768, took 2.5 to 3.1 minutes each and stand on [the website](https://zaimzamzuri.my/savonius/#makes) |
| A model in a chat that has a picture made | Works. The picture stands below the answer |
| A sound with MOSS-SoundEffect 2.0 | Works. 4 seconds of rain with 30 steps took 212 seconds, 2 seconds with 10 steps 78. With 100 steps, the usual number, a sound of 4 or 8 seconds took 11 minutes |
| Music with ACE-Step 1.5 | Does not fit into 8 GB, and the app says so. A song was made [on Windows](#on-windows-without-a-graphics-card-what-was-really-checked) |
| A video with FastWan 2.2, in a smaller file (Q6) than the app brings, so that it has room on this Mac | Works. 3 seconds in 832 × 480 took 3 minutes 42 seconds, and 1.4 seconds that begin with a picture, in 512 × 512, took 71 seconds. *Fine*, where the large part paints the pictures, needed almost ten minutes for 5 pictures of 256 × 256 |
| A Mac with an older macOS than the program for pictures needs (26) | The app says so before it loads anything. Tested with a stand-in |
| Everything else: the line, stopping, a restart in between, all kinds of failure, saving into a project | Tested with a stand-in for both programs |

[On Windows without a graphics card](#on-windows-without-a-graphics-card-what-was-really-checked) one of each kind was made. **Still to be tried:** all of it on Windows with a graphics card, and speech through this page with a real voice.

## ComfyUI: what was really checked

On 28 December 2026, on Windows machines of GitHub without a graphics card, with ComfyUI 0.50.0 installed as its manual says and started without any option for the app:

| | |
|---|---|
| Finding it | Works without any setting |
| A workflow from the list of what was made there | Taken over in the window. Names, limits and choices come from ComfyUI |
| A picture with Stable Diffusion 1.5, 512 × 512 in 14 steps | Works, with its progress and the picture so far. About four minutes with the processor alone |
| Words, values and the seed | Arrive in the right nodes. The same order twice gives the same file, to the byte |
| Two pictures of one order, and a picture made from a picture | Works |
| A video | Works as MP4 and as WebM. Eight pictures of Stable Diffusion were joined to a film, so no video model ran |
| A sound with Stable Audio Open 1.0 | Works as FLAC and as MP3. 4 seconds of waves took 26 seconds |
| Stop | Ends our own job, also one that waits. A job that the user had started in ComfyUI went on to its end |
| A model that is gone, a broken picture, an add-on that is missing | Said in words, with the name of the node or the file |
| ComfyUI closed in the middle, and started again | The job ends after half a minute and says why. The next one works again |
| Every kind of node that costs nothing, 743 of them | Can be read and kept with all of its values |
| A workflow with one of its paid nodes | Refused before anything is sent |

An order from a chat was tested with a stand-in. **Still to be tried:** a graphics card, and ComfyUI on another PC.

## MLX: what was really checked

On 28 December 2026, with the whole app on two Macs of GitHub (macOS 26 and macOS 15, each a part of an M1 with 7 GB of memory), with MLX 0.33.0 and mlx-lm 0.32.2 as the app brings them, and with Qwen3 0.6B and 1.7B in 4 bits:

| | |
|---|---|
| MLX, brought with one click | Works. 11 to 17 seconds, 109 MB for macOS 15 and 145 MB for macOS 26. Stopping it on its way works too |
| The search, the page of a model, its download | Works. Only kinds that this MLX knows are shown |
| *Get it* in the window without MLX | Brings the model and MLX together. A chat follows in the same window |
| Answers, also after thinking | Works |
| Going on with a chat | What was read before is not read again: 1,063 of 1,094 tokens were still there |
| Whether what was kept is right | Yes, looked at on macOS 15. Six follow-up questions, calculated in 32 bits, gave the same answers as reading all of it again, and the chances of the next word differed by less than 0.0001. In the 16 bits of the model, rounding can tip a word when two are almost equally likely, also without anything kept |
| Reading a file with a tool, and answering from it | The 1.7B model did it in eight of nine tries. The one with 0.6B is too small for tools |
| Two answers at the same time | Works |
| Stopping an answer | Works, and the next one comes at once |
| A chat on a Mac with little memory | The app chose 16,384 tokens there by itself |
| A question that is too long | Refused with a reason before it is sent |
| Half a file, a kind that is not known, a model with a program of its own | Refused with a reason. The program did not run |
| Somebody without the key, a page in a browser | Turned away. The server listens only on this computer |
| llama.cpp beside it, with a model of its own | Both answer |
| MLX ended by force | The next question loads the model again |
| Deleting the model, removing MLX, closing the app | Nothing stays behind, and llama.cpp stays |

**Still to be tried:** a larger model on a Mac with more memory.

## OpenVINO: what was really checked

On 28 December 2026, with the whole app on Windows PCs of GitHub (4 threads and 16 GB of memory each, without graphics), with OpenVINO Model Server 2026.5.1 as the app brings it, and with small models by Intel in int4: Qwen3 0.6B and 1.7B, and Qwen3.5 0.8B. GitHub gives processors by Intel or by AMD, as it comes. Where it was one by Intel, the app offered OpenVINO by itself. For the longer trials the app was told that there is one, so that they could run on both.

| | |
|---|---|
| OpenVINO, brought with one click | Works. 9 to 13 seconds for 148 MB. Stopping it on its way works too |
| A PC without a chip by Intel | OpenVINO is not offered there, and refused with a reason |
| The search, the page of a model, its download | Works. Only models are shown that hold conversations and that this OpenVINO can run |
| *Get it* in the window without OpenVINO | Brings the model and OpenVINO together. A chat follows in the same window |
| Answers, also after thinking | Works |
| Going on with a chat | What was read before is not read again: 1,056 of 1,100 tokens were still there |
| Finding a word again in a text of 4,700 tokens | Four of four with the 0.6B model, also where a part had been read before. In one of 10,200 tokens it gave a similar word instead |
| Pictures | Three pictures of one colour each, and Qwen3.5 0.8B named all three |
| Reading a file with a tool, and answering from it | The 1.7B model did it in three of three tries |
| An answer in a given form | Kept to by the program itself |
| Two answers at the same time | Works. Each has half of the memory for conversations |
| Stopping an answer | Works, and the next one comes at once |
| A chat that fills its memory | The answer ends there and is marked as not finished |
| A question that is too long | Refused with a reason before it is sent |
| Half a file, a missing one, a folder with orders of its own for the program | Refused with a reason. A graph of a stranger beside a model was not read |
| A folder with letters beyond A to Z | Works where Windows keeps short names, as it does on its own drive. On a drive without them the app says so and names the way out |
| Somebody without the key, a page in a browser | Get no answer. The server listens only on this computer |
| What it writes down | Nothing of what was said |
| llama.cpp beside it, with a model of its own | Both answer at the same time |
| OpenVINO ended by force | The next question loads the model again |
| Deleting the model, removing OpenVINO, closing the app | Nothing stays behind, and llama.cpp stays |

**Still to be tried:** graphics by Intel, in a processor or as a card.

## Strata: what was really checked

On 31 December 2026, with the whole app, Strata 0.1.99 as the app brings it, and its smallest model, Inkling-2-Mini in SQ-10 (11.7 GB): on Windows PCs of GitHub (17 GB of memory) and on Macs of GitHub with macOS 15 and 26 (7.5 GB). These PCs have no graphics card. There a small program answered in place of NVIDIA's own, so that the app saw an RTX 3080 Ti. What Strata says when there is no card behind it was tried first. After that its server ran with the engine that Strata has for tests: it writes one fixed answer, and all the rest is real.

| | |
|---|---|
| A PC without a graphics card | Neither Strata nor Betelgeuse is offered, and refused with a reason |
| Strata, brought with one click | Works. 9 to 25 seconds on Windows, 3 on the Mac. Stopping it on its way works too |
| A model ordered before Strata is there | Strata comes first and the model after it, without a second click |
| The model, brought by Strata's own setup | Works. Two to three minutes for 11.7 GB, as large as the list says. The first one takes a minute and a half longer, because its engine comes with it |
| Stopping on the way, and going on | Works, and what was there is kept |
| The app ended by force on the way | Nothing of it runs on. After the next start the download goes on by itself |
| Giving up | Nothing stays behind |
| Half a gigabyte cut off the finished model | Noticed before the next start, and the file comes once more |
| Starting without a real card | Ends after 5 seconds with a reason, and nothing keeps running |
| The start of its server | 1 to 4 seconds, without a real engine |
| Answers, thinking apart from them, going on with a chat | Works |
| Another program that asks through the app | Gets the answer piece by piece |
| Another memory for conversations | The setup goes over the model once more, in 4 to 6 seconds, and downloads nothing |
| Stopping an answer | Works, and the next one comes |
| Two questions at the same time | Both are answered, but the engine for tests writes only one at a time |
| Somebody without the key | Gets no answer. The server listens only on this computer, and the key is not in its command line |
| What it writes down | Nothing of what was said |
| Strata ended by force | The next question loads the model again |
| Taking the model out of memory, deleting it, removing Strata, closing the app | Nothing stays behind |

**Still to be tried:** all that needs its engine, so real answers, pictures, two answers at the same time, speed and memory, on cards by NVIDIA, AMD and Intel and on a Mac. The other ten models of the list were not brought.

## The video editor: what was really checked

On 27 December 2026, on the same Mac with 8 GB, with the real programs that the app brings, in Chrome and in the browser part of macOS. The video was made for this: 30 seconds in 1080p with three scenes and a computer voice that says "um" and "uh":

| | |
|---|---|
| FFmpeg, brought from GitHub with one click | Works, in 7 seconds |
| Getting the video ready: a small copy, its sound, its scenes, stills | Works, in 0.6 seconds |
| Playing across five clips, pulling a clip and its end, taking steps back, titles, music, other formats | Works |
| What is said, written down by Whisper large v3 turbo | Works, in 5 to 7 seconds. All words right |
| Pauses and ums | 9 pauses and 5 ums went with one click |
| The finished video, 21 seconds in 720p | Works, in 4 seconds. The words stand where the editor showed them |
| Cuts | A flash and a tone at the same moment stay together, to the very picture |
| Qwen3.5 4B on this Mac, asked in four sentences: cut silences and ums, put a title for three seconds, make it vertical with English subtitles, keep only the part about photos | All four done right, in 20 to 53 seconds each |

On Windows the three tests with a real FFmpeg (7.1.1, not the one that the app brings) pass since the same day: all kinds of videos are got ready, a cut is exact to the picture, and a list of files that pretends to be a video is refused. Titles were drawn there in Latin, Greek, Cyrillic, Hebrew, Arabic, Chinese, Japanese, Korean, Thai, Tamil and Hindi letters and with emojis, and all of them can be read.

With the programs that the app brings a whole video was cut [on Windows](#on-windows-without-a-graphics-card-what-was-really-checked). **Still to be tried:** a real recording by a camera, long videos, a model that looks at real scenes, and real translations.

## On Windows without a graphics card: what was really checked

On 27 December 2026 on computers of GitHub: Windows Server 2025 that had never seen the app, four threads of a server processor, 16 GB of RAM and no graphics card. The finished app brought every program and every model by itself:

| | |
|---|---|
| llama.cpp and the programs for pictures, sounds and videos, each with one click | Works, in 1 to 4 seconds on that line |
| A search on Hugging Face and two models from there, one of them stopped and continued | Works |
| Qwen3.5 4B | Ready after 3.5 seconds. It writes 6 tokens a second |
| A price read out of a file of a project, and a new file with a sum | Both right, after about a minute each |
| Two models at once | Both answer at the same time |
| Optimize with Qwen3 0.6B | Works, in 79 seconds. The model writes 90 tokens a second instead of 75, because every thread works |
| Removing the models and llama.cpp | Nothing is left, neither a file nor a running program |
| A sentence, read aloud by Kokoro and written down by Qwen3-ASR | Works, in 5 and 2 seconds together with loading the models. All words right |
| VoxCPM2 | Needs graphics, and the app says so |
| The video editor: 24 seconds with pauses, "um" and "uh", and three wishes to Qwen3.5 4B | All three done right, in 23 to 54 seconds each. Whisper wrote down all words right. The finished video in 720 × 1280 was there after 4 seconds |
| A picture with Z-Image-Turbo, the smaller one, 512 × 512 | Works, in 7 minutes |
| A video with FastWan 2.2, 1 second in 416 × 256 | Works, in 5 minutes |
| A song of 30 seconds with ACE-Step 1.5 | Works, in 6 minutes. Whisper understood the words that are sung: they are those of the text |
| A sound with MOSS-SoundEffect 2.0, 4 seconds with 30 steps | Works, in 40 minutes. By its measurements it is an even noise over all pitches, as rain is. Nobody has listened to it yet |

**Still to be tried:** the same with a graphics card.

## Remaining

1. A check of every provider with a real key, and of Tavily. Each result goes into the table above with its date. The same for a bot at Telegram and at Discord, and for Tailscale with a phone.
2. Several real PCs in one network.
3. A question to each of the five websites, taken there by a person.
4. A job from Claude Code, Codex and Gemini CLI.
5. The checks of the window in the repository.

What comes after that is in the [roadmap](ROADMAP.md).

## Known faults and limits

No fault is known that is not fixed. These limits are:

- The installer is not signed, so Windows warns before it runs. The app for the Mac is not signed by Apple either: macOS blocks it when a browser has loaded it, and not when it came with the line. After an update with the line macOS asks once for the password because of the keys.
- The first start after installing can take a few seconds longer, because the virus scanner looks at the new program.
- Where Windows' *Controlled folder access* is on, projects in Documents, Pictures and similar folders cannot be changed until the app is allowed there. The app says so.
- Windows, and Macs with a chip by Apple. On a Mac there are no administrator rights for a chat. Linux has no package and no safe place for keys yet.
- Version 0.1.0 cannot update itself. Who still has it installs the newest version once by hand.
- The first start of llama.cpp needs the Visual C++ runtime by Microsoft. Most PCs have it. Where it is missing, the app says so and gives the address.
- Tool servers that need a sign-in page (OAuth) or ask back during a call do not work yet.
- The live view has no sound, no downloads, no files for a page, and no pickers for dates and colours. A screen reader is told only the title of the page.
- The small voice, Kokoro, reads nothing but English. The one for 30 languages needs a graphics card.
- Whoever repeats exactly what is being read aloud is taken for its echo.
- A voice message to a bot goes on to the model as a sound. Only a model that takes sounds can answer it.
- A bot takes files up to 20 MB, and sends at most ten pictures back with an answer. The rest is in the app.
- A helper has to be on. The app cannot wake it, and a closed lid or *Sleep* in the start menu counts more than its wish to stay awake. New versions are installed at the helper itself.
- One model runs on one PC and is not spread over several.
- Models for MLX see no pictures here. MLX needs macOS 15 or newer.
- OpenVINO comes only for Windows with a chip by Intel, and does not use the small extra chip for AI (NPU).
- *Optimize* does not measure models for MLX, OpenVINO and Strata, and none that Betelgeuse runs.
- Strata only runs the models in the list of the app, and Betelgeuse only comes for Windows. Neither has run on a graphics card with this app yet.
- How much is left at a chat website cannot be seen from here, and how much a chat there holds is a careful guess.
- Other programs cannot get embeddings, pictures or speech from the app.
- Music and sounds show no percentage while they are being made, because the program does not say how far it is.
- Pictures, music and the rest are made on this computer only, not on a helper. Reading aloud can be given to one.
- The video editor has one row of pictures and no transitions. A model knows a scene from three stills and can miss what happens between them. The user has to say which language is spoken.
- Loudness of more than 100 % is only heard in the finished video, not in the editor.
- Planned jobs need the app to be open and the PC to be on. A start can be about fifteen seconds late.
- A yes for a skill in a project covers its files, but not what a link or a folder such as `node_modules` in it holds. Before the yes the app says when there is something like that.
- The browser tools give models the page as text. The picture of a page is only for the user. What the app cannot recognise on a page stands in [Security](SECURITY.md).
- Not tried by hand: a click on the icon beside the clock (its menu commands were tried), opening a link in the everyday browser, and saving a file from inside the desktop window (it works in Chrome).

## Blockers

Real checks need keys from people who have an account at a provider, a bot, or a network at Tailscale, and for several PCs a second one. Nothing else in the code waits for them.

## Tests last executed

Version 0.15.0 on 31 December 2026 with Rust 1.100, on Windows 11 and on a Mac with an M1. GitHub runs all but the last two rows on its own Windows and Mac computers before every release. Those two were last run with 0.13.0. With 0.14.0 the real llama.cpp ran in the whole app on GitHub's computers, beside the real MLX and the real OpenVINO. What ran of Strata stands in [its own chapter](#strata-what-was-really-checked).

| | Windows | Mac |
|---|---|---|
| `cargo test --locked` | 1,176 passed | 1,186 passed |
| `cargo test --locked -p desktop` | 8 passed | 14 passed |
| `cargo clippy --locked --all-targets`, also for the desktop program | nothing to report | nothing to report |
| `npm run check`, `npm test` | types are right, 192 passed | the same |
| The three tests by hand with the real FFmpeg | passed | passed |
| The seven tests by hand with the real llama.cpp | not run. What was tried in the app stands [above](#models-on-your-own-pc-what-was-really-checked) | each of them passed when its part was built |

Version 0.1.0 on 24 December 2026, on Windows 11 with Rust 1.100 and Node.js 26.2, and by GitHub on Windows Server 2025 with Microsoft's compiler: 456 tests of the engine and 5 of the desktop program passed.

Most tests that Cargo calls "ignored" are not skipped checks: they are small servers that other tests start. Seven start the real llama.cpp and run only by hand ([Tests](TESTING.md#tests-with-a-real-model-on-this-computer)).

## Next recommended action

Connect Google AI Studio, OpenRouter and Groq with real keys and run *Full check* on each. Then, on Windows and with a graphics card: llama.cpp, Strata, Betelgeuse, pictures, videos, music and voices as the app brings them, a real microphone, and a second PC. Write the outcome into the tables above.
