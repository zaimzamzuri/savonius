# Database and files

Everything the app keeps is in one folder on your computer:

```
%LOCALAPPDATA%\my.zaimzamzuri.savonius\data        on Windows
~/Library/my.zaimzamzuri.savonius/data             on a Mac
```

`--data FOLDER` uses another one, for the app and for the command line. *Settings > Data* opens the folder.

| | |
|---|---|
| `app.db` | The database (SQLite) |
| `artifacts\` | Attached files, files that agents made, long results, and old versions of changed files |
| `copies\` | Copies of projects that teams work in. Deleted a week after the job |
| `mirror\` | The files of projects as they were at the last look, to see what a program changes there |
| `backups\` | Copies of everything, unless you chose another folder |
| `backups.json` | Fingerprints of the copies that were made here. Any other file counts as one [from elsewhere](SECURITY.md#backups-from-elsewhere) |
| `skills\` | Your own skills, each in a folder with its `SKILL.md` |
| `models\` | Models that run on this computer, unless you chose another folder |
| `llama.cpp\`, `stable-diffusion.cpp\`, `audio.cpp\`, on a Mac also `mlx\`, with a chip by Intel also `openvino\`, with a graphics card also `strata\` and `betelgeuse\` | The programs that run them |
| `updates\` | The note about the newest version, and its installer until it has run |
| `logs\` | One file a day, kept for 14 days |
| `servers\` | Working folders of tool servers |
| `providers\*.toml`, `prompts.toml`, `roles.toml`, `kits.toml`, `benchmarks.toml` | Your own versions of the app's data files, only if you made some |
| `lock`, `open.json` | Show that the app is running |

Keys are not here. They are in the Windows Credential Manager, and on a Mac in the keychain.

## Tables

The schema with comments is in [migrations/0001_init.sql](../migrations/0001_init.sql), [migrations/0002_local.sql](../migrations/0002_local.sql), [migrations/0003_away.sql](../migrations/0003_away.sql), [migrations/0004_pcs.sql](../migrations/0004_pcs.sql), [migrations/0005_brain.sql](../migrations/0005_brain.sql), [migrations/0006_websites.sql](../migrations/0006_websites.sql), [migrations/0007_programs.sql](../migrations/0007_programs.sql), [migrations/0008_planned.sql](../migrations/0008_planned.sql), [migrations/0009_skills.sql](../migrations/0009_skills.sql), [migrations/0010_media.sql](../migrations/0010_media.sql), [migrations/0011_films.sql](../migrations/0011_films.sql) and [migrations/0012_workflows.sql](../migrations/0012_workflows.sql).

| Tables | What they hold |
|---|---|
| `settings` | Only what differs from the defaults |
| `providers`, `provider_accounts`, `models`, `model_routes`, `route_state` | What you connected, what is there, and how it did lately. For a key only the name under which it lies in the safe of the system |
| `quota_buckets`, `quota_reservations` | Allowances, and the ledger they are counted from |
| `projects`, `memories`, `documents`, `document_chunks` | Folders with their rules, the notes of the Brain, and the search index |
| `meanings`, `chunk_meanings` | What notes and pieces of files mean, as 1,024 small numbers each, with the name of the model that made them |
| `conversations`, `messages` | Chats |
| `runs`, `tasks`, `task_dependencies`, `run_events`, `checkpoints` | What was asked for, the plan, what happened, and where to go on after a crash |
| `model_requests` | Every request: route, reasons for it, tokens, times, outcome |
| `tool_executions`, `approvals`, `permissions` | Every tool call, every question to you, and your rules |
| `planned_jobs` | What starts by itself and when, and what it compares the files or allowances with |
| `project_skills` | Skills in projects that have your yes, each with the fingerprint of what you saw |
| `artifacts` | Names and hashes of the files in `artifacts\` |
| `local_models`, `local_downloads` | Settings and measurements of the models on this PC, and downloads that are not finished. Which models there are is read from the folder itself |
| `media` | What was made here, or is still to be made: the words, the values and the seed. The files are in `artifacts\` |
| `workflows` | Workflows taken over from your ComfyUI, each with its nodes and the values that stand in the form |
| `films`, `film_files`, `film_steps` | Videos in the editor: the files they are made of with what is said and seen in them, and every state of the film. The files themselves stay where they are |
| `search_credits` | What web searches took from the free credits of a search service |
| `benchmark_runs`, `benchmark_results` | Tests and their marks |
| `bots`, `bot_chats` | Your bots at Telegram and Discord, whom they listen to, and which chat goes on where. Their tokens lie where the keys are |
| `bot_letters`, `bot_answers` | Messages to a bot that were not asked yet, and how much of an answer has arrived there |
| `devices` | Devices that may open the app from elsewhere, each with the hash of its key |
| `pcs` | Your other PCs: those that help this one, and the one that this one helps. Each with the public half of its key, and with what it said about itself the last time |
| `errands`, `web_chats` | Texts that you take to a chat website, and which chats there belong to a conversation. An address only if you wrote it down |
| `answers`, `threads` | Answers that another program can go on from, and the names it gave to its conversations |
| `repeats` | What a request with an `Idempotency-Key` has led to, for a day |
| `mcp_servers`, `api_keys`, `audit` | Tool servers, hashes of keys for other programs, and a list of changes that matter for safety |

`messages_fts`, `memories_fts` and `document_chunks_fts` are indexes for the full-text search.

## Rules

- Times are UTC milliseconds, money is US dollars, and an unknown number is `NULL`, never 0.
- One connection writes, in WAL mode, and foreign keys are on. A program that finds the database busy waits up to ten seconds.
- What is left of an allowance is never stored. It is worked out from `quota_reservations` each time, and for web searches from `search_credits`.
- What the user deletes is gone from every table and from the disk, also the texts that tools were asked to work with.

## Changing the schema

Each file in `migrations/` is applied once, in order, in one transaction. Before that the app makes a copy (`app.before-N.db`). A file that has been released is never changed: a new one is added. Data written by a newer version of the app is refused with a clear message instead of being guessed at.

## Backups

A backup is one SQLite file with everything, and any program for SQLite can open it ([decision 14](decisions/0014-backups.md)). To look into the live database, make a backup first and open that.

Models on this PC and the programs that run them are not in it, because they can be downloaded again. The same goes for the small copies of videos, which the editor makes anew. Bringing a backup back leaves them, and what is known about them, as they are. The same goes for your bots, devices and other PCs: who may come in from elsewhere is decided by today, not by the backup.

## How long things are kept

| | Usual | Setting |
|---|---|---|
| Chats | Until you delete them | Settings > Data |
| Notes of the Brain | Until you delete them | The page *Brain* |
| What was made on the page *Media* | Until you delete it | The page itself |
| Videos in the editor | Until you delete them. Each keeps its last 200 states | The page *Video editor* |
| Details of jobs (steps, events) | 90 days | Settings > Data |
| Answers for other programs | As long as details of jobs, counted from their last use, and at most 100 MB for each key | Settings > Data |
| Log | 14 days | Settings > Data |
| Rows of the ledger | 40 days, those of one-time allowances for good | |
| Backups made by the app | The last five | Settings > Data |
