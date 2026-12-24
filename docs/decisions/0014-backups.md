# 14. Backups in one file, brought back at a start

2026-12-24

**Context.** Everything the user has is in one folder: a database that is written all the time, own texts, own provider profiles, attached files. Copying the folder while the app works can give a broken copy. And bringing an old state back must not make the app forget things that cost money or trust.

**Decision.**

- A backup is one SQLite file: the database as `VACUUM INTO` writes it, with two more tables for what it is and for the files beside it. Any program for SQLite can open it. Keys are not in it, because they are not in the database ([rule 3](../../CLAUDE.md)). Not in it either: copies of projects, folders of tool servers, the log.
- The app makes one every seven days in a quiet moment and keeps five. Those the user makes stay. The folder can be on another drive. All three are settings.
- A backup is brought back at the next start, before anything is open. The present state becomes a backup first. The new database is finished under another name, brought up to date and put in place in a single step. If anything goes wrong before that, everything stays as it was, and the user is told. After two tries that were cut off, the app starts with what it has.
- Some things are taken from today and not from the backup, because forgetting them would harm the user: what is used of the allowances, and routes that were switched off after a charge. If the backup is from this same data, also strict free mode if it is on now, what was forbidden since, and every yes, key or freedom that was taken back since.
- The app keeps a list of the fingerprints of its own copies. A file that is not on it may come from the old computer or from a stranger, and the app cannot tell which. So it brings everything except power: [Security](../SECURITY.md#backups-from-elsewhere) has the list. The code for it is one file, `foreign.rs`, that runs on the new database before it is put in place.
- Before such a file is looked at, its indexes are made again and its structure is compared with ours, down to the words of every trigger. An index can say something else than its table, and a trigger would go on working inside the app.
- The database that a file from elsewhere becomes counts as data of its own from then on. So the copy that was made just before brings back all of the earlier state, also what was allowed in it.
- Names of files in a backup may only lead to the known places. A backup from a newer app, a damaged one or a file of something else is refused before anything is touched.
- When the database cannot be read at a start, the app offers the newest backup of its own that is in order. The damaged files are kept in a folder of their own.
- Chats can also be saved as a zip file with one text file each, for use without the app.

**Alternatives.** Signing every backup with a key in the credential manager would do the same as the list, and needs one more secret. Asking about each permission while a file is brought in would teach people to click "yes" twenty times. A zip of the folder needs a second format and a step that puts database and files together again. Bringing a backup back while the app works would mean changing every open part under its feet.

**Consequences.** The file has no password: whoever has it can read the chats, and the app says so. On another computer each account asks for its key, and what was allowed on the old one is asked once more. After bringing an old state back, chats made since then are in the backup that was made just before.
