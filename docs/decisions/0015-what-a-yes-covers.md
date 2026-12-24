# 15. What a yes covers

2026-12-24

**Context.** People answer the same question a few times and then choose "always". The first version remembered a program by its first words, so "always" for `npm test` could be used for more than the user had seen. A review of the code found this, and other ways to get further than a yes was meant.

**Decision.**

- A yes that is remembered covers one command with every word of it, in one folder, or one site. What is dangerous can be allowed only once.
- Whoever wants more writes a rule by hand, where a star or a folder ending in "/" covers more. The window says what each rule covers.
- A no works the other way round: it reaches further than its words, so that a small change of the command does not get around it.
- What starts the project's own programs counts as running a program, also when it happens on the side: a commit with hooks, a merge, a build.
- The question shows all of it: every argument, the folder, the background, and signs that change what one sees, written out. Only keys that the app knows are hidden, because hiding more could hide the dangerous part. Once the question is answered, a version without anything that looks like a password is kept.
- A yes for something that has changed since is no yes. A tool server that changes loses what was allowed for it. A file that changes while the question about finished work is open makes the app ask again.
- A key for another program that is not tied to a project gets answers and no tools.

**Alternatives.** A sandbox for programs would be stronger, but on Windows nothing simple exists that ordinary build tools survive. Remembering what the files said that a program reads is not possible: nobody knows which files it will read.

**Consequences.** More questions in the first days of a project. "May work alone" exists for those who do not want them, and says what it means. A remembered command still runs when the files it reads have changed; [Security](../SECURITY.md) says so.
