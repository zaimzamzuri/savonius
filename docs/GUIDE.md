# Guide

For everyone who uses the app. No programming needed.

## The first ten minutes

1. **Open the app.** The first answers come from practice rules on your computer. They are marked "practice" and only show how things work.
2. **Connect a free account.** Open *Providers*, choose one and press *Connect*. The window tells you where to make the key and asks what kind of account you have. That question matters: it is how the app knows that nothing can be charged. Good ones to begin with are OpenRouter and Groq. Neither needs a card.
3. **Press "Try it".** One tiny question shows whether the key works.
4. **Go to *Chat* and ask.** Beside the answer you see which model was chosen, why, and what is left of its allowance.

Connect as many accounts as you like, but only one per person at each service. Most of them forbid more, and the app does not help to get around that.

## Five ways to ask

| Mode | When |
|---|---|
| **Instant** | Quick questions. Uses the least. |
| **Smart** | The usual choice. Looks at the question and finds a model that fits. |
| **Coding** | Work in a project: reads and changes files, runs commands and tests. |
| **Deep Work** | Big jobs. A plan, several agents at once, a check at the end. Takes longer and uses more. |
| **Consensus** | Important questions. Different models answer, and you see what they agree on. |

You can also pick one model yourself. The app then uses that one or tells you why it cannot. Everything around the answer keeps to it too: helpers, teams and summaries. Only Consensus always asks several.

## Projects

A project is a folder on your computer plus some rules. Add one under *Projects* and choose what models may do there:

| | |
|---|---|
| **Look only** | Read files, change nothing |
| **Ask me first** | Every change and every command waits for your yes |
| **May change files** | Changes in the folder happen by themselves, commands still ask |
| **May work alone** | Also runs the project's own tests, checks and builds by itself |

In every mode the app asks before it deletes something, runs any other program, opens a web page or makes a commit, until you have allowed exactly that. Dangerous things, such as pushing code or touching files outside of the folder, ask every time.

Set *Sensitivity* to "Not for training" or "Private" if the text in this folder must not go to services that learn from it or keep it. Fewer models are then available.

**Taking changes back:** open the steps above the answer in the chat, or the job under *Agent runs*, and press *Take this change back*.

## Deep Work

Describe the goal as you would to a colleague, and what "done" means. The agents work in a copy of your project, so your files stay as they are until the work is finished and checked. Then you get one question with all changes in view. If you say no, the result is kept for a week, and you can look at it again.

In a project set to "May change files" or "May work alone" the finished work goes in without that question, unless files would be deleted or you changed the same files in the meantime. One click takes all of it back.

To see the plan before any work starts, switch on *Show me the plan first* under Settings > Agents.

## When the allowance is used up

The *Usage* page shows what is left of each account and when it comes back. If no free model is left, a job waits and goes on by itself. You can close the window meanwhile: the app offers to stay beside the clock.

To get more out of what you have: use Instant for small things, start a new chat for a new topic (long chats are sent along again with every question), and connect a second or third service.

## Which model is good at what?

The marks on the *Models* page start as a careful guess. Under *Benchmarks* the app can measure: a first look takes a few requests for each model. It never uses more than half of a daily allowance for this, and it stands back while you work. If you know better, move the mark yourself.

## More tools

*Tools* lists everything models can use on your computer, and lets you switch any of it off. Under *Tool servers* you can add programs that speak the Model Context Protocol (MCP). Paste the settings from their manual. The app shows exactly what would run and waits for your yes.

Web search needs the address of a SearXNG server under Settings > Tools. Reading single web pages works without one.

### A browser for agents

Models can also open a page in Edge or Chrome, click, fill in forms and take pictures, for example to try out a shop you are building: "Open localhost:3000, order twelve boats and check the price." You see every step in the chat, and the picture too.

- They get an empty browser of their own that is deleted afterwards. It is never yours, so they are signed in nowhere.
- A new site asks you first. Whatever could send or change something there asks every time: a button, the Enter key, a password, or a link such as "log out".
- Sites listed under Settings > Tools > *Web pages without asking* do not ask. For a program on your own computer, put its address there, such as `localhost:3000`. Pages from the internet still cannot reach it.

## Backups

The app makes a copy of everything once a week and keeps the last five. *Back up now* and *Bring back* are under Settings > Data. Bringing one back restarts the app and keeps the present state as a backup first.

- Keys are never in a backup. On a new computer the app asks for them once more.
- A backup from another computer brings your chats, notes, projects and texts along. What you had allowed there you allow here once more: projects wait until you choose their folder and then ask before they change files, tool servers wait for your yes, and providers that do not come with the app are switched off. Afterwards the app shows a list of it.
- Take only a backup file from somebody you trust. Its texts tell models how to behave.
- A backup has no password. Whoever has the file can read your chats.
- Put the folder on another drive if you want to be safe when this one breaks.

*All chats as text* saves a zip file that you can read without the app.

## Use it from other programs

Settings > Other programs opens an address on your computer that works like OpenAI's. Make a key there, then choose "OpenAI compatible" in your editor or chat program. More in [API.md](API.md).

## When something does not work

| What you see | What to do |
|---|---|
| Windows warns about the installer | It is not signed yet. Choose "More info", then "Run anyway". |
| "No provider is connected yet" | Connect an account under *Providers*. |
| "Every free model that fits is busy or used up" | Wait until the time it names, or connect another service. |
| A model is "paused" after a charge | The service reported a price. Look at your account there. The app does not use this model again until you allow it. |
| A key is refused | Make a new one at the service and enter it under *Providers* > ⋯ > *Change*. |
| "Windows keeps this program from writing here" | Windows' Controlled folder access protects Documents, Pictures and so on. Allow the app under Windows Security > Virus & threat protection > Ransomware protection, or use a project in another folder. |
| The app says its data is damaged | Say yes to the backup it offers. The damaged files are kept. |
| Something else | Settings > About shows the log. It has no keys in it, and your words only if you switched that on. |

*Providers* > ⋯ > *Full check* asks an account up to four small questions and tells you what works there: answers, tools, fixed formats.

## Remove the app

Uninstall it like any other app in Windows. Chats, settings and keys stay for the next time, unless you tick the box that deletes them.
