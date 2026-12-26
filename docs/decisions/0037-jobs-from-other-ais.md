# 37. Jobs from other AIs

2026-12-26

**Context.** Other AIs on the same computer, such as Claude Code, can ask models through the app's address. They could not hand in a whole job, do something else meanwhile, and come back for the answer. What nearly all of them speak is the [Model Context Protocol](https://modelcontextprotocol.io), and the app knows it already from [the other side](0011-tool-servers.md). Such an AI follows what it reads, and somebody may have written that to mislead it. So what it asks for is not what the user wants for sure.

**Decision.**

- **Four tools and no more:** start a job, look at it, stop it, list one's own. Their descriptions go along with every question that the other AI asks its model, so each of them costs. They name the projects of this key and what can be done there.
- **A job is a run like any other,** with the same tools, limits, ledger and way back. The user sees it under *Agent runs* with the name of the program, and its conversation lies in the archive.
- **Nobody is there to say yes,** so whatever would have to be asked is refused. The other AI cannot say yes in the user's place, because then the one who wants something would also be the one who allows it. How much a job may do stands in the rights of the project. What a team has written without having the right to is kept for the user as a file.
- **A key of its own for each program, and a kind of its own.** The user ticks the projects. A key for jobs cannot ask models, and one for models hands in no jobs. When a project or the key is taken away, its open jobs there stop.
- **Never money,** whatever is allowed elsewhere. As with [planned jobs](0035-jobs-that-start-by-themselves.md), only what is proven to be free is asked.
- **Waiting means asking again.** `check_job` answers as soon as the job is over, and after 50 seconds in any case. [Claude Code](https://code.claude.com/docs/en/mcp) waits 60 seconds for the beginning of an answer, if nobody has told it otherwise. The job goes on whether somebody waits for it or not.
- **An earlier job can go on,** in the same conversation, so it knows what was said and done there. Once the user has written there, it cannot. Their words are not for the program.
- **Both forms of the protocol:** the version of 2026-07-28, in which every message stands for itself, and the four older ones that begin with a handshake. There are no sessions, so nothing is lost when the app starts again.
- **Written here, like the client.** It is small, and the client was there to try it with. The protocol's own libraries, the old one and the new one, have the last word: both have to get along with it.

**Alternatives.** The other AI could be given everything the window can do: change settings, plan jobs, see allowances. Then it could widen its own rights. A question to the user in the middle of a job was possible too. But they sit in front of the other AI, and the job would wait without anybody knowing why. The protocol has an [extension for long work](https://modelcontextprotocol.io/extensions/tasks/overview). The four tools work with every client, also with those that do not know it.

**Consequences.** The app has to be open, and the address for other programs switched on. The other AI has to come back for the answer, and one that forgets it leaves a finished job in the list. The models that work here may be weaker than the one that asks, so the app tells it to check what matters. At most eight jobs of one key can be open, so that a program that hands in one after the other by mistake does not use up the allowances of the day.
