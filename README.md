<div align="center">

<p><a href="https://zaimzamzuri.my/savonius/"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/hero-dark.svg"><img src=".github/readme/hero-light.svg" width="830" alt="Savonius. Free AI, from every direction. Free AI services and your own PCs, in one app. You pay 0.00. Beside the words a till prints an example bill: four questions, each with its model, its service, its tokens and the price 0.00. The total is 0.00, with a circle around it in blue pen."></picture></a></p>

**Free AI services + your own PCs = 0.00**<br><br>AI services give a part of what they have away for free, and good open models run on your own PC.<br>**Savonius brings them together in one app for Windows and Mac.**<br>It picks a model for every question, counts what is left, and never spends a cent. It works in your projects, remembers, speaks, makes pictures and music, and cuts your videos.

**[Website](https://zaimzamzuri.my/savonius/)** · **[Download](https://github.com/zaimzamzuri/savonius/releases/latest)** · [What is free](#what-is-free-today) · [The Brain](#the-brain) · [Your own PC](#models-on-your-own-pc) · [What it makes](#pictures-music-sounds-and-videos) · [Every feature](#every-feature) · [Guide](docs/GUIDE.md) · [Licence: AGPL-3.0](LICENSE)

[![CI](https://github.com/zaimzamzuri/savonius/actions/workflows/ci.yml/badge.svg)](https://github.com/zaimzamzuri/savonius/actions/workflows/ci.yml) [![Latest release](https://raw.githubusercontent.com/zaimzamzuri/zaimzamzuri/badges/savonius.svg)](https://github.com/zaimzamzuri/savonius/releases/latest) [![Licence: AGPL-3.0](https://img.shields.io/badge/licence-AGPL--3.0-00765a)](LICENSE)

</div>

<!-- why: made by readme-art/usp/readme.py -->
<p align="center"><a href="https://zaimzamzuri.my/savonius/#free"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/why-1-dark.svg"><img src=".github/readme/why-1-light.svg" width="268" alt="One runs out, the next takes over. Free services in one app. It counts what is left and moves on by itself."></picture></a> <a href="https://zaimzamzuri.my/savonius/#brain"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/why-2-dark.svg"><img src=".github/readme/why-2-light.svg" width="268" alt="One memory for every model. The Brain keeps what you decided. The next model knows it too."></picture></a> <a href="https://zaimzamzuri.my/savonius/#pcs"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/why-3-dark.svg"><img src=".github/readme/why-3-light.svg" width="268" alt="Your PCs work as one. Your other PCs run models for this one. If one is off, work goes on."></picture></a></p>
<!-- /why -->

**On Windows**, one line in PowerShell:

```powershell
irm https://zaimzamzuri.my/savonius/win | iex
```

**On a Mac** with a chip by Apple, one line in the Terminal:

```sh
curl -fsSL https://zaimzamzuri.my/savonius/mac | sh
```

<sub>Either one downloads the newest version, compares it with its published SHA-256 fingerprint and installs it for your user, without administrator rights. On Windows you can also take <a href="https://github.com/zaimzamzuri/savonius/releases/latest/download/Savonius-setup.exe">Savonius-setup.exe</a> (28.7 MB) yourself. Windows 10 and 11, 64 bit, and macOS 15 or newer. More under <a href="#start-in-three-steps">Start in three steps</a>.</sub>

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/why-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/why-light.webp" alt="A question in the chat of Savonius and its answer. The panel beside it says which model wrote it, that it is free, the reasons in points, which other models could have answered, and what is left of the free allowance."></picture>

<p align="center"><sub>Every answer says which model wrote it, why that one, and what is left of its free allowance.</sub></p>

> [!NOTE]
> **What was tested.** The tests of version 0.15.0 pass. The models on your own PC with llama.cpp, OpenVINO and MLX, your own ComfyUI, the voice, pictures, videos, music, sounds and the video editor were tried with the real programs, on Windows and on a Mac. For a service, press *Full check*: the app tells you what works with your key. The whole list: [status](docs/IMPLEMENTATION_STATUS.md).
>
> The pictures on this page show the real app with stand-in services called "Example provider", "Second example" and "Third example". Their answers were written by hand, and their speeds, marks and counts are made up for the pictures. They say nothing about a real model or service.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-01-dark.svg"><img src=".github/readme/band-01-light.svg" width="830" alt="Line 1 of 13 on the bill: No bill, no surprise, 0.00"></picture>

## Why Savonius

Fifty questions a day here, a million tokens there: many AI services give a part of what they have away for free. Each has its own key, its own limits and its own page. Savonius is for everybody who would like to use that instead of paying for one more subscription: students, people who write, hobby and freelance developers, small shops, and anybody who already has three free accounts and no overview.

- **No bill, and no surprise.** A model is used only when its price is proven to be zero, or when the free allowance is known to stop by itself. If the app is not sure, the answer is no. This holds for every part of it. Only you can lift it, and only for a model you pick by hand.
- **One window instead of eleven sites.** Connect your own free accounts and see what is left of each, and when it comes back.
- **Your own PC works too.** One click brings an open model that suits your computer. It has no limit, and what you write stays at home.
- **The right model, without looking for it.** Small talk goes to small, quick models. Strong models with a small allowance are saved for hard questions. "Why this model?" always has an answer.
- **"Used up" is not the end.** The next service takes over before you see a word, then your own PC. After a crash nothing is done twice.
- **It works in your projects.** It reads and changes files, runs tests, looks into documents and databases. You decide what it may do alone and what needs your yes. Changes can be taken back.
- **You watch it grow.** The page that agents build stands beside the chat. Point at a part of it and say what should change.
- **It gives big jobs to a team.** Deep Work makes a plan, lets several agents work at the same time in a copy of the project, runs the tests, has another model check the result, and shows you all changes at once.
- **It remembers.** Facts and decisions from your work are there in the next chat, whichever model answers. You see every note and can change or delete it.
- **It makes things.** Pictures, short clips, music and sounds come from open models on your own computer, and a video is cut by saying what should happen.
- **It comes along.** Write to it from your phone, talk with it, and let it start jobs by the clock.
- **It serves your other programs.** Editors, scripts and other AIs can use all of it through one address on your computer.
- **It stays yours.** Chats, projects and settings are on your computer. Keys are in the safe of your system. There is no account with us and no tracking.

A Savonius rotor is a wind turbine that turns whichever way the wind blows. Say "sa-VOH-nee-us".

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-02-dark.svg"><img src=".github/readme/band-02-light.svg" width="830" alt="Line 2 of 13 on the bill: The small print, up front, 0.00"></picture>

## What is free today

Read on **23 December 2026** from the services' own pages, and Google's on 27 December. Savonius is built for these eleven, and any other service or program that speaks OpenAI's or Anthropic's format can be added by its address.

| Service | The free part | What it wants | What happens to your text |
|:---|:---|:---|:---|
| **Google AI Studio** | 6 Gemini models that read up to a million tokens: 20 requests a day for each of the four strong ones, 500 for each of the two light ones. And Gemma 4 in two sizes, 14,400 a day each, for short texts | A project without billing, no card. **Not for the EEA, Switzerland and the United Kingdom** | **Used to improve Google's products, and people may read it** |
| **OpenRouter** | About a dozen models, 50 requests a day | An account, no card | Depends on the model: some keep it or learn from it |
| **Groq** | 3 models, each with 100 requests and 200,000 tokens a day | An account on the Free plan, no card | Not used for training. Logs up to 30 days against abuse |
| **Kenari** | 9 open models, 50 requests a day | An account | It says it does not store it. It does not say who runs a model |
| **Inferaft** | DeepSeek V4.1 Flash, 5 million tokens a day, until 30 March 2027 | Google sign-in, no credits on the account | It says it does not store it, and says nothing about training |
| **dl.new** | DeepSeek V4.1 Flash, 641,000 counted tokens a week | A GitHub account that is some months old | It says it does not store it |
| **Experiential Labs** | GPT-6 Luna and DeepSeek V4.1 Flash, 1 million tokens a day together | A card check with $1 | **Kept, used for training and sold** without names |
| **NVIDIA NIM** | Many open models, for trying out and research only | An account without a payment method | May be used to improve NVIDIA's models |
| **NovAI** | 3 small GLM models, 10 calls a day | An account | May be recorded, and goes to companies in China |
| **AIHubMix** | About 40 models, but only 10 calls in total | An account, personal use only | The makers of some models may learn from it |
| **LLM Gateway** | Nothing at the moment. The app keeps looking | | |

**Added up, without a card:** 1,490 requests a day where requests are counted (Google 1,080, Groq 3 x 100, OpenRouter 50, Kenari 50, NovAI 10), 28,800 more for short texts with Gemma 4 at Google, and 5 million tokens a day plus 641,000 a week where tokens are counted (Inferaft, dl.new), if every service kept its limits. Google shows its limits only after signing in: these are the ones of a free project on 27 December 2026, and yours may differ.

Free offers change every few weeks, so the app reads the model lists again every six hours. New free models appear by themselves, and models that begin to cost money are switched off. [Providers](docs/PROVIDERS.md) has the source of every line, and says which small deposit is worth it and which is not. The app never asks you for one.

<picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/providers-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/providers-light.webp" alt="The Providers page of Savonius: two connected accounts with their limits as bars and the time when they come back, and below them the services to connect, each with what it gives away and what it does with your text."></picture>

<p align="center"><sub>The Providers page. Before you connect a service you read what it keeps, whether it learns from your text, and what it wants from you.</sub></p>

> [!IMPORTANT]
> Free often means that a service may learn from what you send. Mark a project "Not for training" or "Private", and only services that promise it get its text. And use one account per person at each service: several of them forbid more, and the app does not help to get around that.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-03-dark.svg"><img src=".github/readme/band-03-light.svg" width="830" alt="Line 3 of 13 on the bill: You carry the note, 0.00"></picture>

## ChatGPT joins in, by hand

ChatGPT, Qwen, DeepSeek, Kimi and GLM are free for people and closed to programs. Savonius keeps to that and still brings them into your chat: it writes the text, you paste it there, and you bring the answer back.

<p><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/hand-dark.svg"><img src=".github/readme/hand-light.svg" width="830" alt="You carry a question from Savonius to ChatGPT and bring the answer back, then the next one to Kimi. Both answers stand in one conversation in Savonius, for 0.00."></picture></p>

- **One conversation.** Ask ChatGPT, go on with a free model, and take the next question to Kimi. Each of them gets to know what was said before.
- **Only what is new.** While a chat there has room, nothing is written twice. A new chat gets a summary and your instructions along.
- **Nothing gets lost.** A question waits for you for 24 hours, also when the app was closed.
- **Never behind your back.** Nothing in the app opens, asks or reads these websites. [How it works](docs/GUIDE.md#questions-that-you-take-to-a-website).

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-04-dark.svg"><img src=".github/readme/band-04-light.svg" width="830" alt="Line 4 of 13 on the bill: Say it once, 0.00"></picture>

## The Brain

What you decide in one chat is known in the next one, whichever model answers. The Brain writes down facts, decisions and lessons, and hands over the notes that fit your question.

<p><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/brain-dark.svg"><img src=".github/readme/brain-light.svg" width="830" alt="The Brain, made of points of light. What you say on Monday becomes a light in it. On Thursday a question in other words, in Malay or in Spanish lights up the right note, and the next model answers with it. A private note only goes to your own PC."></picture></p>

- **For every model.** In the cloud or on your own PC, each one gets the same memory.
- **You see everything it knows.** Every note says where it came from. Change, pin, switch off or delete any of them.
- **It asks before it believes.** What comes from web pages, strange files or a messenger waits for your OK, because such texts can hide instructions.
- **Private notes stay at home.** Only models on your own PCs get them.
- **Found by meaning.** Say it in other words or in another language, and it still finds the note.
- **It moves with you.** One file takes everything to your other PC. Your keys are never in it. [More about the Brain](docs/GUIDE.md#the-brain).

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-05-dark.svg"><img src=".github/readme/band-05-light.svg" width="830" alt="Line 5 of 13 on the bill: Picked on your own PC, 0.00"></picture>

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

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-06-dark.svg"><img src=".github/readme/band-06-light.svg" width="830" alt="Line 6 of 13 on the bill: Your card, your models, 0.00"></picture>

## Models on your own PC

No account, no limit, and what you write stays there. Pick a model, and the app brings the engine that suits it and your chip.

<p><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/engines-dark.svg"><img src=".github/readme/engines-light.svg" width="830" alt="The right engine for each chip. With a card of the RTX 30 series: llama.cpp, Betelgeuse and Strata. With another card by NVIDIA or AMD: llama.cpp and Strata. With a chip by Intel: llama.cpp, OpenVINO, and Strata with an Arc card. With a chip by Apple: llama.cpp, MLX and Strata. With no card: llama.cpp. The bill beside it says 0.00."></picture></p>

| Engine | Made for |
|---|---|
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | Every computer, with a graphics card or without |
| [Strata](https://github.com/Niko1221/Strata) | Models bigger than your graphics card |
| [Betelgeuse](https://github.com/Betelgeuse-AI/Betelgeuse) | NVIDIA's RTX 30 series |
| [OpenVINO](https://github.com/openvinotoolkit/openvino) | Chips by Intel |
| [MLX](https://github.com/ml-explore/mlx) | Macs with a chip by Apple |

<p><picture><source media="(prefers-reduced-motion: reduce)" srcset=".github/readme/big-still.webp"><img src=".github/readme/big.webp" width="830" alt="Bigger than your graphics card? It still runs. A model of 37 GB as blocks of 1 GB: with a card of 12 GB, 10 blocks sit on the card and 27 in the RAM, and the answer is written. Then a card of 24 GB comes in, and 22 blocks move onto it."></picture></p>

<picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/local-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/local-light.webp" alt="The page My PCs: what is in this computer, the model that suits it best, what is loaded right now with its speed, and more models with the room each one needs."></picture>

<p align="center"><sub>The app looks at the graphics card, the RAM and the drives, and says which model suits this computer before anything is downloaded.</sub></p>

- **It knows what fits.** Nine models are recommended, all under the open licence Apache-2.0. Everything else on Hugging Face can be searched, with its licence, its size and how it would run here.
- **Larger than your graphics card is fine.** What does not fit on the card goes into the RAM. Models that are made for that stay fast: with 12 GB on the card and 48 GB of RAM, Gemma 4 26B wrote 91 tokens a second and Qwen4 35B wrote 54 (on an RTX 3080 Ti held at 60% of its power).
- **One-click Optimize.** The app gives a model real work, tries one setting after the other and keeps what is clearly faster. You see the numbers before and after. What could make answers worse is never tried.
- **It goes on when the cloud is empty.** When the free allowances are used up, your own PC takes over. Or let it go first.
- **Three PCs, one assistant.** Work at one PC and let your others run models for it, all at the same time. They are paired with a code and talk encrypted. Your files and keys stay on your main PC.

You need no strong graphics card for the rest: without a model of your own, the work is done at the services.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-07-dark.svg"><img src=".github/readme/band-07-light.svg" width="830" alt="Line 7 of 13 on the bill: Nothing held back, 0.00"></picture>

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
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/live-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/live-light.webp" alt="The page of a small shop beside the chat. One part of it is marked, and the message box says which part is meant."></picture><br><sub><b>A live view.</b> The page your agents build stands beside the chat. Click on a part, say what should change, and watch it happen.</sub></td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/ask-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/ask-light.webp" alt="A question in the chat before a file is changed: every line that would go and every line that would come, with the buttons Allow and No."></picture><br><sub><b>Your yes.</b> You see every changed line or the whole command before it happens. A yes covers exactly what you saw.</sub></td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/consensus-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/consensus-light.webp" alt="An answer from three models: what all three agree on, where they do not agree, and what is not certain. Above it stands which models were asked."></picture><br><sub><b>Consensus.</b> Several models answer without seeing each other. You read what they agree on, and what they do not.</sub></td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/browser-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/browser-light.webp" alt="Agents tried out a small shop on this computer: they opened the page, filled in the order form and took a picture, which is shown in the chat."></picture><br><sub><b>A browser for agents.</b> They try out the page you are building and show you a picture of it. Never in your own browser.</sub></td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/models-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/models-light.webp" alt="The Models page: every free model with its mark for a kind of task, what it can do, how much it reads, its speed and what is left of it. The figures are made up for the picture."></picture><br><sub><b>Models.</b> Every free model in one table: what it can do, how much it reads, its speed and what is left today. (Example figures.)</sub></td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/tests-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/tests-light.webp" alt="The Benchmarks page: a table of models and kinds of tasks, with marks from 0 to 100. The names of the models are made up for the picture."></picture><br><sub><b>Benchmarks.</b> 36 tests with fixed rules. The better a model does here, the more often it is picked. (Example models.)</sub></td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/usage-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/usage-light.webp" alt="The Usage page: requests and tokens of a month as bars for each day, the amount charged, which is zero, and a table by model."></picture><br><sub><b>Usage.</b> Every request is counted: by day, by model, by service and by purpose. (An example month.)</sub></td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/compare-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/compare-light.webp" alt="The Playground: one request, sent to two models, with both answers side by side and the time and tokens of each."></picture><br><sub><b>Playground.</b> One request to several models, side by side, with every setting and exactly what is sent.</sub></td>
</tr>
</table>

- **11 services** built in, each with its limits and its small print written down and dated. Services of your own come in by their address, as many as you like.
- **61 tools** for files, programs, Git, the web, a browser, PDF, Word, Excel, PowerPoint and SQLite files, pictures, sounds and videos. Tool servers (MCP) add more.
- **Skills.** Write down once how something is done, and every model can follow it. The open format is the one that Claude Code uses too.
- **Long jobs hold together.** Change the model in the middle, see the plan and how full the memory is, and go back to any step.
- **Five websites by hand.** ChatGPT, Qwen, DeepSeek, Kimi and GLM are free for people and closed to programs. The app writes the text, you take it there and bring the answer back.
- **Four levels of trust** for each project, from "look only" to "may work alone". Dangerous things ask every time, and one click takes a change back.
- **12 roles** for teams: architect, coder, debugger, tester, researcher, writer, reviewer and more. Rewrite them or add your own.
- **36 tests in 18 groups**, with no model judging another, and a place for tests of your own.
- **Light and dark**, your own colour, text from 11 to 24, and every page without a mouse.
- **A backup every week**, by itself, and all chats as plain text whenever you like.
- **Updates with one click**, signed, and never in the middle of a job.
- **Every text the app says to a model** can be read and rewritten in the app.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-08-dark.svg"><img src=".github/readme/band-08-light.svg" width="830" alt="Line 8 of 13 on the bill: Pictures, songs, films, 0.00"></picture>

## Pictures, music, sounds and videos

Open models make them on your own computer, as often as you like. Each is an optional download with one click, none needs Python, and the licences allow use for your work too.

| | Made by | Licence | To download |
|:---|:---|:---|---:|
| **Pictures**, also with readable words | Z-Image-Turbo | Apache-2.0 | 8.8 GB, or 6.2 GB for smaller cards |
| **Short clips**, from words or from a picture | FastWan 2.2 | Apache-2.0 | 10 GB |
| **Music and songs** | ACE-Step 1.5 | MIT | 5.8 GB |
| **Sounds** | MOSS-SoundEffect 2.0 | Apache-2.0 | 3.7 GB |
| **What is said in a video**, in 99 languages | Whisper large v3 turbo | MIT | 0.9 GB |

<picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/media-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/media-light.webp" alt="The page Media: a form with a description, a size and a style on the left, and a gallery of pictures made on this computer on the right."></picture>

<p align="center"><sub>Or just ask in a chat: "Make a banner for this page and save it in the project." Any model can do that, also one that cannot draw.</sub></p>

### Bring your own ComfyUI

Tick what you want to set in your workflow, and it becomes a simple form in the app. Your models and your LoRAs do the work, here or on another PC of yours, and any model in the chat can use it.

<p><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/comfy-dark.svg"><img src=".github/readme/comfy-light.svg" width="830" alt="A workflow in ComfyUI becomes a form. The text, the strength of the LoRA and the steps are ticked in the workflow and appear as fields. A press on Make the picture turns grey noise into a paper owl on a branch. Done, 0.00."></picture></p>

### Cut a video by saying what should happen

"Cut the silences and the ums." "Make a vertical clip from the best part." "Add Malay and English subtitles." The timeline changes in front of you, and you can do all of it by hand too.

<picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/film-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/film-light.webp" alt="The video editor beside the chat: a preview with subtitles, a timeline with clips, words, a title and music, and the message in which a model says what it has changed."></picture>

<p align="center"><sub>Every change can be taken back, your own files are never touched, and the finished video has no watermark.</sub></p>

The AI does not watch every frame. It works from what is said, with the time of every line, from a few stills of each scene, and from the timeline as text. So also a small model on your own PC can do it. It can miss what happens between two stills: watch the preview before you make the video. And it is an editor for cuts, subtitles, titles, sound and shape, not for effects.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-09-dark.svg"><img src=".github/readme/band-09-light.svg" width="830" alt="Line 9 of 13 on the bill: It speaks, it comes along, 0.00"></picture>

## Beside you, and on the go

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/brain-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/brain-light.webp" alt="The page Brain: notes that wait for a yes, and below them everything the app has learned, each note with where it came from."></picture><br><sub><b>The Brain.</b> Facts, decisions and lessons from your work, there for every model. What comes from outside waits for your OK. One file takes it to your other PC.</sub></td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="https://zaimzamzuri.my/savonius/img/planned-dark.webp"><img src="https://zaimzamzuri.my/savonius/img/planned-light.webp" alt="The page Planned jobs: jobs that start by the clock, when files change, or when a free allowance is back, each with its last results."></picture><br><sub><b>Planned jobs.</b> By the clock, when files change, or when a free allowance is back. They only look, unless you allow more.</sub></td>
</tr>
</table>

- **Speak and listen.** Your words appear while you talk, and the answer is read aloud while it is written. Two small open models do that on your own PC, so your voice stays there. 30 languages.
- **From your phone.** Make a bot of your own at Telegram or Discord and write to it. It listens only to you, and risky things still need your yes in the app.
- **Or take the whole app along.** Open it in the browser of your phone, wherever you are. [Tailscale](https://tailscale.com) connects your devices privately, and nothing is open to the internet.
- **For your other AIs.** Claude Code, Codex, Gemini CLI and others that know MCP can hand in jobs here and fetch the answers. The AI you pay for leaves work to free models.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-10-dark.svg"><img src=".github/readme/band-10-light.svg" width="830" alt="Line 10 of 13 on the bill: Small for what it does, 0.00"></picture>

## Light on your PC

<p><picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/numbers-dark.svg"><img src=".github/readme/numbers-light.svg" width="830" alt="Savonius 0.15.0. To download: 28.7 MB. On your disk: 113 MB. From the click to the window: 0.3 s. Memory of the app: 10 MB. Memory of the web part, which is in Windows already: 202 MB. Every question: 0.00. Middle of five starts on a Ryzen 7 5700X3D with Windows 11. The very first start takes about 0.9 s."></picture></p>

- **28.7 MB to download, 113 MB on your disk.** The app is one file with engine, window and tools in it, and the program for the command line is the other. Models come only when you ask for them.
- **10 MB of memory for the app.** The web part that draws the window takes about 202 MB more. It is Microsoft's WebView2, which is in Windows already, so the app does not bring a browser of its own.
- **0.3 s from the click to the window.** The very first start takes about 0.9 s.
- **0.06 s for the engine without a window**, for your terminal and your editor.

<sub>The sizes are those of version 0.15.0. Start and memory were measured with 0.13.0 on a Ryzen 7 5700X3D with Windows 11 and an NVMe disk: the middle of five starts. Your PC will give other numbers.</sub>

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-11-dark.svg"><img src=".github/readme/band-11-light.svg" width="830" alt="Line 11 of 13 on the bill: All of it, one by one, 0.00"></picture>

## Every feature

**320 features in 36 groups.** Open any group. The same list stands in [docs/FEATURES.md](docs/FEATURES.md).

<details>
<summary><b>Free models in one place</b> · 10</summary>

- **Eleven services built in.** OpenRouter, Groq, Google AI Studio, Kenari, Inferaft, dl.new, Experiential Labs, NVIDIA NIM, NovAI, AIHubMix and LLM Gateway, each with its free models, limits and rules written down and dated.
- **Connected in a minute.** Pick a service, follow the link to its key page, paste the key. The app reads your account and its list of models.
- **It asks what your account has.** One question, "Is there money or a payment card on this account?", tells the app what can be used safely.
- **A tiny test question.** Press "Try it" and one short request shows whether the key works.
- **A full check.** Up to four small questions tell you what really works at a service: answers in pieces, tools and fixed formats.
- **Always today's models.** Model lists are read again every six hours. New free models appear by themselves, and models that begin to cost money are switched off.
- **The fine print, up front.** Before you connect, you see what a service keeps, whether it learns from your text, and what it wants from you.
- **Services of your own.** Type an address and, if it wants one, a key. The app finds the models and the format, OpenAI's or Anthropic's, by itself. Ollama, LM Studio, another PC or a service on the internet: as many as you like, all at the same time.
- **Everything about a service can be changed.** What the app knows about it is one text file you can read, change or write yourself. A mistake in it is explained in words.
- **Look around first.** Without any account, simple rules give practice answers, always marked as practice.

</details>

<details>
<summary><b>Models on your own PC</b> · 19</summary>

- **No account, no limit, no internet.** Open models run on your own computer, and what you write stays there.
- **Installed with one click.** The app brings llama.cpp, the free program that runs the models, in the build for your NVIDIA, AMD or Intel card, or for the processor alone.
- **On a Mac, MLX too.** Apple's own program for its chips comes with one click, and runs the models that are published for it. They stand beside the others, in chats, in teams and for your other PCs.
- **With a chip by Intel, OpenVINO too.** Intel's own program for its processors and graphics, brought with one click as well, with the models that are published for it. Some of them see pictures.
- **Models larger than your card, with Strata.** What is asked for most lies on the graphics card, and the rest in RAM. A list says which of them fit your computer, and one click brings a model with its program.
- **Betelgeuse for the RTX 30 series.** A copy of llama.cpp made for these cards. You choose for each model which of the two runs it.
- **It knows what fits.** The app looks at your graphics card, RAM, processor and drives, and names the best model for this computer and the quickest one.
- **Everything on Hugging Face.** Search there or paste an address. You see licence and size, and how each variant would run here, before anything is downloaded.
- **Downloads that do not start over.** A cut-off download goes on where it was, also after a restart, and every file is checked against its fingerprint.
- **Larger than your graphics card.** What does not fit on the card goes into the RAM. Models that are made for that stay fast.
- **One-click Optimize.** The app gives a model real work, tries one setting after the other, and keeps what is clearly faster. You see the numbers before and after, and everything that was tried.
- **You say what matters.** Balanced, fastest or longest memory. Settings that could make answers worse are never tried.
- **Tuned for this PC.** The settings are kept for each model. If the card, its driver or llama.cpp changes, the app offers to measure again.
- **Several at once.** Models stay in memory together as long as they fit. When room is needed, the one that was not used for longest leaves first.
- **There when needed.** A question loads its model, and after ten minutes of silence it gives the memory back.
- **Goes on when the cloud is empty.** When the free allowances are used up, your own PC takes over. Or let it go first, or only when you ask for it.
- **Pictures, tools and thinking,** where the model can do them. The app reads that from the model itself.
- **Every switch by hand.** Context, layers on the card, threads, batches, guessing ahead and more. Whatever you leave empty is decided at each start.
- **Your own files too.** Put model files (GGUF) into the folder, or folders with models for MLX or OpenVINO, and they are there. Or choose a folder that is full of them already, such as the one of LM Studio. It can be on any drive.

</details>

<details>
<summary><b>Your PCs together</b> · 10</summary>

- **Three PCs, one assistant.** Work at one PC and let the others run models for it, all at the same time.
- **Paired with a code.** The app finds your other PC in the network by itself. Type the code it shows, and that was it. No account, no cloud.
- **Who does what.** Give coding to one PC, reviews to another one and summaries to the third, or to one exact model there. Or let the app decide.
- **Agents side by side.** When several agents work at once, they spread over your PCs.
- **All looked after from one chair.** Download models to any of your PCs, optimize them there and change their settings, without getting up.
- **It can listen and read aloud too.** Give your voice to the PC with the strongest graphics card.
- **If one is off, work goes on.** Another PC or a free model in the cloud takes over. When the helper is on again, it is back by itself, also with a new address.
- **Your things stay on your main PC.** A helper gets what a question needs and gives back the answer. It cannot open your files, run commands or see your keys.
- **Encrypted from PC to PC.** Each knows the other by its key, and nobody else is let in.
- **Nobody has to sit there.** A helper starts when you sign in, works without its window and stays awake for your main PC.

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
<summary><b>Chat</b> · 13</summary>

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
- **How full is its memory?** A small ring shows how much of the model's memory the chat takes.

</details>

<details>
<summary><b>The Brain: it remembers for you</b> · 11</summary>

- **It learns from your work.** When a chat has come to rest, a free model writes down facts, decisions and lessons that still help later.
- **For every model.** Whichever one answers next, in the cloud or on your PC, gets the notes that fit your question.
- **You see everything it knows.** One page with all notes, where each came from, and a search. Change, pin, switch off or delete any of them.
- **It asks before it believes.** What comes from chats with web pages, files from elsewhere or a messenger waits for your OK, because such texts can hide instructions.
- **Tell it yourself.** Say "remember that…" in a chat, or write a note on the page.
- **Everywhere, or for one project.** Each note belongs to a project or holds in all of them.
- **Private notes stay at home.** Only models on your own PCs get them, and a chat that has used one stays there too.
- **Found by meaning.** A small free model on your PC finds a note when you say it in other words or in another language. It needs no graphics card.
- **Moves to your other PC.** One file takes everything along. There it is merged, nothing is doubled, and the newer version of a note wins.
- **Never your keys.** They are cut out of every note.
- **As much as you like.** It learns from all chats, only from jobs, or not at all.

</details>

<details>
<summary><b>Long jobs that hold together</b> · 10</summary>

- **A plan in sight.** The plan of an agent stands above the message box, with the step it is at.
- **Change the model in the middle.** Pick another one at any time. It takes over at the next step and knows the goal, the decisions, what is done and what comes next.
- **Checked beforehand.** A model that has too little room or lacks a tool does not take over, and the app tells you why.
- **Go back to any step.** Put the files back as they were before a step or a question, the chat, or both. You see beforehand what happens to each file.
- **Going back can be taken back.** What was there is kept.
- **Changes by commands count too.** The app sees which files a program or Git has changed, not only its own tools.
- **Your own changes are safe.** A file that you have worked on since then stays as it is unless you say otherwise.
- **Nothing has to be done twice.** A model can read on in every earlier result, also after a change of model or a restart.
- **It finishes its plan.** A model that stops halfway is asked once to go on.
- **Local models do not read twice.** What a model on your PC has read, it keeps for the next question. In long chats that saves most of the waiting.

</details>

<details>
<summary><b>Ask ChatGPT and others by hand</b> · 7</summary>

- **Five websites beside your models.** ChatGPT, Qwen, DeepSeek, Kimi and GLM are free for people and closed to programs. The app writes the text, you take it there and bring the answer back.
- **One conversation, wherever it goes on.** Ask ChatGPT, go on with a free model, and take the next question to Kimi. Each of them gets to know what was said before.
- **Only what is new.** While a chat there has room, the app writes nothing twice.
- **A new chat in time.** When a chat there is nearly full, the next text has your instructions, a summary and the last questions in it.
- **Notes and files come along.** Notes that fit and parts of your project's files go into the text, as far as there is room.
- **Nothing gets lost.** A question waits for 24 hours, also when the app was closed. An answer that you paste twice is there once, and one that broke off can go on.
- **Never behind your back.** There is nothing in the app that opens, asks or reads these websites. For each one you see why, and what it does with your words.

</details>

<details>
<summary><b>Speak and listen</b> · 10</summary>

- **Talk instead of typing.** Click on the microphone, and your words appear in the message while you speak. Enter sends them.
- **Hear the answer.** It is read aloud while it is being written, sentence by sentence.
- **Interrupt it.** Start talking, and the voice stops. It knows its own words from yours.
- **Your voice stays with you.** Two small open models do the work on your own PC. Only the text goes to the model that you use.
- **30 languages.** The app finds out by itself which one you speak, or you set it.
- **Voices to choose from.** 16 natural ones for English run on any PC. Four others speak 30 languages and need a graphics card.
- **With every model.** Whatever answers, in the cloud or on your PCs, you can talk with it.
- **Speak and type together.** Correct a word with the keyboard while you go on talking.
- **It reads like a person.** Code and signs are left out. Of a long address you hear only the site, and of a long path only the name of the file.
- **One click to set up.** The app brings everything it needs, and says how much that is.

</details>

<details>
<summary><b>Pictures, videos, music and sounds</b> · 14</summary>

- **Made on your own computer.** Open models do it, for free and as often as you like. No account and no service.
- **Pictures** from a description: photos, drawings, posters, and signs with words that can be read.
- **Short videos** from words, or from one of your pictures that begins to move. Finished quickly, or slowly with more detail.
- **Music and songs.** Say how it should sound, and write the words if somebody should sing. 20 languages.
- **Sounds** such as rain, footsteps, engines or a crowd, up to 30 seconds.
- **Texts read aloud into a file,** in 30 languages and up to 10,000 letters at once.
- **Just ask in a chat.** "Make a banner for this page and save it in the project." The model writes the description, has it made here and puts the file where it belongs.
- **Any model can do that,** also a free one in the cloud that cannot draw itself. It only sees that it is done.
- **One click to set it up.** The app picks the model that suits your graphics card and says how much there is to download.
- **You see how far it is.** A picture shows up early and gets clearer. You can stop at any time.
- **A gallery** keeps everything, with the words and values it was made with. Use them again, change a little, and compare.
- **All values are yours:** size, length, steps, tempo, key, what should not be heard, and the seed that brings the same result back.
- **Free for your work too.** The models have the licences Apache-2.0 and MIT.
- **Your own ComfyUI, if you have one.** Its workflows stand beside the models, with your styles, LoRAs and models. You choose which values you want to set. Chats can order from them too, and it may run on another PC at home.

</details>

<details>
<summary><b>A video editor that the AI can use</b> · 13</summary>

- **Say what should happen.** "Cut the silences and the ums", "Make a vertical clip from the best part", "Add Malay and English subtitles". It happens in the timeline, in front of you.
- **It knows what is in your video:** every line that is said with its time, and one sentence about each scene.
- **Any model that can use tools can do it,** also a small one on your own computer.
- **By hand too.** Part clips, pull at their ends, put them in another order, and set the loudness of each.
- **Pauses and ums** go with one click. You say how long a pause may be and how much of it stays.
- **What is said, written down,** in 99 languages, on your own computer. A line that you correct is right in the subtitles too.
- **Subtitles in several languages at once,** translated by a model and corrected by you.
- **Titles,** at the top, in the middle or at the bottom, in your colour.
- **Music and sounds** below the video, also those you have just made here.
- **For telephones, feeds and screens:** tall, square, portrait or wide. You say what has to stay in view, or show the whole picture with blurred sides.
- **Every step can be taken back,** yours and those of the AI, up to 200 of them.
- **Your files are never changed.** The finished video is a new MP4 file, from 720p to 4K.
- **No account, no upload, no watermark.**

</details>

<details>
<summary><b>A live view beside the chat</b> · 8</summary>

- **See it grow.** The page your agents build stands beside the chat and shows each change a moment after it was made.
- **It really works.** Click, type, scroll, choose from lists and go back, as in any browser, with text as sharp as there.
- **Point and say.** Click on a part of the page, write "make this green", and the agent knows which part you mean and where it comes from.
- **No server needed.** Plain pages are shown straight from your folder. If an agent starts a program such as a dev server, its page is found by itself.
- **PC or phone.** One click shows how the page looks and feels at the size of a phone.
- **Watch your agents.** While an agent tries out a page, you see what it sees, step by step.
- **Any address.** Type `localhost:3000`, a file of your project, or a site on the internet.
- **A browser of its own.** It is not your everyday browser, and agents cannot use it. When you close the view, everything in it is forgotten.

</details>

<details>
<summary><b>On the go</b> · 13</summary>

- **Write to it from your phone.** Make a bot of your own at Telegram or Discord, paste its token into the app, and write. The answer comes back there.
- **Begin a new chat from anywhere.** It is on your PC too, and you can go on with it there.
- **All five ways to ask.** `/mode` changes from Smart to a whole team, and `/chats` goes back to an older chat.
- **Pictures and files too.** Send them along with a question. Pictures that agents make come back to your phone.
- **You see it working.** The answer grows while it is written, and one button stops it.
- **It listens only to you.** Whoever else writes to your bot gets no answer.
- **It asks there too.** When an agent needs your yes, the question comes with two buttons. Deleting and other risky things need it in the app itself.
- **You open the projects.** A bot works in none until you allow it, and private ones never go through a messenger.
- **Or take the whole app along.** Open it in the browser of your phone or another computer, wherever you are. Tailscale connects your devices privately.
- **Nothing is open to the internet.** Your PC fetches the messages itself, and only your own devices can reach the app.
- **Each device signs in once.** Read a picture on the PC with the camera of your phone. You see all devices in a list, and shutting one out works at once.
- **Your PC stays awake for you,** if you like. One switch, and it does not fall asleep while you are away.
- **Made for a thumb.** On a phone every page fits, the menu is at the bottom, and a waiting question is one tap away.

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
<summary><b>Skills: say once how it is done</b> · 8</summary>

- **Write it down once.** How your release notes are written, how a report has to look, what has to be checked before something goes out. From then on every model can follow it.
- **Used when it fits.** Models know what each skill is for and read it only when your question needs it. So your allowance is not used up by instructions that nobody needs.
- **Or when you say so.** Begin a message with "/" and its name. A list appears while you type. It works through Telegram and Discord too.
- **More than words.** A skill can bring texts to look something up in, templates, and programs that a model can run after your yes.
- **An open format.** The same files work in Claude Code and other programs. Bring them in from a file, a folder or straight from Claude Code, and give your own away as one file.
- **Look before it comes in.** You read what a skill says, which programs it brings, and whether something is hidden in it.
- **Skills of a project wait for your yes.** They came with somebody's files. If a single letter in one changes, you are asked again.
- **Never more rights.** A skill cannot allow itself anything. The rules of your project count as always.

</details>

<details>
<summary><b>Planned jobs: work that starts by itself</b> · 8</summary>

- **By the clock.** Every day or only on Mondays, several times a day, once a month, once at a moment you choose, or again and again after so many minutes, hours or days.
- **When files change.** As soon as nobody has touched them for a moment. The job gets the names of the files, and what planned jobs change themselves does not start them again.
- **When a free allowance is back.** Of one service, or of any of them. Long work begins as soon as there is something to begin with.
- **Only looks,** unless you allow more for this job. Then the rules of your project count, and questions wait for you.
- **Never a cent.** A planned job uses only free models, whatever you have allowed elsewhere.
- **Nothing is forgotten.** A start that was missed is made up for, once. If a job was left out, the list says why.
- **Tidy.** Every start has a chat of its own with the day in its name, and the one before goes to the archive. Or let all answers stand in the same chat.
- **From your phone too.** Plan, start and stop jobs wherever you have the app open.

</details>

<details>
<summary><b>Works in your projects</b> · 9</summary>

- **A project is a folder.** Models see and change only what is inside it.
- **Four levels of trust.** Look only, ask me first, may change files, may work alone. You choose for each project.
- **Rules for this project.** Write down the style, the libraries to use and what must never be touched.
- **Notes that last.** What the app and its models have learned about a project is kept with it, and you can read, change and delete it.
- **Finds the right file.** An index on your own computer finds the parts that fit your question. Nothing is uploaded for it.
- **Also by what it means.** With one switch, a small model on your PC reads the files of a project once. From then on a question finds the right place in other words, or in another language.
- **Private folders.** Mark a project "Not for training" or "Private", and only services that promise it, or models on your own PCs, get its text. Even the words of a web search stay with your own search server.
- **A limit for each project.** Say how many requests one job may use there, and switch off single tools.
- **Secrets stay hidden.** Programs do not see keys or passwords from your computer's settings unless you name them.

</details>

<details>
<summary><b>61 tools, and your yes</b> · 17</summary>

- **Files.** Read, search, write, change, move and delete, always inside the project.
- **Programs.** Run commands, tests, checks and builds, also in the background, with a list of what is running.
- **Git.** Status, differences, history, branches, commits and merges.
- **Web.** Read a page, or search the web: with a free account at Tavily, which gives 1,000 searches a month and stops there, or with a search server of your own (SearXNG).
- **Pictures and sounds.** Have them made here and saved into the project.
- **Videos.** Open one from the project, read what is said in it, and cut it beside the chat.
- **Exact helpers.** Sums, dates, JSON and text changes are worked out by the app instead of guessed by a model.
- **Only the tools a question needs.** Every tool's description costs allowance, so models get just the groups that fit.
- **You see it before it happens.** The question shows the whole command, the folder, or every changed line.
- **A yes covers exactly what you saw.** Allow it once, for the chat, for the project or everywhere. "npm test" never allows anything more.
- **A no with a hint.** Refuse, and tell the model what to do instead.
- **Some things always ask.** Deleting folders, installing software, pushing code, publishing, and reading files that usually hold passwords.
- **Administrator rights, for one chat only.** This is there on Windows. For services, the firewall or an installation, Windows asks you once. You still see every such command first, and the rights end with a click or when the app closes.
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
- **Secrets in the safe.** Keys for servers are kept where your other keys are.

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
<summary><b>For your other programs</b> · 15</summary>

- **One address for everything.** Editors, chat programs and scripts that know OpenAI's or Anthropic's interface can use all your models through one address on your computer, those on your own PCs too.
- **Three formats.** OpenAI's Chat Completions and Responses, and Anthropic's Messages.
- **Many APIs at once.** Make one for each program: with its own name, key and format, and with its own model if you like. They all work at the same time.
- **You say who answers.** One model for good, a free one that the app picks for each request, or whatever the program asks for.
- **Pick by name.** Ask for "smart", "coding", "deep-work", "consensus", or for one exact model.
- **Tools, pictures and JSON.** Function calls, image input, JSON schemas and answers in pieces work as programs expect.
- **Conversations that go on.** A program can go on from any earlier answer, or give a conversation a name and send only what is new.
- **Nothing is done twice.** A program that lost its connection asks again and gets the same answer, without using your allowance again.
- **Nothing left out in silence.** What no free model can do is refused by name, and what has no effect is listed.
- **Questions for you.** If you allow it, a program can hand you a question for ChatGPT and the other websites, and fetch the answer later.
- **You see what is kept.** For each program: how many answers it can go on from, and one click to delete them.
- **Lines to copy.** The app shows address, key and model, ready to paste into the other program.
- **Tied to a project, if you like.** Then the models can use the app's tools there, within the rules of that project.
- **It cannot spend money.** No request from outside can switch the free rules off.
- **Closed until you open it.** Then only this computer can reach it, unless you allow your network.

</details>

<details>
<summary><b>For your other AIs</b> · 6</summary>

- **Let them hand in jobs.** Claude Code, Codex, Gemini CLI, editors and every other AI that knows MCP can give work to this app, do something else meanwhile, and fetch the answer. So the AI you pay for leaves work to free models.
- **Everything a job has here.** One agent or a whole team, with the app's tools, a plan, and tests at the end. The other AI sees how far it is.
- **Only where you allow it.** Tick the projects for each program. Below each one stands what a job can do there. What would need your yes is refused.
- **You see it all.** Every job stands in your list with the name of the program, and you can stop it, read it and take its changes back.
- **It goes on by itself.** Nobody has to wait for a job, and one that ran out of free allowance goes on when there is some again.
- **Connected in one line.** The app shows what to copy for each program, with address and key filled in.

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

- **Keys in the safe of your system.** They are in the Credential Manager of Windows or in the keychain of the Mac, never in the database, the log or anything a model reads.
- **Keys go to one place only.** A key is sent to its own service over an encrypted connection, and redirects are never followed.
- **No account with us, no tracking.** The app talks to the services you connected and to the pages you allow. Once a day it asks GitHub whether there is a new version, and you can switch that off.
- **Text is never an order.** What stands in files, pages and answers of other models is marked as information and cannot change a rule.
- **Nothing loads by itself.** Pictures from the internet in an answer are shown as links, so nobody can count or follow you with them.
- **A locked door.** The window talks to the engine only on this computer, with a new address and a new secret at every start. Your other devices come in only after you have opened a door for them, and each one with a key of its own.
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

- **Light and dark.** Follows your system or your choice.
- **Your colour.** Choose one of the set or your own. Light and dark each get a shade that is easy to read.
- **Text from 11 to 24.** Everything grows with it. More or less space, and less movement if you like.
- **Keyboard first.** Every page can be used without a mouse.
- **Small windows too.** The pages fit a narrow window beside your editor, and the screen of a phone.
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
<summary><b>On Windows and on the Mac</b> · 10</summary>

- **No administrator rights.** Installs for your user in one step, with one line.
- **Windows 10 and 11, and Macs with a chip by Apple** (M1 or newer) with macOS 15 or newer.
- **Small.** It uses the web part that is already in your system instead of bringing a whole browser.
- **Works in the background.** Close the window during a job, and the app offers to go on without it until it is done.
- **Awake while it works.** The computer does not fall asleep in the middle of an answer, a download or a test. The screen may still go dark, and you can switch it off.
- **Starts when you sign in,** if you want it to.
- **Updates with one click.** The app tells you about a new version and what changed. One click installs it and opens the app again, never in the middle of a job. Your chats, keys and settings stay.
- **Signed updates.** A new version counts only if it carries the signature this app knows, and only if the file is exactly the one that was signed.
- **Nothing is left running.** Whatever the app has started ends with it, also after a crash.
- **Leaves cleanly.** Remove it, and decide whether your keys go too.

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

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-12-dark.svg"><img src=".github/readme/band-12-light.svg" width="830" alt="Line 12 of 13 on the bill: One line, then a key, 0.00"></picture>

## Start in three steps

1. **Install it.** On Windows, open PowerShell and paste this line:

   ```powershell
   irm https://zaimzamzuri.my/savonius/win | iex
   ```

   It runs [this script](scripts/install.ps1), which you can read first. Or take [Savonius-setup.exe](https://github.com/zaimzamzuri/savonius/releases/latest/download/Savonius-setup.exe) and run it. It needs no administrator rights. The installer is not signed yet, so Windows asks once: choose "More info", then "Run anyway".

   On a Mac, open the Terminal and paste this one ([the script](scripts/install.sh)):

   ```sh
   curl -fsSL https://zaimzamzuri.my/savonius/mac | sh
   ```
2. **Connect a free account.** Open **Providers**, pick a service, follow the link to its key page and paste the key. Google AI Studio is the one to begin with: one key, eight models, no card. Google learns from what you send there, and people may read it, so nothing private. And its free part is not for the EEA, Switzerland and the United Kingdom: OpenRouter and Groq are the start there, also without a card. No account at all? Open **My PCs** and press *Get it* beside the model that suits your computer.
3. **Ask something.** Beside the answer you see which model wrote it, why that one, and what is left.

Would you like to look around first? Without an account, simple rules on your computer give practice answers, always marked as practice.

The [guide](docs/GUIDE.md) shows the rest. [Providers](docs/PROVIDERS.md) lists what each service gives, what it does with your text, and which small deposit is worth it.

**Update:** the app tells you about a new version, and one click installs it. From version 0.1.0 you need the line once more, because it has no such button yet. Chats, settings and keys stay where they are. **Remove:** on Windows uninstall it like any app. A tick box decides whether your data goes too. On a Mac the [guide](docs/GUIDE.md#remove-the-app) has one line for it.

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/readme/band-13-dark.svg"><img src=".github/readme/band-13-light.svg" width="830" alt="Line 13 of 13 on the bill: One address for them all, 0.00"></picture>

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

Settings > Other programs opens an address on your computer that works like OpenAI's and like Anthropic's. Make a key for each program there, with a model of its own if you like, choose "OpenAI compatible" in your program and enter:

| Setting | What to enter |
|:---|:---|
| Address | `http://127.0.0.1:8080/v1` |
| Model | `orchestrator/smart` |
| Or one of these | `orchestrator/instant`, `orchestrator/coding`, `orchestrator/deep-work`, `orchestrator/consensus`, or one exact model |

Answers in pieces, function calls, pictures, JSON schemas and conversations that go on (`/v1/responses`) work as programs expect. No request from outside can switch the free rules off. [Interface for other programs](docs/API.md) has the rest.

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
<summary><b>Which accounts should I make first?</b></summary>

Google AI Studio, then OpenRouter and Groq. None of them needs a card. One Google key brings eight models and the most free requests, but Google learns from what you send there and people may read it, and its free part is not for the EEA, Switzerland and the United Kingdom. For private things take a model on your own PC. Kenari and Inferaft give more room. One account per person at each service.

</details>

<details>
<summary><b>What happens when everything is used up?</b></summary>

The *Usage* page shows when each allowance comes back. A job waits and goes on by itself, and you can close the window meanwhile. With a model on your own PC, that one takes over. To get more out of what you have, use Instant for small things, start a new chat for a new topic, and connect one more service.

</details>

<details>
<summary><b>Who can read what I ask?</b></summary>

The service whose model answers, and nobody else. With a model on your own PC it is nobody at all. What each one does with it stands in the table above and in the app, before you connect it. Some services learn from free requests or keep them, so mark a project "Private" or "Not for training" if that matters, or do not use it for such a text. We get nothing: there is no account with us, no tracking and no crash report.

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
<summary><b>Do I need a strong PC?</b></summary>

For the free services, no: the work is done there. For models of your own it helps. The app shows what fits before you download anything: the smallest recommended one runs on a Mac mini with 8 GB of memory, and larger ones share the work between graphics card and RAM. Pictures need a graphics card or a newer Mac to be quick, and videos are slow on most computers.

</details>

<details>
<summary><b>Can it use my Ollama or LM Studio?</b></summary>

Yes. Type its address under *Providers > Add your own*. The app finds the models by itself. You do not need them for models on your own PC, because the app brings llama.cpp.

</details>

<details>
<summary><b>Does it use ChatGPT for me?</b></summary>

Not behind your back. The websites of ChatGPT, Qwen, DeepSeek, Kimi and GLM are free for people and closed to programs, and the app keeps to that. Under *By hand* it writes the text for you, you paste it there and bring the answer back. The conversation goes on here.

</details>

<details>
<summary><b>What is different on a Mac?</b></summary>

It needs a chip by Apple and macOS 15 or newer. The app is not signed by Apple, because that costs money every year. So take the line for the Terminal: macOS blocks an unsigned app that a browser has loaded. Administrator rights for a chat are only there on Windows, and the program for pictures needs macOS 26.

</details>

<details>
<summary><b>Is there a version for Linux?</b></summary>

Not yet. The engine is written for it, but the window and the packages are only made for Windows and Mac. It is on the [roadmap](docs/ROADMAP.md).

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
cd apps/desktop && npm run pack        the installer for Windows, on a Mac the zip file with the app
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
