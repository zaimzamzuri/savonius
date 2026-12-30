# Everything Savonius does

Savonius is a free app for Windows and the Mac that brings the free parts of many AI services together. This is the whole list, in plain words. What is not finished or not tried yet stands in the [status](IMPLEMENTATION_STATUS.md).

## Free models in one place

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

## Models on your own PC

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

## Your PCs together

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

## Never a cent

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

## Your free allowance, counted for you

- **Every limit in view.** Requests and tokens for a minute, five hours, a day, a week, a month or in all, for each account, with the time when they come back.
- **Booked before it is used.** The most a request can need is held first and settled afterwards, so several agents at once cannot run over a limit.
- **The service's own numbers win.** When a service reports that less is left, for example because another program used the same account, that number counts.
- **A reserve for hard questions.** When little is left of a strong model, the rest is kept for the tasks that need it.
- **Work goes on by itself.** When every free model is used up, a job waits and continues as soon as one is back.
- **See where it went.** Charts by day, and tables by model, service and purpose: requests, tokens, the wait for the first word and what failed.
- **Every request on record.** Open any of them to see the model, the reasons, the tokens and the outcome.

## The right model for every question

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

## Five ways to ask

- **Instant.** Quick answers that use the least of your allowance.
- **Smart.** The usual choice: looks at the question and finds a model that fits.
- **Coding.** Works in a project: reads and changes files, runs commands and tests.
- **Deep Work.** Gives a big job to a team with a plan, and checks the result.
- **Consensus.** Asks different models the same thing and tells you what they agree on.

## Chat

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

## The Brain: it remembers for you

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

## Long jobs that hold together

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

## Ask ChatGPT and others by hand

- **Five websites beside your models.** ChatGPT, Qwen, DeepSeek, Kimi and GLM are free for people and closed to programs. The app writes the text, you take it there and bring the answer back.
- **One conversation, wherever it goes on.** Ask ChatGPT, go on with a free model, and take the next question to Kimi. Each of them gets to know what was said before.
- **Only what is new.** While a chat there has room, the app writes nothing twice.
- **A new chat in time.** When a chat there is nearly full, the next text has your instructions, a summary and the last questions in it.
- **Notes and files come along.** Notes that fit and parts of your project's files go into the text, as far as there is room.
- **Nothing gets lost.** A question waits for 24 hours, also when the app was closed. An answer that you paste twice is there once, and one that broke off can go on.
- **Never behind your back.** There is nothing in the app that opens, asks or reads these websites. For each one you see why, and what it does with your words.

## Speak and listen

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

## Pictures, videos, music and sounds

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

## A video editor that the AI can use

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

## A live view beside the chat

- **See it grow.** The page your agents build stands beside the chat and shows each change a moment after it was made.
- **It really works.** Click, type, scroll, choose from lists and go back, as in any browser, with text as sharp as there.
- **Point and say.** Click on a part of the page, write "make this green", and the agent knows which part you mean and where it comes from.
- **No server needed.** Plain pages are shown straight from your folder. If an agent starts a program such as a dev server, its page is found by itself.
- **PC or phone.** One click shows how the page looks and feels at the size of a phone.
- **Watch your agents.** While an agent tries out a page, you see what it sees, step by step.
- **Any address.** Type `localhost:3000`, a file of your project, or a site on the internet.
- **A browser of its own.** It is not your everyday browser, and agents cannot use it. When you close the view, everything in it is forgotten.

## On the go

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

## Deep Work: a team for big jobs

- **A plan first.** A strong model splits the goal into tasks and says which depends on which. If you like, it waits for your yes before the work starts.
- **Several agents at once.** Tasks that do not touch the same files run side by side.
- **Twelve roles.** Architect, coder, debugger, tester, researcher, writer, reviewer and more, each with its own instructions and tools.
- **Your files stay untouched.** The team works in a copy of your project until everything is finished.
- **Tests and a second pair of eyes.** The project's own tests run, and a model of another family checks the result against your goal. What is wrong is repaired, at most twice.
- **One question at the end.** You see all changes together and say yes or no. After a no, the result is kept for a week.
- **Take it all back.** One click undoes the whole job.
- **Watch it work.** The plan is drawn as boxes. Click one to see its model, its files and its report.
- **Pause, stop, go on.** At any time, also after closing the app or after a crash.

## Consensus: more than one opinion

- **Two to five opinions.** Different models answer without seeing each other's text.
- **Real differences only.** Models of the same family count as one opinion.
- **What they agree on.** You get one answer, and you see where the models agree and where they do not.

## Skills: say once how it is done

- **Write it down once.** How your release notes are written, how a report has to look, what has to be checked before something goes out. From then on every model can follow it.
- **Used when it fits.** Models know what each skill is for and read it only when your question needs it. So your allowance is not used up by instructions that nobody needs.
- **Or when you say so.** Begin a message with "/" and its name. A list appears while you type. It works through Telegram and Discord too.
- **More than words.** A skill can bring texts to look something up in, templates, and programs that a model can run after your yes.
- **An open format.** The same files work in Claude Code and other programs. Bring them in from a file, a folder or straight from Claude Code, and give your own away as one file.
- **Look before it comes in.** You read what a skill says, which programs it brings, and whether something is hidden in it.
- **Skills of a project wait for your yes.** They came with somebody's files. If a single letter in one changes, you are asked again.
- **Never more rights.** A skill cannot allow itself anything. The rules of your project count as always.

## Planned jobs: work that starts by itself

- **By the clock.** Every day or only on Mondays, several times a day, once a month, once at a moment you choose, or again and again after so many minutes, hours or days.
- **When files change.** As soon as nobody has touched them for a moment. The job gets the names of the files, and what planned jobs change themselves does not start them again.
- **When a free allowance is back.** Of one service, or of any of them. Long work begins as soon as there is something to begin with.
- **Only looks,** unless you allow more for this job. Then the rules of your project count, and questions wait for you.
- **Never a cent.** A planned job uses only free models, whatever you have allowed elsewhere.
- **Nothing is forgotten.** A start that was missed is made up for, once. If a job was left out, the list says why.
- **Tidy.** Every start has a chat of its own with the day in its name, and the one before goes to the archive. Or let all answers stand in the same chat.
- **From your phone too.** Plan, start and stop jobs wherever you have the app open.

## Works in your projects

- **A project is a folder.** Models see and change only what is inside it.
- **Four levels of trust.** Look only, ask me first, may change files, may work alone. You choose for each project.
- **Rules for this project.** Write down the style, the libraries to use and what must never be touched.
- **Notes that last.** What the app and its models have learned about a project is kept with it, and you can read, change and delete it.
- **Finds the right file.** An index on your own computer finds the parts that fit your question. Nothing is uploaded for it.
- **Also by what it means.** With one switch, a small model on your PC reads the files of a project once. From then on a question finds the right place in other words, or in another language.
- **Private folders.** Mark a project "Not for training" or "Private", and only services that promise it, or models on your own PCs, get its text. Even the words of a web search stay with your own search server.
- **A limit for each project.** Say how many requests one job may use there, and switch off single tools.
- **Secrets stay hidden.** Programs do not see keys or passwords from your computer's settings unless you name them.

## 61 tools, and your yes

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

## A browser for agents

- **Tries out what you build.** Agents open a page in Edge or Chrome, click, type, choose, scroll and check the result.
- **Shows you pictures.** Screenshots appear in the chat, next to the steps that led there.
- **Never your browser.** Agents get an empty browser of their own that is deleted afterwards. Your sign-ins, cookies and history are not in it.
- **Asks first.** A new site asks you, and so does whatever could send or change something there, such as a button or a password. You read each step in words.
- **Sites you trust.** List a site or a program on your own computer, such as localhost:3000, and nothing there asks. Pages from the internet still cannot reach that program, or anything else in your network.
- **Finds script errors.** Agents can read what went wrong on your page.

## Documents and data

- **PDF, Word, Excel and PowerPoint.** Models read their text, search in them and sum up long ones.
- **SQLite files.** Look at tables and ask questions. Changing data needs your yes.
- **Long texts.** Large files go to models with room for them, or are read in parts.
- **Fixed formats.** Get answers as JSON that follows a scheme you give.

## Tool servers (MCP)

- **Paste and go.** Paste the settings from a server's manual: a command, an address or the text for another app.
- **You see what would run.** The exact program, its arguments and its settings, before it starts. If any of it changes, the app asks again.
- **Five versions of the protocol.** From 2024-11-05 to 2026-07-28, over pipes and over HTTP.
- **Called when needed.** Tools of a server come along when you name it, so they do not make every question longer.
- **Free there too.** In strict free mode a server is used only when you have confirmed that it costs nothing.
- **Secrets in the safe.** Keys for servers are kept where your other keys are.

## Models and playground

- **Every free model in one table.** What it can do, how much it can read, its speed on your connection and what is left of it today.
- **Marks for each kind of task.** From 0 to 100, first as a careful guess and later from your own tests. Move them if you know better.
- **Compare side by side.** Send one question to several models and read the answers next to each other.
- **Every setting.** Temperature, top P, seed, stop words, longest answer, thinking, tools and formats.
- **See exactly what is sent.** The full request, before it leaves.

## Tests of your own

- **36 tests in 18 groups.** Reasoning, code, tools, long texts, languages, pictures and more, with fixed rules for every point.
- **No model judges another.** The app marks the answers itself, so the same answer always gets the same points.
- **Tests that know their place.** They never use more than half of a day's allowance, and they stand back while you work.
- **Results that change the choice.** What a model showed on your computer counts more and more in the automatic choice.
- **By itself, if you like.** New free models can be tested when nothing else is going on.
- **Your own tests.** Add tests in a text file and see which free model does your kind of work best.

## For your other programs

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

## For your other AIs

- **Let them hand in jobs.** Claude Code, Codex, Gemini CLI, editors and every other AI that knows MCP can give work to this app, do something else meanwhile, and fetch the answer. So the AI you pay for leaves work to free models.
- **Everything a job has here.** One agent or a whole team, with the app's tools, a plan, and tests at the end. The other AI sees how far it is.
- **Only where you allow it.** Tick the projects for each program. Below each one stands what a job can do there. What would need your yes is refused.
- **You see it all.** Every job stands in your list with the name of the program, and you can stop it, read it and take its changes back.
- **It goes on by itself.** Nobody has to wait for a job, and one that ran out of free allowance goes on when there is some again.
- **Connected in one line.** The app shows what to copy for each program, with address and key filled in.

## In the terminal

- **Ask from anywhere.** `savonius ask "What is a rotor?"` answers in the terminal, and text from other programs can be piped in.
- **Give away a big job.** `savonius run "Add a dark theme" --project .` starts a team.
- **For scripts.** `--json` prints every event as one line.
- **Everything else too.** Connect services, list models, see what is left, make a backup and bring one back.
- **Without a window.** `savonius serve` keeps the engine running, with the same window in your browser.

## Private and careful

- **Keys in the safe of your system.** They are in the Credential Manager of Windows or in the keychain of the Mac, never in the database, the log or anything a model reads.
- **Keys go to one place only.** A key is sent to its own service over an encrypted connection, and redirects are never followed.
- **No account with us, no tracking.** The app talks to the services you connected and to the pages you allow. Once a day it asks GitHub whether there is a new version, and you can switch that off.
- **Text is never an order.** What stands in files, pages and answers of other models is marked as information and cannot change a rule.
- **Nothing loads by itself.** Pictures from the internet in an answer are shown as links, so nobody can count or follow you with them.
- **A locked door.** The window talks to the engine only on this computer, with a new address and a new secret at every start. Your other devices come in only after you have opened a door for them, and each one with a key of its own.
- **A log without your words.** It has times, models and troubles. Never a key, and your text only if you switch that on.
- **The limits are written down.** The security page says what protects you, and also what does not.

## Backups

- **Once a week, by itself.** The newest five are kept, in a folder you choose.
- **Bring one back.** The present state is saved first, so you can change your mind.
- **Move to another computer.** A backup from elsewhere brings chats, notes, projects and texts, but nothing that was allowed there.
- **Keys are never inside.** You enter them once more on the new computer.
- **All chats as text.** A zip file you can read without the app.
- **Forget on purpose.** Delete chats that were not used for a while, by hand or by itself.

## Made for your eyes and hands

- **Light and dark.** Follows your system or your choice.
- **Your colour.** Choose one of the set or your own. Light and dark each get a shade that is easy to read.
- **Text from 11 to 24.** Everything grows with it. More or less space, and less movement if you like.
- **Keyboard first.** Every page can be used without a mouse.
- **Small windows too.** The pages fit a narrow window beside your editor, and the screen of a phone.
- **Plain words.** Every message says what happened and what to do next.
- **Search the settings.** Type a word and see every setting that has to do with it.

## Yours to change

- **Every text for models.** All instructions the app gives to models can be read and rewritten in the app.
- **Roles.** Change what the twelve roles do, or add your own.
- **Groups of tools.** Decide which tools come along, and which words call them.
- **Limits.** Agents at once, tasks, requests, tokens, time, model calls and tool calls for a job.
- **Patience.** How long to wait for the first word, for a used-up minute and for a slow answer.
- **Back to the start.** Every change can be undone to the built-in version.

## On Windows and on the Mac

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

## Under the hood

- **One engine in Rust.** Window, terminal and other programs all use the same one.
- **One file for your data.** An SQLite database in one folder on your computer.
- **Crash-proof work.** Every finished step is saved before the next one starts.
- **Tested without the internet.** The tests act out used-up limits, broken lines, wrong answers, crashes and midnight.
- **Few parts, all named.** The app lists the open-source work it is built from, with every licence.
- **Free software.** Under the AGPL-3.0: read it, change it, pass it on.
