# 35. Jobs that start by themselves

2026-12-26

**Context.** Some work comes again and again, and some should begin when something has happened: files have changed, or a free allowance is back. Nobody sits there when it starts. So whatever goes wrong goes wrong again and again, and it uses up what the user wanted to keep for themselves.

**Decision.**

- **No model decides when something starts.** The user says it once, and plain code works out the moment. Models have no tool to plan jobs either.
- **What is kept is what the user said,** such as "08:00 on Mondays", and never a list of moments. So 08:00 stays 08:00 when summer time begins or the PC moves to another country. A month that is too short has its last day instead. An interval counts from the planned time, not from the moment at which the app got to it.
- **What starts is an ordinary run** in an ordinary chat, with everything that belongs to one: stop, go on after a crash, wait for an allowance, take changes back. It only knows which job it comes from.
- **It has fewer rights than a question of the user.** At first it may only look: tools that change something are not even offered. If the user allows more, the rights of the project count, and questions wait. It never gets administrator rights. It never uses a model that costs something, even when the user has picked one and allowed that elsewhere, because that yes was for a question they asked themselves. What it starts in the background ends with it.
- **One start at a time.** The same job never runs twice at once, and of several that are due together each one starts after the other, so that they do not take an allowance away from each other.
- **What was missed is made up for once,** however many times it was, and not at all when the next time is less than an hour away. If a job is left out, the list says why.
- **Files are compared, not watched:** their names, sizes and times, against a list from the last start that is kept in the database. So changes count that were made while the app was closed. A job starts only after a while without any change. Looking takes at most a hundredth of the time, even in a large folder.
- **A job does not start itself.** What planned jobs have changed is known from the ledger, and each file is compared with the state in which they left it. Not everything that a program writes is in the ledger, so whatever was written while one of theirs was at work counts as theirs, too. The same goes for changes that the user takes back.
- **An allowance is back** when less than a tenth of it was left and now there is at least half. A service that does not say how much is left counts from its refusal until the end of the pause.
- **A plan is a yes that holds again and again.** So a backup from another computer brings its plans along switched off. An older backup of this computer switches off whatever is not planned like that today.
- **Nothing is learned from such a chat,** unless the user has written something there themselves. The same job every day says nothing new about them.

**Alternatives.** The task scheduler of Windows could start the app at a time. But then it would have to be told about every change, it knows nothing of files and allowances, and it would work differently on every system. Notes from the file system about each change are quicker than comparing. They get lost while the app is closed and when many come at once, and they do not say who has made a change. Lines of cron can say more than the form, but few people can read them.

**Consequences.** The PC has to be on and the app open. The page says so and offers both switches for it. A start can be fifteen seconds late, and later when many are due at once. If the user works on a file in the very seconds in which a program of a planned job runs in the same project, that change starts nothing. A project with more than 20,000 files that fit needs a pattern.
