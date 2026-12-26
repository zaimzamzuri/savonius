# Tools

What models can do on your computer, and the one way every tool call goes.

## The way of a call

Built-in tools, tools of the engine and tools of MCP servers all pass the same gate (`crates/engine/src/toolbox.rs`):

1. **Name.** Only exact names. A tool that is switched off, or that the role of an agent may not use, does not exist.
2. **Arguments.** Checked against the JSON schema of the tool. A mistake goes back to the model with one line that says what was wrong.
3. **Plan.** The tool says what it would do, for example which file it changes and how, without doing it.
4. **Ledger.** The call is written down as `REQUESTED`, with a hash of its arguments. What would be typed into a field for a password is left out.
5. **Permission.** Your rules and the mode of the project decide: go on, ask, or no.
6. **Work.** With a time limit (120 seconds for a command) and a size limit (24 KB of output for the model). Keys are hidden before anything else happens with the output. If it is longer, it is kept as a file, and the model gets the beginning and the end, with a line that says how to read on.
7. **Result.** Text from outside is marked as information, also what a page says in an error, and the ledger gets the outcome.

Reading can happen side by side. Everything else waits for what came before it. When a model repeats the same call without anything having changed, it is told so, and after that it has to come to an end.

After a crash, a call that was only requested can still be done. One that was running and may have changed something becomes `OUTCOME_UNKNOWN` and is never repeated by itself.

## The tools

| Group | Tools |
|---|---|
| **look** | `list_directory`, `read_file`, `search_files`, `search_in_files`, `retrieve_relevant_context` |
| **change** | `write_file`, `apply_patch`, `create_directory`, `move_file`, `delete_file` |
| **run** | `run_command`, `run_tests`, `lint_code`, `compile_project`, `inspect_process`, `cancel_process` |
| **admin** | `run_as_admin` (only on Windows) |
| **git** | `git_status`, `git_diff`, `git_log`, `git_show`, `create_branch`, `commit_changes`, `merge_changes` |
| **web** | `fetch_url`, `web_search` |
| **browser** | `browser_open`, `browser_inspect`, `browser_interact` |
| **database** | `inspect_schema`, `execute_read_query`, `execute_write_query` (SQLite files) |
| **documents** | `extract_text`, `search_document`, `summarize_document` (PDF, Word, Excel, PowerPoint) |
| **helpers** | `calculator`, `date_time`, `token_counter`, `validate_json`, `transform_text` |
| **media** | `make_picture`, `make_video`, `make_music`, `make_sound`, `make_speech` |
| **video** | `open_video`, `read_video`, `edit_video` |
| **notes** | `remember`, `search_notes` |
| **skills** | `use_skill` |
| **plan** | `update_plan` |
| **team** | `delegate_task`, `delegate_parallel`, `check_progress`, `cancel_task`, `merge_results`, `review_result` |
| **engine** | `check_quota`, `request_approval` |

`read_result` belongs to no group. It comes along whenever a tool is offered whose results can be long, and reads on in any earlier result of the conversation: from a line on, or the lines with some words.

When a model asks for several things at once and they do not fit into its memory together, it gets the first ones whole. In the place of the others it reads that they have to wait, and with which tool it gets them. Asking again for these does not count as going in circles.

The five tools for media are only offered when a model for that kind of thing is on this computer. They cost nothing and change nothing, so they need no yes. With a `path` the file is also saved in the project, and then the rules for changes hold: a question if the project wants one, a claim on the file in a team, and the way back.

The three tools for videos work in the [editor](GUIDE.md#cut-your-videos) beside the chat, and are only offered when FFmpeg is there. `read_video` gives the timeline, the words or the scenes as text, with all times in seconds. `edit_video` takes a list of changes that become one step: either all of them happen or none. They need no yes, because no file of the user is changed and every step can be taken back. The finished video can only be ordered by the user.

The description of a tool costs tokens with every request, so a model gets only the groups its question needs. Words in the question open a group, and a model can ask for another one. Groups and words are in [config/kits.toml](../config/kits.toml), and you can change them under Settings > Texts and roles.

## Skills

`use_skill` shows the instructions of a [skill](GUIDE.md#skills), or one of its other files ([why it is made like this](decisions/0036-skills.md)).

- **When it is there:** as soon as there is one skill that can be used. Their names are a fixed list in the description of the tool, so a model cannot ask for one that does not exist. A quick answer (Instant) goes without, unless the question speaks of skills or you have called one in this chat.
- **What goes along with every question** is the list of names and what each skill is for: at most 1,500 tokens, or what you choose under Settings > Tools > *Room for the list of skills*. If that is too little, every description gets shorter by the same measure. The names always stay.
- **Long ones** come page by page, like every long text.
- **For programs** a file of a skill has a name such as `skill:pdf/scripts/fill.py`. `run_command` puts the real place there when the program starts. The model, your rules and the ledger only know the name.
- **What the head of a `SKILL.md` may have:** `name` and `description` are needed. `license`, `compatibility` and `allowed-tools` are shown to you, and the last one has no effect. `disable-model-invocation: true` is the switch *Only when I call it*. Everything else stays in the file as it is.

## The browser

`fetch_url` reads a page as it comes from the server. Many pages show little without their scripts, and some things have to be tried out: a form, a menu, a shop you are building. For those, models can use a real browser: the Edge or Chrome that is on your PC, without a window ([why](decisions/0016-a-browser-for-agents.md)).

- **Every agent has a page of its own**, in an empty profile. Nobody is signed in there, and nothing of your own browser is in it. It is closed and deleted when the agent's task is done, at the latest at the end of the run, and after ten minutes without use. While a question waits for you, it stays open. At most three are open at the same time.
- **The page is text.** Everything that can be used has a number:

  ```
  Page: Paper boats
  http://localhost:3000/

  [1 field "Your name": empty, required]
  [2 field "How many": "1"]
  [3 choice "Colour": "White", or "Red", "Blue"]
  [4 button "Order"]
  ```

- **One call does many steps**, because each call costs a request: type into 1, choose in 3, click 4. They stop at the first that does not work, and at anything that is no longer what you agreed to. The answer says what is new on the page.
- **Pictures are for you.** They appear in the chat and are kept with the run. Models get the text, also those that could see.
- **Errors of the page's scripts** can be read, which helps when a model looks for a fault in your own site.
- **A page of a program on your computer** opens once you have listed it under Settings > Tools, for example `localhost:3000`. Pages from the internet still cannot reach that program.
- **The pages of the project itself** need no server and no entry in a list. The app shows its folder to its own browsers under a name of its own, such as `http://tea-shop.localhost/`, and models are told this address. Opening it asks as for any other site, because the page can load and send things on the internet. Using it afterwards does not ask, because there is nobody behind its buttons. Hidden files and files that usually hold passwords are not shown.
- **You can look on.** While an agent has a page open, the [live view](GUIDE.md#the-live-view) shows it.
- A page stays on its site. Another site has to be opened with `browser_open`, and that asks again. Other programs, passkeys, downloads, uploads, the camera, the microphone, the clipboard and your location are refused.

Which browser is used stands under Settings > Tools > *Browser for agents*. Without one, these tools are not offered to models.

## Administrator rights

`run_as_admin` runs one program in the project's folder, as `run_command` does, with administrator rights ([why it is made like this](decisions/0023-administrator-rights-for-one-chat.md)).

- **Who gets it:** the agent you talk to in a chat with a project that is not set to "look only". Its helpers, teams and other programs do not.
- **The first call** asks you in the app, and after your yes Windows asks as well. From then on the rights are on for this chat, and further calls ask only in the app. The shield above the messages switches them on beforehand, and off again.
- **What was agreed to is what runs.** The program and the project's files that the command names are looked at once more before the start. If one of them changed, nothing runs, and the model is told to ask again.
- **When the rights end** during a command, the call becomes `OUTCOME_UNKNOWN`.
- **Your numbers:** Settings > Tools says after how many minutes without use they end, and whether agents may ask at all in a chat where you did not switch them on yourself.

## Permissions

What the mode of a project means, for calls without a rule of yours:

| | Look only | Ask me first | May change files | May work alone |
|---|---|---|---|---|
| Read files | yes | yes | yes | yes |
| Change a file | no | asks | yes | yes |
| The project's own tests, checks and builds | no | asks | asks | yes |
| Any other program | no | asks | asks | asks |
| Any program with administrator rights | no | asks every time | asks every time | asks every time |
| Delete | no | asks | asks | asks |
| Commit, merge | no | asks | asks | asks |
| Open a web page | asks | asks | asks | asks |
| Press a button on a page of the project itself, once it is open | yes | yes | yes | yes |
| Press a button on any other web page, type a password, or anything else that could send or change something there | asks every time | asks every time | asks every time | asks every time |

- A question can be answered for this one time, for the conversation, the project or everywhere. A yes that is kept covers exactly what you saw: this one command with every word of it, in this folder, or this one site. "cargo test" says nothing about "cargo test --all" ([why](decisions/0015-what-a-yes-covers.md)).
- To allow more at once, write a rule yourself under *Tools > What is allowed*: "npm run *" covers every script of the project, and for tools that change files "src/" covers everything in that folder.
- The question shows everything: all words of the command, the folder, whether it goes on in the background, and signs that you would otherwise not see. Only keys that the app itself keeps are hidden.
- Sites listed under Settings > Tools do not ask, not even for a button. The exception is a project that is set to "look only": there, whatever could send something asks every time. Web search does not ask, because it goes to the service you set up yourself. In a project marked "Not for training" or "Private" that can only be a SearXNG server of your own, because Tavily keeps what is searched for.
- What is dangerous asks every time, whatever was allowed before. The list is in [Security](SECURITY.md#tools).
- A planned job that may only look counts as "look only" in every project, and outside of one. It cannot change the notebook of the user or stop their programs either.
- A "no" beats every "yes". You see and change all rules under *Tools > What is allowed*.
- When nobody is there to answer, as with a request from another program, a question counts as no.
- In a chat through Telegram or Discord the question comes there. But whatever deletes something or is dangerous needs the yes in the app itself, also if you allowed it for good, and there are no administrator rights ([why](decisions/0026-chats-from-elsewhere.md)).
- In Deep Work, agents write in a copy of the project without asking. The finished work counts as one change of the project: you are asked once, with all of it in view, or not at all where models may change files. If it deletes files, or files you changed in the meantime, it always asks. A file that changes while the question is open makes the app ask again.

## Taking changes back

Before a file is changed, moved or deleted, its old state is kept. *Take this change back* restores it, as long as nobody has changed the file again since then, and *Bring it back* does the opposite.

What programs and Git change in the files of a project counts too. The app compares the folder before and after with a copy that it keeps in its own data. That takes a moment in large projects, and Settings > Tools > *Notice what commands change* switches it off. It leaves out what `.gitignore` names, folders such as `node_modules`, files that usually hold passwords, files above 20 MB, and whatever a program does outside of the project. A project with more than 20,000 files or 300 MB is not watched in this way.

*Go back to before this step* takes back everything from one step on ([why it is made like this](decisions/0031-long-work-with-changing-models.md)). First it shows what would happen to each file:

| | |
|---|---|
| Only agents have changed it | It becomes what it was then |
| Somebody else has changed it since | It stays as it is, unless you say otherwise |
| Nobody has kept what was in it | It stays as it is, and the list says so |

What a step has done elsewhere stays done: something that was sent, a program that was installed. The list names it. What is there now is kept, so going back can be taken back as well. Changes that were made on another computer, before you moved here with a backup, cannot be taken back.

## Tool servers (MCP)

*Tools > Tool servers* adds programs or addresses that speak the Model Context Protocol. You can paste what their manual gives you: the settings of another app, a command or an address.

- Supported versions: 2026-07-28, 2025-11-25, 2025-06-18, 2025-03-26 and 2024-11-05, over pipes and over HTTP.
- Before the first start you see the exact program, its arguments and variables. Any change needs a new yes, and what you had allowed for its tools ends with it.
- Their tools get the name of the server in front, so they can never pose as a built-in tool.
- What a server says about its tools can make a question stricter by itself, and milder only if you say that you believe this server.
- Strict free mode uses a server only when you have confirmed that it costs nothing. The app cannot see that.
- Not supported: signing in through a web page (OAuth; a token as a header works), the old transport with HTTP and SSE, servers that ask back during a call, and prompts and resources of servers.

## Adding a built-in tool

A tool is a name, a description, a JSON schema, a `plan` that changes nothing, and a `run`. Put it next to its relatives in `crates/tools/src`, add it to a group in `config/kits.toml`, and give it a test for each way it can go wrong. Whatever deletes, runs, sends or costs has to say so in its plan: the gate believes only that.
