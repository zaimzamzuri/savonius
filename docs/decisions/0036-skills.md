# 36. Skills

2026-12-26

**Context.** Some work should be done in the same way every time, and nobody wants to explain it anew each time. There is a format for such instructions already: a folder with a file `SKILL.md`, described at [agentskills.io](https://agentskills.io) and used by Claude Code and other programs. Such a folder can also bring programs along. Whatever else comes from outside is information for a model. This is meant to be followed, so it needs more care than any other text.

**Decision.**

- **The open format and nothing of our own.** A skill that was made here works elsewhere, and the other way round. Heads with small faults are read as other programs read them. What the app does not know in a head stays there when the user changes something else.
- **Three steps, as the format has them.** A model always knows the names and what each skill is for. It reads the instructions when one fits, and its other files only when the instructions send it there. So a skill that nobody needs costs little.
- **The list is the same for every question,** in the order of the names. So a model on the user's own PC does not have to read it again. When there is no room for all of it, every description gets shorter by the same measure. No name is left out, because a model never uses what it does not know about.
- **The user can call one by its name,** with a `/` at the beginning of a message. Its words go along with the question as they are at that moment. What is not the name of a skill is an ordinary word.
- **A skill has no rights.** It can say that it wants to use tools without a question. The app shows that and does not do it.
- **The user's own are on, and those of a project wait for a yes.** The user has written the first ones, or has looked at them before they came in. The others came with a folder that may be from anybody. The yes holds for a fingerprint of all files of a skill. One letter more, and it waits again.
- **Programs get its files by name,** such as `skill:pdf/scripts/fill.py`. A remembered yes and the ledger have this name, and so does whatever the program says. No model sees where the files really lie. When a skill changes, yeses that were remembered for its files are gone.
- **Instructions hold until the work is done.** When a long job has to make room, the results of other tools get shorter. Instructions go along whole or not at all, because half of them would lead astray. If there is no room for them, a line says how to read them again.
- **Small models are told plainly what to do.** Qwen3.5 4B was asked the same two questions again and again. With the first words we had around a skill, it never kept the first line that the skill asks for, in 16 answers. "Do what they say, step by step, and give the answer the form they ask for", said before the instructions and once more after them, brought it to 26 of 32.
- **The tool offers nothing that has no use.** Such a model fills in every field it is given. Offered other files where there are none, it made up a name. Offered a search, it looked in the instructions for words of the question, found nothing, and never saw what the skill says. So a skill's other files and the search in them are offered only where a skill has such files, and instructions come whole whenever they fit into one answer, whatever else is asked for.
- **Other programs that ask the app** get only the skills of their project. What the user has written down for themselves is none of their business.

**Alternatives.** A note of the Brain could hold the same text. But a note is information and never something to be followed, and it has no files. To put all instructions in front of every question would be simplest, and would use up the allowance. The app could copy the skills of a project into its own folder after a yes, and would not have to compare them any more. But soon there would be two versions of each.

**Consequences.** The fingerprint is worked out from all files whenever a run starts and whenever a skill is read. So a skill may have at most 500 files and 20 MB. Folders that programs fill by themselves, such as `node_modules` and `.venv`, are not part of it. Where a skill in a project has one, the app says so before the yes. And a skill can still mislead a model, as every text can. What comes of that is decided by the rules of the project, not by the skill.
