# 23. Administrator rights for one chat

2026-12-25

**Context.** Some work needs administrator rights: services, the firewall, installing a program for everybody. Starting the whole app as administrator would give these rights to every agent, every project and every program that the app starts, and after a while nobody would think of it any more.

**Decision.**

- The app itself never gets the rights. For a chat that needs them it starts itself once more as a small helper, and Windows asks the user with its own box. The helper does one thing: it runs a program that the app names, and sends back what the program said.
- They belong to one chat with a project, and only to the agent the user talks to there. Teams, helpers of an agent, jobs nobody watches, other programs and projects that are set to "look only" never have them.
- They end with a click, after an hour without use, when the chat is deleted, and when the app closes. Nothing is stored that could bring them back, so they are off after every start. When they began and ended is noted in the list of changes that matter for safety.
- There is one tool for them, `run_as_admin`. Each call asks, and no yes is remembered. The question shows the whole command, where the program is, and what stands in the files of the project that would run. If any of it is different when its turn comes, nothing runs.
- App and helper talk through a pipe with a name made by chance. Each of them accepts only the process whose number it knows.
- When the rights end in the middle of a command, its outcome is unknown, and it is not repeated.

**Alternatives.** Asking Windows for every single command shows the user only the name of a program, over and over, until they stop reading. Windows' own `sudo` [needs Windows 11 24H2](https://learn.microsoft.com/en-us/windows/advanced-settings/sudo/), has to be enabled first, and by default opens a window of its own. A service that is installed once would always have the rights, and so would whoever finds a hole in it.

**Consequences.** What the user allows runs with full power. The app can show a command but not judge it, and it cannot show what a script starts in turn. A program that is already on the PC could imitate the app when it asks Windows, so a yes to Windows only makes sense right after a click in the app.
