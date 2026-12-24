<div align="center">

<p><a href="https://zaimzamzuri.my/savonius/"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/hero-dark.svg"><img src=".github/readme/hero-light.svg" width="830" alt="Savonius. Free AI, from every direction. The free parts of eleven AI services, in one Windows app. You pay 0.00. Beside the words a till prints an example bill: four questions, each with its model, its service, its tokens and the price 0.00. The total is 0.00, with a circle around it in blue pen."></picture></a></p>

**Eleven AI services give a part of what they have away for free.<br>Savonius brings it together in one Windows app.**<br>It picks a model for every question, counts what is left, and never spends a cent.

**[Website](https://zaimzamzuri.my/savonius/)** · **[Download](https://github.com/zaimzamzuri/savonius/releases/latest)** · [What is free](#what-is-free-today) · [How it picks](#how-it-picks-a-model) · [Every feature](#every-feature) · [Guide](docs/GUIDE.md) · [Licence: AGPL-3.0](LICENSE)

[![CI](https://github.com/zaimzamzuri/savonius/actions/workflows/ci.yml/badge.svg)](https://github.com/zaimzamzuri/savonius/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/zaimzamzuri/savonius?label=latest&color=00765a)](https://github.com/zaimzamzuri/savonius/releases/latest) [![Licence: AGPL-3.0](https://img.shields.io/badge/licence-AGPL--3.0-00765a)](LICENSE)

</div>

```powershell
irm https://zaimzamzuri.my/savonius/win | iex
```

<sub>One line in PowerShell. It downloads the newest installer, compares it with its published SHA-256 fingerprint and installs it for your user, without administrator rights. Or take <a href="https://github.com/zaimzamzuri/savonius/releases/latest/download/Savonius-setup.exe">Savonius-setup.exe</a> (17.9 MB) yourself. Windows 10 and 11, 64 bit. More under <a href="#start-in-three-steps">Start in three steps</a>.</sub>

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/why-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/why-light.webp" alt="A question in the chat of Savonius and its answer. The panel beside it says which model wrote it, that it is free, the reasons in points, which other models could have answered, and what is left of the free allowance."></picture>

<p align="center"><sub>Every answer says which model wrote it, why that one, and what is left of its free allowance.</sub></p>

> [!NOTE]
> **Where it stands.** Version 0.1.0 is the first one. It does everything described here, and its tests pass. But its connections were written from each service's public documents and tested against stand-ins that speak the same protocol: **no service has been tried with a real account yet**, so something may need a fix. You can help with that in five minutes: connect a service, press *Full check*, and [tell us](https://github.com/zaimzamzuri/savonius/issues/new/choose) what it says. The details are in the [status](docs/IMPLEMENTATION_STATUS.md).
>
> The pictures on this page show the real app with stand-in services called "Example provider", "Second example" and "Third example". Their answers were written by hand, and their speeds, marks and counts are made up for the pictures. They say nothing about a real model or service.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-01-dark.svg"><img src=".github/readme/band-01-light.svg" width="830" alt="Line 1 of 8 on the bill: No bill, no surprise, 0.00"></picture>

## Why Savonius

Fifty questions a day here, a million tokens there: many AI services give a part of what they have away for free. Each has its own key, its own limits and its own page. Savonius is for everybody who would like to use that instead of paying for one more subscription: students, people who write, hobby and freelance developers, small shops, and anybody who already has three free accounts and no overview.

- **No bill, and no surprise.** A model is used only when its price is proven to be zero, or when the free allowance is known to stop by itself. If the app is not sure, the answer is no. This holds for every part of it. Only you can lift it, and only for a model you pick by hand.
- **One window instead of eleven sites.** Connect your own free accounts and see what is left of each, and when it comes back.
- **The right model, without looking for it.** Small talk goes to small, quick models. Strong models with a small allowance are saved for hard questions. "Why this model?" always has an answer.
- **"Used up" is not the end.** The next service takes over before you see a word. When every allowance is used up, a job waits and goes on by itself. After a crash nothing is done twice.
- **It works in your projects.** It reads and changes files, runs tests, looks into documents and databases. You decide what it may do alone and what needs your yes. Changes can be taken back.
- **It tries things out in a browser.** Agents open a page, click through it, fill in forms and show you a picture, for example of the site you are building. The browser is an empty one of their own, never yours.
- **It gives big jobs to a team.** Deep Work makes a plan, lets several agents work at the same time in a copy of the project, runs the tests, has another model check the result, and shows you all changes at once.
- **It asks for a second opinion.** Consensus puts the same question to different models and works out what they agree on, and where they do not.
- **It measures instead of believing.** 36 built-in tests show what a free model can really do at each service, and the app learns from them.
- **It serves your other programs.** Editors and scripts that know the OpenAI interface can use all of it through one address on your computer.
- **It stays yours.** Chats, projects and settings are on your computer. Keys are in the Windows Credential Manager. There is no account with us and no tracking.

A Savonius rotor is a wind turbine that turns whichever way the wind blows. Say "sa-VOH-nee-us".

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-02-dark.svg"><img src=".github/readme/band-02-light.svg" width="830" alt="Line 2 of 8 on the bill: The small print, up front, 0.00"></picture>

## What is free today

Read on **23 December 2026** from the services' own pages. Savonius is built for these eleven, and any other service or program with an OpenAI-style address can be added.

| Service | The free part | What it wants | What happens to your text |
|:---|:---|:---|:---|
| **OpenRouter** | About a dozen models, 50 requests a day | An account, no card | Depends on the model: some keep it or learn from it |
| **Groq** | 3 models, each with 100 requests and 200,000 tokens a day | An account on the Free plan, no card | Not used for training. Logs up to 30 days against abuse |
| **Google AI Studio** | 6 Gemini models that read up to a million tokens. The exact limits are shown after signing in | A project without billing | Used to improve Google's products, and people may read it |
| **Kenari** | 9 open models, 50 requests a day | An account | It says it does not store it. It does not say who runs a model |
| **Inferaft** | DeepSeek V4.1 Flash, 5 million tokens a day, until 30 March 2027 | Google sign-in, no credits on the account | It says it does not store it, and says nothing about training |
| **dl.new** | DeepSeek V4.1 Flash, 641,000 counted tokens a week | A GitHub account that is some months old | It says it does not store it |
| **Experiential Labs** | GPT-6 Luna and DeepSeek V4.1 Flash, 1 million tokens a day together | A card check with $1 | **Kept, used for training and sold** without names |
| **NVIDIA NIM** | Many open models, for trying out and research only | An account without a payment method | May be used to improve NVIDIA's models |
| **NovAI** | 3 small GLM models, 10 calls a day | An account | May be recorded, and goes to companies in China |
| **AIHubMix** | About 40 models, but only 10 calls in total | An account, personal use only | The makers of some models may learn from it |
| **LLM Gateway** | Nothing at the moment. The app keeps looking | | |

**Added up, without a card:** 410 requests a day where requests are counted (OpenRouter 50, Groq 3 x 100, Kenari 50, NovAI 10), and 5 million tokens a day plus 641,000 a week where tokens are counted (Inferaft, dl.new), if every service kept its published limits.

Free offers change every few weeks, so the app reads the model lists again every six hours. New free models appear by themselves, and models that begin to cost money are switched off. [Providers](docs/PROVIDERS.md) has the source of every line, and says which small deposit is worth it and which is not. The app never asks you for one.

<picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/providers-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/providers-light.webp" alt="The Providers page of Savonius: two connected accounts with their limits as bars and the time when they come back, and below them the services to connect, each with what it gives away and what it does with your text."></picture>

<p align="center"><sub>The Providers page. Before you connect a service you read what it keeps, whether it learns from your text, and what it wants from you.</sub></p>

> [!IMPORTANT]
> Free often means that a service may learn from what you send. Mark a project "Not for training" or "Private", and only services that promise it get its text. And use one account per person at each service: several of them forbid more, and the app does not help to get around that.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-03-dark.svg"><img src=".github/readme/band-03-light.svg" width="830" alt="Line 3 of 8 on the bill: Picked on your own PC, 0.00"></picture>

## How it picks a model

<p><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/how-dark.svg"><img src=".github/readme/how-light.svg" width="830" alt="How it works, in four steps, with example figures. 1. You ask: in the app, a terminal or your own editor. 2. It picks: the best free model with enough left, and you can see why. 3. It books: the most a request can need is held first and settled when it is done, and the price stays 0.00. 4. It moves on: when a service is used up or down, the next one takes over by itself."></picture></p>

1. **You ask**, in the app, in a terminal or from your own editor.
2. **It picks.** Rules on your computer look at the question. Out goes every model that could cost money, cannot do the task, has too little left, or may not see your text. The rest get points for ability, allowance, reliability, speed and room. No model is asked for this, so choosing costs no allowance.
3. **It books.** The most a request can need is held before it leaves and settled afterwards, so several agents at once cannot run over a limit.
4. **It moves on.** If a service is used up or down, the next one takes over before you see a word, up to four in a row. If a line breaks in mid-sentence, the text stays and another model goes on from there. If nothing free is left, a job waits and continues as soon as something is back.

You can move every weight, name favourites and models to leave alone, or pick one model yourself. [Routing](docs/ROUTING.md) has every rule and every number.

### What stops a charge

Five checks stand before every request, and once more right before it leaves:

1. **The price is zero**, by the service's own list or its documentation, and that was read lately.
2. **Nothing can be charged afterwards.** The service stops by itself when the free part is used up, or you have confirmed that paid use is switched off there.
3. **The offer still runs.** A promotion is used only until the day it ends.
4. **Its use is allowed.** Trials and research access stay off until you say that this is what you do.
5. **Nothing extra is billed**, such as a service's own web search.

Afterwards every answer is looked at too. If it reports a cost, if another model answered that could cost money, or if there are signs of a paid plan, that model or account is paused at once and you are told.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-04-dark.svg"><img src=".github/readme/band-04-light.svg" width="830" alt="Line 4 of 8 on the bill: No strong graphics card, 0.00"></picture>

## Light on your PC

The models run at the services, so your PC needs no strong graphics card. What is left for it to do is small.

<p><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/numbers-dark.svg"><img src=".github/readme/numbers-light.svg" width="830" alt="Measured with Savonius 0.1.0. To download: 17.9 MB. On your disk: 69 MB. From the click to the window: 0.6 s. Memory of the app: 8 MB. Memory of the web part, which is in Windows already: 198 MB. Every question: 0.00. Middle of five starts on a Ryzen 7 5700X3D with Windows 11. The very first start takes about 1.5 s."></picture></p>

- **17.9 MB to download, 69 MB on your disk.** The app is one file with engine, window and tools in it, and the program for the command line is the other.
- **8 MB of memory for the app.** The web part that draws the window takes about 198 MB more. It is Microsoft's WebView2, which is in Windows already, so the app does not bring a browser of its own.
- **0.6 s from the click to the window.** The very first start takes about 1.5 s.
- **0.06 s for the engine without a window**, for your terminal and your editor.

<sub>Measured with version 0.1.0 on a Ryzen 7 5700X3D with Windows 11 and an NVMe disk: the middle of five starts. Your PC will give other numbers.</sub>

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-05-dark.svg"><img src=".github/readme/band-05-light.svg" width="830" alt="Line 5 of 8 on the bill: Nothing held back, 0.00"></picture>

## What you get

Everything is in the one download, and nothing is held back for a paid version. There is none.

| Five ways to ask | When |
|:---|:---|
| **Instant** | Quick questions. Uses the least of your allowance |
| **Smart** | The usual choice. Looks at the question and finds a model that fits |
| **Coding** | Work in a project: reads and changes files, runs commands and tests |
| **Deep Work** | Big jobs: a plan, several agents at once, and a check at the end |
| **Consensus** | Important questions: several models answer, and you see what they agree on |

<picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/work-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/work-light.webp" alt="A finished Deep Work job in Savonius: the answer, the changed files, the plan as boxes that depend on each other, and the details of one task."></picture>

<p align="center"><sub>Deep Work: a goal goes in, a plan comes out, and a team works through it in a copy of your project. You say yes once, at the end.</sub></p>

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/ask-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/ask-light.webp" alt="A question in the chat before a file is changed: every line that would go and every line that would come, with the buttons Allow and No."></picture><br><sub><b>Your yes.</b> You see every changed line or the whole command before it happens. A yes covers exactly what you saw.</sub></td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/browser-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/browser-light.webp" alt="Agents tried out a small shop on this computer: they opened the page, filled in the order form and took a picture, which is shown in the chat."></picture><br><sub><b>A browser for agents.</b> They try out the page you are building and show you a picture of it. Never in your own browser.</sub></td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/consensus-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/consensus-light.webp" alt="An answer from three models: what all three agree on, where they do not agree, and what is not certain. Above it stands which models were asked."></picture><br><sub><b>Consensus.</b> Several models answer without seeing each other. You read what they agree on, and what they do not.</sub></td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/compare-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/compare-light.webp" alt="The Playground: one request, sent to two models, with both answers side by side and the time and tokens of each."></picture><br><sub><b>Playground.</b> One request to several models, side by side, with every setting and exactly what is sent.</sub></td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/models-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/models-light.webp" alt="The Models page: every free model with its mark for a kind of task, what it can do, how much it reads, its speed and what is left of it. The figures are made up for the picture."></picture><br><sub><b>Models.</b> Every free model in one table: what it can do, how much it reads, its speed and what is left today. (Example figures.)</sub></td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/tests-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/tests-light.webp" alt="The Benchmarks page: a table of models and kinds of tasks, with marks from 0 to 100. The names of the models are made up for the picture."></picture><br><sub><b>Benchmarks.</b> 36 tests with fixed rules. The better a model does here, the more often it is picked. (Example models.)</sub></td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/usage-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/usage-light.webp" alt="The Usage page: requests and tokens of a month as bars for each day, the amount charged, which is zero, and a table by model."></picture><br><sub><b>Usage.</b> Every request is counted: by day, by model, by service and by purpose. (An example month.)</sub></td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/chat-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/chat-light.webp" alt="The chat of Savonius: earlier conversations on the left, a question about a price, and an answer with a table."></picture><br><sub><b>Chat.</b> Files and pictures, tables and code, branches, another try with a stronger model, and a search through everything.</sub></td>
</tr>
</table>

- **11 services** built in, each with its limits and its small print written down and dated. More can be added with one text file, also a model server on your own computer.
- **48 tools** for files, programs, Git, the web, a browser, PDF, Word, Excel, PowerPoint and SQLite files. Tool servers (MCP) add more.
- **Four levels of trust** for each project, from "look only" to "may work alone". Dangerous things ask every time, and one click takes a change back.
- **12 roles** for teams: architect, coder, debugger, tester, researcher, writer, reviewer and more. Rewrite them or add your own.
- **36 tests in 18 groups**, with no model judging another, and a place for tests of your own.
- **Light and dark**, your own colour, text from 11 to 24, and every page without a mouse.
- **A backup every week**, by itself, and all chats as plain text whenever you like.
- **Every text the app says to a model** can be read and rewritten in the app.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-06-dark.svg"><img src=".github/readme/band-06-light.svg" width="830" alt="Line 6 of 8 on the bill: All of it, one by one, 0.00"></picture>

## Every feature

**165 features in 23 groups.** Open any group. The same list stands in [docs/FEATURES.md](docs/FEATURES.md).

<details>
<summary><b>Free models in one place</b> · 10</summary>

- **Eleven services built in.** OpenRouter, Groq, Google AI Studio, Kenari, Inferaft, dl.new, Experiential Labs, NVIDIA NIM, NovAI, AIHubMix and LLM Gateway, each with its free models, limits and rules written down and dated.
- **Connected in a minute.** Pick a service, follow the link to its key page, paste the key. The app reads your account and its list of models.
- **It asks what your account has.** One question, "Is there money or a payment card on this account?", tells the app what can be used safely.
- **A tiny test question.** Press "Try it" and one short request shows whether the key works.
- **A full check.** Up to four small questions tell you what really works at a service: answers in pieces, tools and fixed formats.
- **Always today's models.** Model lists are read again every six hours. New free models appear by themselves, and models that begin to cost money are switched off.
- **The fine print, up front.** Before you connect, you see what a service keeps, whether it learns from your text, and what it wants from you.
- **Models on your own computer.** Any program with an OpenAI-style address, such as a local model server, can be added like a service.
- **Add a service without code.** What the app knows about a service is one text file you can read, change or write yourself. A mistake in it is explained in words.
- **Look around first.** Without any account, simple rules give practice answers, always marked as practice.

</details>

<details>
<summary><b>Never a cent</b> · 10</summary>

- **Strict free mode from the start.** A model runs only when its price is proven to be zero, or the free part is known to stop by itself.
- **Not sure means no.** An unknown price, an old price list or an offer that has ended is never treated as free.
- **Checked twice.** The rules are checked when a model is chosen and again right before the request leaves.
- **A charge stops it at once.** If an answer reports a cost, that model is paused and you are told.
- **It notices a swap.** If a service answers with another model that could cost money, the model you asked for is paused.
- **It notices a paid plan.** Signs of paid limits on an account you called free pause the whole account until you have looked.
- **Offers end on time.** A promotion is used only until the day it really ends.
- **Your purpose counts.** Say whether you use the app for yourself, for business or for research, and services that do not allow that are left out.
- **It never buys anything.** The app cannot add credits, sign you up or switch on a paid service.
- **The last word is yours.** Only you can lift the rule, and only for a model you pick by hand. The automatic choice never costs anything.

</details>

<details>
<summary><b>Your free allowance, counted for you</b> · 7</summary>

- **Every limit in view.** Requests and tokens for a minute, five hours, a day, a week, a month or in all, for each account, with the time when they come back.
- **Booked before it is used.** The most a request can need is held first and settled afterwards, so several agents at once cannot run over a limit.
- **The service's own numbers win.** When a service reports that less is left, for example because another program used the same account, that number counts.
- **A reserve for hard questions.** When little is left of a strong model, the rest is kept for the tasks that need it.
- **Work goes on by itself.** When every free model is used up, a job waits and continues as soon as one is back.
- **See where it went.** Charts by day, and tables by model, service and purpose: requests, tokens, the wait for the first word and what failed.
- **Every request on record.** Open any of them to see the model, the reasons, the tokens and the outcome.

</details>

<details>
<summary><b>The right model for every question</b> · 10</summary>

- **No extra request to choose.** The app decides on your computer in a moment. No model is asked, so choosing costs no allowance.
- **"Why this model?" has an answer.** Each answer shows the reasons for the choice, and why the others were not taken.
- **Small talk goes to small models.** Strong models with a small allowance are saved for questions that need them.
- **Trouble does not reach you.** If a service is down or full, the next one takes over before you see a word, up to four in a row.
- **Half an answer is not lost.** If a line breaks in mid-sentence, the text stays and another model goes on from there.
- **It learns from what happens.** How often a model worked and how fast it was in the last two weeks counts at the next choice.
- **Your weights.** Move the sliders for ability, allowance, reliability, speed and room, for each way of asking.
- **Favourites and no-gos.** List the services you like and those that are never to be picked.
- **Or choose yourself.** Pick one model, and only that one is used, for its helpers too.
- **Knows more than English.** The words that show what a question is about cover several languages, and you can add your own.

</details>

<details>
<summary><b>Five ways to ask</b> · 5</summary>

- **Instant.** Quick answers that use the least of your allowance.
- **Smart.** The usual choice: looks at the question and finds a model that fits.
- **Coding.** Works in a project: reads and changes files, runs commands and tests.
- **Deep Work.** Gives a big job to a team with a plan, and checks the result.
- **Consensus.** Asks different models the same thing and tells you what they agree on.

</details>

<details>
<summary><b>Chat</b> · 12</summary>

- **Answers as they are written.** Text, tables, lists and code with colours appear word by word, and you can stop at any time.
- **Files and pictures.** Attach documents, code or images. Models that cannot see pictures are left out for that question.
- **Change a question.** Edit what you asked, and the answer is written again.
- **Another try.** Ask again, with a stronger model or with one you choose.
- **Branch off.** Go on from any answer in a new conversation.
- **See how it was made.** A panel beside the chat shows the model, the reasons, the tokens and what is left of its allowance.
- **Follow every step.** When a model reads files, runs a test or opens a page, you can open each step and read it.
- **Find anything.** Ctrl+K searches all pages, projects and everything ever written in your chats.
- **Keep order.** Pin, rename, archive or delete chats, and see only those of one project.
- **Save a chat as text.** One click makes a file you can read anywhere.
- **What every model should know.** Write once who you are and how you like your answers. It goes along with every question.
- **Long chats stay affordable.** Old parts are sent as a summary, so a long talk does not eat your allowance. Nothing is deleted.

</details>

<details>
<summary><b>Deep Work: a team for big jobs</b> · 9</summary>

- **A plan first.** A strong model splits the goal into tasks and says which depends on which. If you like, it waits for your yes before the work starts.
- **Several agents at once.** Tasks that do not touch the same files run side by side.
- **Twelve roles.** Architect, coder, debugger, tester, researcher, writer, reviewer and more, each with its own instructions and tools.
- **Your files stay untouched.** The team works in a copy of your project until everything is finished.
- **Tests and a second pair of eyes.** The project's own tests run, and a model of another family checks the result against your goal. What is wrong is repaired, at most twice.
- **One question at the end.** You see all changes together and say yes or no. After a no, the result is kept for a week.
- **Take it all back.** One click undoes the whole job.
- **Watch it work.** The plan is drawn as boxes. Click one to see its model, its files and its report.
- **Pause, stop, go on.** At any time, also after closing the app or after a crash.

</details>

<details>
<summary><b>Consensus: more than one opinion</b> · 3</summary>

- **Two to five opinions.** Different models answer without seeing each other's text.
- **Real differences only.** Models of the same family count as one opinion.
- **What they agree on.** You get one answer, and you see where the models agree and where they do not.

</details>

<details>
<summary><b>Works in your projects</b> · 8</summary>

- **A project is a folder.** Models see and change only what is inside it.
- **Four levels of trust.** Look only, ask me first, may change files, may work alone. You choose for each project.
- **Rules for this project.** Write down the style, the libraries to use and what must never be touched.
- **Notes that last.** Models can keep notes about a project, and you can read, change and delete them.
- **Finds the right file.** An index on your own computer finds the parts that fit your question. Nothing is uploaded for it.
- **Private folders.** Mark a project "Not for training" or "Private", and only services that promise it get its text.
- **A limit for each project.** Say how many requests one job may use there, and switch off single tools.
- **Secrets stay hidden.** Programs do not see keys or passwords from your computer's settings unless you name them.

</details>

<details>
<summary><b>48 tools, and your yes</b> · 14</summary>

- **Files.** Read, search, write, change, move and delete, always inside the project.
- **Programs.** Run commands, tests, checks and builds, also in the background, with a list of what is running.
- **Git.** Status, differences, history, branches, commits and merges.
- **Web.** Read a page, or search the web through a search server of your own (SearXNG).
- **Exact helpers.** Sums, dates, JSON and text changes are worked out by the app instead of guessed by a model.
- **Only the tools a question needs.** Every tool's description costs allowance, so models get just the groups that fit.
- **You see it before it happens.** The question shows the whole command, the folder, or every changed line.
- **A yes covers exactly what you saw.** Allow it once, for the chat, for the project or everywhere. "npm test" never allows anything more.
- **A no with a hint.** Refuse, and tell the model what to do instead.
- **Some things always ask.** Deleting folders, installing software, pushing code, publishing, and reading files that usually hold passwords.
- **Take a change back.** The old state of every changed file is kept, and one click restores it.
- **Written down before it runs.** Every call goes into a ledger first, so nothing runs twice after a crash.
- **Rules you can read.** All your yeses and noes are in one list. A no always wins.
- **Switch any tool off.** For good, or for one project.

</details>

<details>
<summary><b>A browser for agents</b> · 6</summary>

- **Tries out what you build.** Agents open a page in Edge or Chrome, click, type, choose, scroll and check the result.
- **Shows you pictures.** Screenshots appear in the chat, next to the steps that led there.
- **Never your browser.** Agents get an empty browser of their own that is deleted afterwards. Your sign-ins, cookies and history are not in it.
- **Asks first.** A new site asks you, and so does whatever could send or change something there, such as a button or a password. You read each step in words.
- **Sites you trust.** List a site or a program on your own computer, such as localhost:3000, and nothing there asks. Pages from the internet still cannot reach that program, or anything else in your network.
- **Finds script errors.** Agents can read what went wrong on your page.

</details>

<details>
<summary><b>Documents and data</b> · 4</summary>

- **PDF, Word, Excel and PowerPoint.** Models read their text, search in them and sum up long ones.
- **SQLite files.** Look at tables and ask questions. Changing data needs your yes.
- **Long texts.** Large files go to models with room for them, or are read in parts.
- **Fixed formats.** Get answers as JSON that follows a scheme you give.

</details>

<details>
<summary><b>Tool servers (MCP)</b> · 6</summary>

- **Paste and go.** Paste the settings from a server's manual: a command, an address or the text for another app.
- **You see what would run.** The exact program, its arguments and its settings, before it starts. If any of it changes, the app asks again.
- **Five versions of the protocol.** From 2024-11-05 to 2026-07-28, over pipes and over HTTP.
- **Called when needed.** Tools of a server come along when you name it, so they do not make every question longer.
- **Free there too.** In strict free mode a server is used only when you have confirmed that it costs nothing.
- **Secrets in the safe.** Keys for servers are kept in the Windows Credential Manager.

</details>

<details>
<summary><b>Models and playground</b> · 5</summary>

- **Every free model in one table.** What it can do, how much it can read, its speed on your connection and what is left of it today.
- **Marks for each kind of task.** From 0 to 100, first as a careful guess and later from your own tests. Move them if you know better.
- **Compare side by side.** Send one question to several models and read the answers next to each other.
- **Every setting.** Temperature, top P, seed, stop words, longest answer, thinking, tools and formats.
- **See exactly what is sent.** The full request, before it leaves.

</details>

<details>
<summary><b>Tests of your own</b> · 6</summary>

- **36 tests in 18 groups.** Reasoning, code, tools, long texts, languages, pictures and more, with fixed rules for every point.
- **No model judges another.** The app marks the answers itself, so the same answer always gets the same points.
- **Tests that know their place.** They never use more than half of a day's allowance, and they stand back while you work.
- **Results that change the choice.** What a model showed on your computer counts more and more in the automatic choice.
- **By itself, if you like.** New free models can be tested when nothing else is going on.
- **Your own tests.** Add tests in a text file and see which free model does your kind of work best.

</details>

<details>
<summary><b>For your other programs</b> · 6</summary>

- **One address for everything.** Editors, chat programs and scripts that know OpenAI's interface can use all your free models through one address on your computer.
- **Pick by name.** Ask for "smart", "coding", "deep-work", "consensus", or for one exact model.
- **Tools, pictures and JSON.** Function calls, image input, JSON schemas and answers in pieces work as programs expect.
- **A key for each program.** With a limit of requests a minute, and tied to one project if you like.
- **It cannot spend money.** No request from outside can switch the free rules off.
- **Closed until you open it.** Then only this computer can reach it, unless you allow your network.

</details>

<details>
<summary><b>In the terminal</b> · 5</summary>

- **Ask from anywhere.** `savonius ask "What is a rotor?"` answers in the terminal, and text from other programs can be piped in.
- **Give away a big job.** `savonius run "Add a dark theme" --project .` starts a team.
- **For scripts.** `--json` prints every event as one line.
- **Everything else too.** Connect services, list models, see what is left, make a backup and bring one back.
- **Without a window.** `savonius serve` keeps the engine running, with the same window in your browser.

</details>

<details>
<summary><b>Private and careful</b> · 8</summary>

- **Keys in the Windows safe.** They are in the Credential Manager, never in the database, the log or anything a model reads.
- **Keys go to one place only.** A key is sent to its own service over an encrypted connection, and redirects are never followed.
- **No account with us, no tracking.** The app talks to the services you connected and to the pages you allow, and to nobody else.
- **Text is never an order.** What stands in files, pages and answers of other models is marked as information and cannot change a rule.
- **Nothing loads by itself.** Pictures from the internet in an answer are shown as links, so nobody can count or follow you with them.
- **A locked door.** The window talks to the engine only on this computer, with a new address and a new secret at every start.
- **A log without your words.** It has times, models and troubles. Never a key, and your text only if you switch that on.
- **The limits are written down.** The security page says what protects you, and also what does not.

</details>

<details>
<summary><b>Backups</b> · 6</summary>

- **Once a week, by itself.** The newest five are kept, in a folder you choose.
- **Bring one back.** The present state is saved first, so you can change your mind.
- **Move to another computer.** A backup from elsewhere brings chats, notes, projects and texts, but nothing that was allowed there.
- **Keys are never inside.** You enter them once more on the new computer.
- **All chats as text.** A zip file you can read without the app.
- **Forget on purpose.** Delete chats that were not used for a while, by hand or by itself.

</details>

<details>
<summary><b>Made for your eyes and hands</b> · 7</summary>

- **Light and dark.** Follows Windows or your choice.
- **Your colour.** Choose one of the set or your own. Light and dark each get a shade that is easy to read.
- **Text from 11 to 24.** Everything grows with it. More or less space, and less movement if you like.
- **Keyboard first.** Every page can be used without a mouse.
- **Small windows too.** The pages fit a narrow window beside your editor.
- **Plain words.** Every message says what happened and what to do next.
- **Search the settings.** Type a word and see every setting that has to do with it.

</details>

<details>
<summary><b>Yours to change</b> · 6</summary>

- **Every text for models.** All instructions the app gives to models can be read and rewritten in the app.
- **Roles.** Change what the twelve roles do, or add your own.
- **Groups of tools.** Decide which tools come along, and which words call them.
- **Limits.** Agents at once, tasks, requests, tokens, time, model calls and tool calls for a job.
- **Patience.** How long to wait for the first word, for a used-up minute and for a slow answer.
- **Back to the start.** Every change can be undone to the built-in version.

</details>

<details>
<summary><b>On Windows</b> · 6</summary>

- **No administrator rights.** Installs for your user in one step.
- **Small.** It uses the web part that is already in Windows instead of bringing a whole browser.
- **Works in the background.** Close the window during a job, and the app offers to go on beside the clock until it is done.
- **Starts with Windows,** if you want it to.
- **Updates keep your data.** Run a newer installer over the old version.
- **Leaves cleanly.** Uninstall it like any app, and decide whether your chats and keys go too.

</details>

<details>
<summary><b>Under the hood</b> · 6</summary>

- **One engine in Rust.** Window, terminal and other programs all use the same one.
- **One file for your data.** An SQLite database in one folder on your computer.
- **Crash-proof work.** Every finished step is saved before the next one starts.
- **Tested without the internet.** The tests act out used-up limits, broken lines, wrong answers, crashes and midnight.
- **Few parts, all named.** The app lists the open-source work it is built from, with every licence.
- **Free software.** Under the AGPL-3.0: read it, change it, pass it on.

</details>

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-07-dark.svg"><img src=".github/readme/band-07-light.svg" width="830" alt="Line 7 of 8 on the bill: One line, then a key, 0.00"></picture>

## Start in three steps

1. **Install it.** Open PowerShell and paste this line:

   ```powershell
   irm https://zaimzamzuri.my/savonius/win | iex
   ```

   It runs [this script](scripts/install.ps1), which you can read first. Or take [Savonius-setup.exe](https://github.com/zaimzamzuri/savonius/releases/latest/download/Savonius-setup.exe) and run it. It needs no administrator rights. The installer is not signed yet, so Windows asks once: choose "More info", then "Run anyway".
2. **Connect a free account.** Open **Providers**, pick a service, follow the link to its key page and paste the key. OpenRouter is an easy start: one key, many models, no card.
3. **Ask something.** Beside the answer you see which model wrote it, why that one, and what is left.

Would you like to look around first? Without an account, simple rules on your computer give practice answers, always marked as practice.

The [guide](docs/GUIDE.md) shows the rest. [Providers](docs/PROVIDERS.md) lists what each service gives, what it does with your text, and which small deposit is worth it.

**Update:** run the line again, or a newer installer. Chats, settings and keys stay where they are. **Remove:** uninstall it like any app. A tick box decides whether your data goes too.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-08-dark.svg"><img src=".github/readme/band-08-light.svg" width="830" alt="Line 8 of 8 on the bill: One address for them all, 0.00"></picture>

## Terminal and other programs

### In a terminal

The same engine without a window. Switch the command on under Settings > Other programs.

```
savonius ask "What is a rotor?"
savonius run "Add a dark theme" --project .
savonius usage
savonius help
```

### In your editor, your chat program or a script

Settings > Other programs opens an address on your computer that works like OpenAI's. Make a key there, choose "OpenAI compatible" in your program and enter:

| Setting | What to enter |
|:---|:---|
| Address | `http://127.0.0.1:8080/v1` |
| Model | `orchestrator/smart` |
| Or one of these | `orchestrator/instant`, `orchestrator/coding`, `orchestrator/deep-work`, `orchestrator/consensus`, or one exact model |

Answers in pieces, function calls, pictures and JSON schemas work as programs expect. No request from outside can switch the free rules off. [Interface for other programs](docs/API.md) has the rest.

## Questions

<details>
<summary><b>What does it cost?</b></summary>

Nothing. The app is free software, and it uses only the parts that the services give away. You bring your own free accounts. There is no paid version, and the app cannot buy credits, sign you up or switch on a paid service.

</details>

<details>
<summary><b>Can I be charged by mistake?</b></summary>

The app is built to make that hard. An account without a card cannot be charged at all, and most of the services need none. On an account with money on it, the app uses only what stops by itself when the free part is used up. An unknown price, an old price list or an offer that has ended counts as "not free". If an answer reports a cost anyway, that model is paused at once and you are told. See [How the app knows that something is free](docs/PROVIDERS.md#how-the-app-knows-that-something-is-free).

</details>

<details>
<summary><b>Was it tried with real accounts?</b></summary>

Not yet. The connections were written from each service's public documents and tested against stand-ins that speak the same protocol. *Providers > Full check* asks an account up to four small questions and tells you what works there. Whatever comes out, please [tell us](https://github.com/zaimzamzuri/savonius/issues/new/choose), also when all of it works: each result goes into the [status](docs/IMPLEMENTATION_STATUS.md) with its date.

</details>

<details>
<summary><b>Which accounts should I make first?</b></summary>

OpenRouter, then Groq. Neither needs a card. After that, Google AI Studio is good for long texts that are not private, and Kenari and Inferaft for more room. One account per person at each service.

</details>

<details>
<summary><b>What happens when everything is used up?</b></summary>

The *Usage* page shows when each allowance comes back. A job waits and goes on by itself, and you can close the window meanwhile. To get more out of what you have, use Instant for small things, start a new chat for a new topic, and connect one more service.

</details>

<details>
<summary><b>Who can read what I ask?</b></summary>

The service whose model answers, and nobody else. What each one does with it stands in the table above and in the app, before you connect it. Some services learn from free requests or keep them, so mark a project "Private" or "Not for training" if that matters, or do not use it for such a text. We get nothing: there is no account with us, no tracking and no crash report.

</details>

<details>
<summary><b>Can a model break something on my computer?</b></summary>

It sees and changes only files inside the project folder you chose. In the usual setting every change and every command waits for your yes, and you see exactly what would happen. Changed files can be brought back with one click. But a program that you allow to run can do whatever you can do: the app is careful, it is not a sandbox. [Security](docs/SECURITY.md) says what protects you, and also what does not.

</details>

<details>
<summary><b>Why does Windows warn about the installer?</b></summary>

It is not signed yet, because a certificate costs money every year. Choose "More info", then "Run anyway". The one line in PowerShell compares the download with its published SHA-256 fingerprint before it starts it.

The installer is made by GitHub from this code, not on somebody's PC, and you can check that: `gh attestation verify Savonius-setup.exe -R zaimzamzuri/savonius`.

</details>

<details>
<summary><b>Can it use a model on my own computer?</b></summary>

Yes. Any program with an OpenAI-style address, such as a local model server, can be added under *Providers > Add a provider*.

</details>

<details>
<summary><b>Is there a version for Mac or Linux?</b></summary>

Not yet. The engine is written for them, but the place for keys, the browser of agents, the window and the packages are only made for Windows so far. It is on the [roadmap](docs/ROADMAP.md).

</details>

## Build it yourself

You need [Rust](https://rustup.rs), [Node.js](https://nodejs.org) 22.12 or newer, and for the installer the Microsoft C++ build tools as [Tauri describes](https://v2.tauri.app/start/prerequisites/).

```
cd apps/desktop
npm ci
npm run build          the window
cd ../..
cargo run -p cli -- serve --open       the app in your browser
cargo test                             all tests, without keys and without the internet
cd apps/desktop && npm run pack        the installer for Windows
```

Would you like to change something and send it? [How to help](CONTRIBUTING.md) is one short page.

## Documents

| Document | What is in it |
|:---|:---|
| [Guide](docs/GUIDE.md) | How to use it |
| [Every feature](docs/FEATURES.md) | The whole list, in plain words |
| [Providers](docs/PROVIDERS.md) | Free offers, limits, privacy, deposits, adding a provider |
| [Security](docs/SECURITY.md) | What protects you, and what does not |
| [Interface for other programs](docs/API.md) | Connect an editor or a script |
| [How to help](CONTRIBUTING.md) | Try a service and tell us, or change the code |
| [Architecture](docs/ARCHITECTURE.md), [routing](docs/ROUTING.md), [tools](docs/TOOL_CALLING.md), [database](docs/DATABASE.md), [tests](docs/TESTING.md) | How it is built |
| [Status](docs/IMPLEMENTATION_STATUS.md), [roadmap](docs/ROADMAP.md), [changes](CHANGELOG.md), [decisions](docs/decisions/README.md) | Where it stands and why it is the way it is |

## Security

Found a hole? Please [report it in private](https://github.com/zaimzamzuri/savonius/security/advisories/new) and not in a public issue: on GitHub under **Security > Report a vulnerability**. What protects you, and what does not, stands in [Security](docs/SECURITY.md).

## Licence

[AGPL-3.0](LICENSE). Use it, read it, change it and pass it on. If you give a changed version to others, or let them use it over a network, give them its source code under the same licence. The work of others that it is built from is listed in the app under Settings > About, with every licence.

<br>

<div align="center">

<p><a href="https://zaimzamzuri.my/savonius/"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/total-dark.svg"><img src=".github/readme/total-light.svg" width="830" alt="The end of the bill. Total: 0.00, with a circle around it in blue pen. Thank you. Most free parts are back tomorrow."></picture></a></p>

**Free AI, from every direction.**

**[Website](https://zaimzamzuri.my/savonius/)** · **[Download](https://github.com/zaimzamzuri/savonius/releases/latest)** · [Guide](docs/GUIDE.md) · [Changes](CHANGELOG.md) · [How to help](CONTRIBUTING.md) · [Tell us what is wrong](https://github.com/zaimzamzuri/savonius/issues/new/choose)

<sub>More free tools by zaimzamzuri: <a href="https://zaimzamzuri.my/project-own/">Project OWN (Open Web Node)</a> · <a href="https://zaimzamzuri.my/own-devkit/">OWN DevKit</a> · <a href="https://zaimzamzuri.my/launch-x/">LaunchX</a> · <a href="https://zaimzamzuri.my/venturi/">Venturi</a> · <a href="https://zaimzamzuri.my/riftline/">Riftline</a> · <a href="https://zaimzamzuri.my/oled-saver/">OLED Saver</a> · <a href="https://zaimzamzuri.my/dns-picker/">DNS Picker</a> · <a href="https://zaimzamzuri.my/">All projects</a></sub>

</div>
