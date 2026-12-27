# 41. The user's own ComfyUI

2026-12-28

**Context.** The models for pictures, videos and sounds that the app brings along are a small, fixed choice ([decision 39](0039-pictures-and-sounds.md)). People who already work with ComfyUI have models, styles and workflows of their own. ComfyUI itself was left out, because it is a Python program that somebody has to install and keep up to date.

**Decision.**

- **The app is a remote control, not an installer.** The user installs, starts and updates ComfyUI. The app only talks to its interface. It changes nothing there and starts nothing.
- **A workflow is one more model.** It stands in the same form, waits in the same line, and what it makes comes into the same gallery. Chats order from it with the tools they have already.
- **Workflows come from what was made.** ComfyUI keeps the workflow of every run until it is closed. So the user picks a run, and nobody has to export a file. A file works too, in the form for other programs.
- **The user says what can be set.** The app reads the workflow, proposes the values that most people change, and finds the places for the words, the seed and a picture. Everything else stays as it is.
- **Limits and choices come from ComfyUI,** such as the smallest width or the names of the models that are there.
- **Nothing that costs money.** ComfyUI marks nodes that have their work done by a paid service. A workflow with one of them is refused when it is taken over, and again before every job.
- **Only at home.** The address has to be on this computer or in the user's own network.
- **The card is lent, as for our own programs.** Nobody knows beforehand how much a workflow takes, so it gets the whole card. Afterwards ComfyUI is asked to give the memory back, but not while the user is having something made there. On another PC neither is needed.
- **Stop ends only our own job.** Older versions of ComfyUI stop whatever is running, so the app looks first whose job that is.

**Alternatives.** Bringing ComfyUI along would mean Python, many gigabytes of packages and other people's add-ons that break with updates. Showing its window inside the app would not give chats a way to use it. Turning the file of its own window into the form for other programs is done by ComfyUI's window alone, and copying that would break with every new kind of node.

**Consequences.** Without ComfyUI running, its workflows wait for nobody: the job fails and says what to do. Add-ons of other people run inside ComfyUI with all rights of the user, and the app cannot judge them. A finished picture from ComfyUI usually holds its workflow and the words, which the app leaves as it is.
