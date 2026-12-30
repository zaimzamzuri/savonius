# Changes

All notable changes. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## 0.15.0, not released yet

Two more programs for the models on your own PC.

### New

- **Strata, for models that are larger than your graphics card.** The parts that are asked for most lie on the card, and the rest in RAM. *My PCs* has a list of eleven such models, for text and pictures, says which of them fit your computer, and brings one with its program in one click. For cards by NVIDIA, AMD and Intel, and for Macs with macOS 15.
- **Betelgeuse, for the RTX 30 series.** A copy of llama.cpp that was made for exactly these cards. Install it on *My PCs*, then choose in the settings of a model which of the two runs it.

## 0.14.0, 2026-12-28

Your own ComfyUI works from here, and models that are made for Apple's or Intel's chips run too.

### New

- **Your ComfyUI beside our models.** Do you have ComfyUI? *Media > Models and program* takes over your workflows, with your models and LoRAs. Choose something you have made there, tick what you want to set, and it is one more model in the form. You see how far it is and the picture so far, you can stop it, and the results come into the gallery.
- **Chats order from it too.** "Draw a fox for the start page" takes your workflow when it is the one in use.
- **On this computer or on another one at home.** On this computer the models that answer make room on the graphics card first.
- **Never a cent.** A workflow with one of ComfyUI's paid nodes is refused.
- **MLX on Macs.** Apple's own program for its chips comes with one click, beside llama.cpp. Choose *For MLX* in the search on *My PCs*, and get one of the many models that are published for it. It stands beside the others: in chats, in teams, and for your other PCs. MLX needs macOS 15.
- **OpenVINO on PCs with a chip by Intel.** Intel's own program for its processors and graphics comes with one click too. Choose *For OpenVINO* in the search, and get one of the models that Intel and others publish for it, also some that see pictures.

### Repaired

- **A model on your own computer that found no room** can be asked again right after you have closed something. Until now each failure made the next question wait longer, up to several minutes.

## 0.13.1, 2026-12-27

For everybody who begins: one free Google key is enough for chats, files and code.

### New

- **Google AI Studio stands first.** *Providers* marks it "Start here": one key, eight models, no card. The app says what you should know before: Google learns from what you send there and people may read it, so nothing private belongs there. In the EEA, Switzerland and the United Kingdom apps may use only its paid part, so OpenRouter and Groq are the ones to begin with there.
- **Gemma 4 at Google,** in two sizes, with 14,400 requests a day each. Both read pictures and can use tools, and Google has no paid price for them. They take at most 16,000 tokens a minute, so long chats go to the other models.
- **Google's limits, model by model.** Until now the app guessed 5 requests a minute and did not know how many there are a day. Now it knows both: 20 a day for each strong model, 500 for each light one. It shows what is left and changes to another model in time. These are the limits of a free project on 27 December 2026. If Google shows you others, you can enter them in the profile.

Nobody has tried Google with a real key yet. After connecting, *Full check* says what works with yours.

### Repaired

- **The browser of the agents and of the live view still asked its maker two things.** When a page had a form, Edge told Microsoft and Chrome told Google which fields it has. That goes out as numbers made from their names, not what somebody types in. Chrome also asked Google whether there is an AI search for this country. Both are switched off now, and a test listens whether it stays that way.
- When a page did not open, the app could name the wrong reason: that of another address which the page or the browser had wanted before.
- On computers with some of Intel's server processors, the app said that a part of a model lies on the graphics card, although there was none.
- When a program was stopped on a busy computer, the last lines it had written could be missing.
- When a site offered a file instead of a page, a busy computer said only that the page could not be opened. Now it says which file it was.

## 0.13.0, 2026-12-27

The biggest step so far: models on your own computers, your PCs working together, a version for the Mac, and an assistant that talks, remembers, makes pictures and cuts videos.

0.1.0 cannot update itself, so this version has to be installed by hand once more: run the line from the website, or the installer. Everything you have stays. From now on one click is enough.

Tried so far with the real programs, on Windows and on a Mac: models on your own PC, the voice, pictures, videos, music, sounds and the video editor. On Windows only the models ran on a graphics card so far. No service has been tried with a real account yet. The [status](https://github.com/zaimzamzuri/savonius/blob/main/docs/IMPLEMENTATION_STATUS.md) says it for every part.

### Models on your own PC, and new versions with one click

- **Models on your own PC.** The new page *My PCs* brings llama.cpp and open models here. It looks at your graphics card, RAM and drives and says which models fit, before anything is downloaded. What is larger than the card goes into the RAM. Several models stay in memory together as long as they fit.
- **Everything on Hugging Face.** Search there or paste an address, and see how each variant would run on this PC. Downloads go on where they were cut off.
- **Your own files too.** Choose the folder in which another program such as LM Studio keeps its models, and they are all here. Nothing is copied.
- **Optimize.** One click gives a model real work, tries one setting after the other, and keeps what is clearly faster. You choose whether speed or a long memory matters more, and you see the numbers before and after. Every setting can also be changed by hand.
- **Work goes on at home.** When the free allowances in the cloud are used up, your own PC takes over. Under *Settings > Choosing models* you decide whether it comes last, first, like all others, or only when you pick it.
- **Services of your own.** *Providers > Add your own* takes an address and a key: Ollama, LM Studio, another PC, or a service on the internet. OpenAI's and Anthropic's format both work, and the app finds out which one it is.
- **As many APIs as you like for other programs.** Each has its own name, key, format and model, and they all work at the same time. Anthropic's Messages is new beside OpenAI's Chat Completions. The app shows the lines to copy.
- **Web search with a free account.** Tavily gives 1,000 searches a month without a card. The app counts them and stops when they are used up. Projects marked "Not for training" or "Private" never search there.
- **New versions with one click.** The app tells you about a new version and what changed, checks its signature, waits until nothing is at work, installs it and opens again. It looks once a day, and you can switch that off.

### All your PCs together

One is the main one, and the others run models for it, all at the same time.

- **Let your other PCs help.** Install the app there too, switch on *Help another PC*, and type the code that it shows at your main PC. The app finds the other PC in your network by itself. No account and no cloud, and the line between them is encrypted.
- **Who does what.** One PC writes the code, another one reviews it, the third one makes summaries, listens and reads aloud. Give a kind of work to a PC or to one model there, or let the app decide. Agents that work at the same time spread over your PCs.
- **All of them on one page.** *My PCs* shows the graphics card, the free memory and the models of each one. Bring models to any of them, optimize them there and change their settings, without getting up.
- **Your things stay on your main PC.** A helper gets what a question needs and gives back the answer. It cannot open your files, run commands or see your keys, and it keeps nothing of what it was asked.
- **If a PC is off, work goes on.** Another PC or a model in the cloud takes over. When the helper is on again, it is back by itself, also with a new address.
- **Awake while it works.** Windows no longer puts the PC to sleep in the middle of an answer, a download or a test. A helper stays awake as long as your main PC is connected. You can switch off both. And *On the go* has a switch that keeps your PC awake while you are away.

### For the Mac too

- **The whole app on a Mac** with a chip by Apple (M1 or newer) and macOS 15 or newer: the same window, the same free models, the same tools.
- **Installed in one line,** without a password and without administrator rights, and updated with one click from inside the app. The command line comes along.
- **Models on its graphics part.** A Mac has one memory for everything, and the app reckons with that. It shows which models fit, brings llama.cpp for it, and *Optimize* finds the best settings.
- **Your keys lie in the keychain** of macOS, in one entry.
- **Together with your PCs.** A Mac can help a Windows PC with its models, and the other way round.

### Pictures, videos, music and sounds

Made on your own computer.

- **The new page *Media*.** Say what you want to have, and an open model on your computer makes it: a picture, a clip of a few seconds, a song, a sound, or a text that is read aloud into a file. It costs nothing, and nothing is sent to a service.
- **Ask for it in a chat.** "Draw a fox for the start page and put it into the folder images." Every model that can use tools can have it made this way, also one in the cloud that cannot draw itself.
- **One click to set up.** The app names the model that suits your graphics card, says how much there is to download, and brings the program along.
- **Videos can begin with a picture,** one of yours or one that you have just made.
- **Songs with your own words,** in 20 languages, or music without singing.
- **All values by hand:** size, length, steps, tempo and more. The same seed brings the same result back.
- **A gallery** keeps everything until you delete it, with the words it was made with.
- **Free for work too.** All of these models have the licences Apache-2.0 or MIT.

### A video editor that the AI can work in

- **Write what you want.** "Cut the silences and the ums", "Make a 30-second vertical clip from the best part", "Add Malay and English subtitles". The model reads what is said and when, looks at stills of the scenes, and changes the timeline in front of you.
- **Or do it by hand.** Pull at the clips, part them, put them in another order. Titles, music, loudness, and the format for telephones are there too.
- **Every change can be taken back,** yours and those of the AI, as many as you like.
- **Your own files are only read.** Everything runs on your computer. The finished video is an MP4 file in the folder you choose, up to 4K.
- **What is said, written down.** Open models do it on your computer in 99 languages, with the time of every word. Correct a line, and the subtitle is right. Models translate them into other languages.
- **With every model that can use tools,** also a small one on your own computer.
- **The new page *Video editor*** keeps your videos. Clips and music from the page *Media* can be used right away.

### Talk with it, and see what is being built

- **Speak instead of typing.** Click on the microphone in the message box. Your words appear while you speak, and Enter sends them.
- **Hear the answer.** It is read aloud while it is being written, and stops as soon as you start talking. The loudspeaker below an answer reads that one at any time.
- **Your voice stays on your PC.** Open models write down 30 languages and read aloud here, and only the text goes to the model that you use. The first click brings them, 1.2 GB for English.
- **Choose the voice.** 16 voices for English run on any PC. Four others speak 30 languages and need a graphics card. Language, microphone, voice, speed, and when answers are read: all of it is under *Settings > Voice*.
- **A live view beside the chat.** The page your agents work on, as it is right now. Click in it, type and scroll as in any browser. It finds the program that an agent started, or shows the pages in your folder without any server.
- **Point at it.** Click on a button, a picture or a heading in the page, and say what should be different. The agent gets its name, its place, its look and its file, so you need not describe where it is.
- **It keeps up.** When files change, the page loads itself again, and it waits while you are typing in it. Switch that off under *Settings > Tools*.
- **As on a phone.** One click shows the page at the size of a phone, with a finger instead of a mouse.
- **Watch an agent at work.** While an agent tries out a page, you see what it sees.

### Your assistant to go

Your assistant to go: write to it from your phone, or open the whole app there. The new page *On the go* sets up both. Your PC has to be on for it, with the app open.

- **Telegram and Discord.** Make a bot of your own there, paste its token into the app, and write to it. That starts a new chat in the app, and the answer comes back to your phone. All of these chats are on your PC too, and you can go on with them there.
- **Everything the chat can do.** Send pictures and files along, begin new chats, go back to older ones, and choose between Instant, Smart, Coding, Deep Work and Consensus. You see the answer grow, and one button stops it.
- **Only for you.** The bot answers one account, and that is yours. When an agent needs your yes, the question comes with two buttons. Deleting and other risky things need it in the app itself, and administrator rights are never given from there. A bot works in no project before you open it.
- **The whole app on your other devices.** Open it in the browser of your phone or another computer, wherever you are. Tailscale connects your devices privately, so nothing of your PC is open to the internet. Each device signs in once: read a picture on the PC with the camera of your phone. You see them all in a list, and shutting one out works at once.
- **It fits a phone.** The pages are in a bar at the bottom, every page fits the screen, buttons are large enough for a finger, and a question of an agent is one tap away. Held sideways it works too.

### It remembers, and it stays with long work

- **The Brain.** After a chat or a job the app writes down what is worth knowing later: facts, decisions, lessons. Every model gets the notes that fit your question, so you need not explain things twice. You see all of them on the new page *Brain*, and can change, switch off or delete each one.
- **You have the last word.** What comes from chats with web pages, files from elsewhere or a messenger waits for your OK, because such texts can hide instructions. Private notes only go to models on your own PCs. Learning can be switched off, for everything or for one project.
- **Found by meaning.** With a small free model on your PC, notes are also found when you say it in other words or in another language. Projects can have that for their files too, with a switch in their settings.
- **To your other PC in one file.** Export it there, import it here. Nothing is doubled, and keys are never part of it.
- **A plan in sight.** An agent that works on something longer shows its plan above the message box, and which step it is at. If a model stops halfway through its plan, it is asked once to go on.
- **Change the model in the middle.** Pick another one while a job is running, and it takes over at the next step. It gets everything it has to know: the goal, the decisions, what is done and what comes next. The app checks beforehand whether the new one can take it.
- **Go back to any step.** One click puts the files back as they were before a step or a question, and the chat as well if you want. You see beforehand what happens to each file. Changes made by commands and Git count too, and you can take the going back itself back.
- **How full is its memory?** The small ring beside the microphone shows it. When it gets full, the oldest part goes along as a summary, and the model can still look up everything in it.
- **Long jobs keep their facts.** When a job gets longer than the memory of the model, its first steps make room. Before that a model writes down what the job needs from them, and these notes stay word for word until the end.
- **Long results to the end.** When a file or the output of a command is too long, a model can now read on in it instead of doing the same thing again.
- **Less waiting with models on your PC.** What such a model has read, it need not read again with the next question. With room for 32,000 tokens or more, a recorded job of 40 steps took 20 to 53 % less reading. With 16,000 it depends on the model. A long chat took 82 % less.
- **Fewer useless hits.** Words such as "where" and "which" no longer lead the search in a project astray.

### ChatGPT and other websites by hand, and a better interface for programs

Some websites only allow people. Now they are of use here too, and other programs get an interface they can rely on.

- **ChatGPT, Qwen, DeepSeek, Kimi and GLM by hand.** Their websites are free for people and closed to programs. Choose one as the model of a chat: the app writes a text with everything that matters, you take it there and paste the answer back. The app itself never opens, asks or reads these websites.
- **One conversation across all of them.** Ask ChatGPT, go on with a free model, and take the next question to Kimi. While a chat there has room, you only take along what is new. When it is nearly full, the next text begins a new one, with a summary.
- **It waits for you.** The new page *By hand* shows every question that is on its way. Each one waits for 24 hours, also when the app was closed.
- **OpenAI's Responses for your programs,** beside Chat Completions and Anthropic's Messages. A program can go on from any earlier answer, and look for one later that takes its time.
- **Conversations with a name.** A program can give its conversation a name and send only what is new. If two of them write at the same time, nothing gets mixed up.
- **The same request twice, done once.** A program that lost its connection asks again under the same name and gets the same answer. Your allowance is not used a second time, and nothing is changed twice in your project.
- **DeepSeek Harness with your free models.** What to enter there is in the [interface for other programs](https://github.com/zaimzamzuri/savonius/blob/main/docs/API.md#deepseek-harness).
- **Programs can hand you a question** for one of the websites, if you allow it, and fetch the answer when you have brought it.

### Jobs that start by themselves, and skills

Say once how something is done, and when.

- **Plan a job.** Say what should be done and when: every morning, on Mondays, on the last day of the month, once, or every two hours. The new tab *Planned* under *Agent runs* shows all of them, when each one starts next, and what came of it the last time.
- **When files change.** A job can start as soon as files of a project have changed and nobody has touched them for a moment. It gets their names. What planned jobs change themselves does not start them again.
- **When a free allowance is back.** A long job then begins as soon as there is something to begin with.
- **They may only look,** unless you allow more. Then the rules of the project count, and questions wait for you. Administrator rights are never part of it.
- **They never cost money,** whatever you have allowed elsewhere.
- **Nothing is forgotten.** If the app was closed at that time, the job is made up for once. If one is left out, the list says why.
- **Skills.** Write down once how a kind of work is done, such as your release notes or a report. Models read it by themselves when it fits, or you call it: begin a message with `/` and its name. The new tab *Skills* is under *Tools*.
- **They work elsewhere too.** Skills have the same open format as in Claude Code and other programs. Bring them in from a file, a folder or straight from Claude Code, and give your own away as one file.
- **You look first.** Before a skill comes in, you see what it says, which programs it brings and whether something is hidden in it. Skills that came with a project wait for your yes, and wait again when anything in them changes. None of them can allow itself anything.

### Other AIs can hand in jobs

- **Work for free models, from the AI you use already.** Claude Code, Codex, Gemini CLI, editors and every other AI that knows MCP can start a job here, go on with something else, and read the answer later. One agent does it, or a whole team.
- **Connected in one line.** Make a new API under *Settings > Other programs*, choose *MCP*, and copy the line for your program.
- **Only in the projects you tick,** with the rights each of them has. Nobody is there to say yes, so whatever would need it is refused. Jobs never cost money.
- **You see all of them** under *Agent runs*, with the name of the program. Stop one, read it, or take its changes back.

### Administrator rights for one chat, on Windows

For the work that cannot be done without them.

- **Administrator rights for one chat.** Services, the firewall, installing something for everybody: when a command needs these rights, the agent asks you, and Windows asks you once. Or you switch them on yourself, with the shield above the messages. Every command with these rights still asks you first. You see all of it, and what stands in the files of your project that it runs.
- **They end again.** With a click, after an hour without use, and when the app closes. When the app starts they are always off. Other chats, teams and other programs never have them. The number of minutes, and whether agents may ask at all, is under *Settings > Tools*.

### Changed

- Some names in the window fit every system now: *Start when I sign in*, *Keep this computer awake*, *Call me*. The switches do what they did before.
- Errors for other programs have the names that OpenAI's libraries know, and say whether it is of use to ask again: `rate_limit_exceeded` instead of `rate_limited`, `free_entitlement_unavailable` instead of `quota_exhausted`, `provider_timeout` instead of `network_timeout`, and 503 instead of 502. The whole list is in the [interface](https://github.com/zaimzamzuri/savonius/blob/main/docs/API.md#errors).
- What a program asks for and no model here can do, such as how likely each word was, is refused by name. Until now it was left out without a word.

### Fixed

- The address for other programs is right in the window. It had `/v1` twice, so whoever copied it from there got no answer.
- A very long command or line of a file no longer runs out of sight on the right when an agent asks you. It goes on below, so you see all of it before you say yes.
- The question about a program that stays in the background now says correctly when it ends: when you stop it, when you stop the job, or when the app closes. The end of the job alone does not stop it.
- An idea from the start page no longer comes back into the message after you have sent it. And a file that takes long to read stays in the chat you gave it to.
- *How this answer was made* opens and closes at the first press.
- Keys are hidden in very long results of tools as well. When such a result was cut in the middle of a key, a part of it could be left, and the whole result that is kept on your PC was not cleaned.
- A model can read on in a long attached file with later questions too, not only with the first one.
- Programs that let the app do a longer piece of work and read along get a blank line between its steps. The texts ran together before.
- They also get every word of it. When a program read slowly, the end of a long answer could be missing.
- When another model takes over in the middle of a job, it gets the earlier steps in the form that its family reads. Mistral, Llama, Kimi and gpt-oss each want them differently, and could refuse the whole conversation before.
- Every model gets all instructions when a program sends them in several parts. gpt-oss and MiniMax left one out without a word, and Qwen 3.5 refused the request.
- Two switches in the settings of a project that are pressed quickly one after the other both count. The second one could take back the first.
- A project whose files should not be read into the search index is left alone. A model that searched there could still have it read, and switching it off did not delete what had been read before.
- An API that belongs to a private project keeps to its privacy in every request. When a program brought its own tools or named a model, any free provider could get the text before.
- *Quit* in the menu beside the clock asked again and again when it was clicked more than once.
- The name of a chat no longer ends in the middle of a number or a file name. "What is new in 1.4?" became "What is new in 1".
- A file no longer comes along with a question only because both have one word in common. Small models ran after such files instead of answering.
- Small models no longer repeat parts of the app's own instructions, and one word is one word when you ask for one.
- On Windows a change to a file could fail while a virus scanner or another program was still reading it. The app now tries again for a moment.

## 0.1.0, 2026-12-24

The first version.

- **Free models of eleven providers** in one place: OpenRouter, Groq, Google AI Studio, Kenari, Inferaft, dl.new, Experiential Labs, NVIDIA NIM, NovAI, AIHubMix and LLM Gateway. Written after their public documentation, not yet tried with real accounts. Others can be added with a text file.
- **Strict free mode.** Only what is proven to cost nothing is used, and a charge that shows up anyway switches the model off.
- **Allowances** for every window a provider has, counted from a ledger, with a reserve for hard tasks.
- **Five ways to ask:** Instant, Smart, Coding, Deep Work and Consensus. Every choice of a model is explained.
- **48 tools** for files, programs, git, the web, a browser, documents and SQLite files, with permissions for each project and a way back for changed files. A yes that is remembered covers exactly the command you saw.
- **A browser for agents:** they open pages in Edge or Chrome, click, fill in forms and take pictures. Always in an empty profile, never in yours. Whatever could send or change something on a site asks first, and pages from the internet cannot reach your PC or your network.
- **Teams of agents** that work in a copy of the project and ask once at the end.
- **Jobs that go on by themselves** when an allowance comes back, and after a crash.
- **Tool servers** (Model Context Protocol).
- **36 benchmark tests** with fixed rules, and a table of what each model did at each provider.
- **An address for other programs** that speaks OpenAI's Chat Completions.
- **A command line** with the same engine.
- **Backups** every week, and all chats as text files. A backup from another computer brings everything along except what was allowed there.
- **A window** with a light and a dark theme, ten pages and an installer for Windows.
- **One line to install it** in PowerShell, which compares the download with its published fingerprint. The same line updates it.
- **Free software** under the AGPL-3.0. *Settings > About* names the work of other people in it.
