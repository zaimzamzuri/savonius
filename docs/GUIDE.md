# Guide

For everyone who uses the app. No programming needed.

## The first ten minutes

1. **Open the app.** The first answers come from practice rules on your computer. They are marked "practice" and only show how things work.
2. **Connect a free account.** Open *Providers*, choose one and press *Connect*. The window tells you where to make the key and asks what kind of account you have. That question matters: it is how the app knows that nothing can be charged. The one to begin with is Google AI Studio: one key, eight models, and no card. Two things to know before. Google learns from what you send there and people may read it, so nothing private goes there. And its free part is not for the EEA, Switzerland and the United Kingdom: OpenRouter and Groq are the ones to begin with there, also without a card.
3. **Press "Try it".** One tiny question shows whether the key works.
4. **Go to *Chat* and ask.** Beside the answer you see which model was chosen, why, and what is left of its allowance.

Connect as many accounts as you like, but only one per person at each service. Most of them forbid more, and the app does not help to get around that.

No account at all? Then run a model [on your own PC](#models-on-your-own-pc).

## Five ways to ask

| Mode | When |
|---|---|
| **Instant** | Quick questions. Uses the least. |
| **Smart** | The usual choice. Looks at the question and finds a model that fits. |
| **Coding** | Work in a project: reads and changes files, runs commands and tests. |
| **Deep Work** | Big jobs. A plan, several agents at once, a check at the end. Takes longer and uses more. |
| **Consensus** | Important questions. Different models answer, and you see what they agree on. |

You can also pick one model yourself. The app then uses that one or tells you why it cannot. Everything around the answer keeps to it too: helpers, teams and summaries. Only Consensus always asks several.

## Speak and listen

Click on the microphone in the message box. The first time, the app brings two small models: one writes down what you say, the other one reads answers aloud. Both run on your PC, so your voice stays here. Only the text goes to the model that answers.

1. **Say which language you speak,** if it is always the same one. Short words are then understood better.
2. **Press *Get it*.** That is 1.2 GB for English, and llama.cpp comes along if it is not here yet. You can go on working meanwhile.
3. **Click on the microphone and speak.** The words appear in the message. Change them if you like, and press Enter. Nothing is sent by itself.
4. **Listen.** While the microphone is on, answers are read aloud. Start talking to interrupt, or click on the small loudspeaker beside the microphone.

- **Any answer** can be read aloud later: the loudspeaker below it does that.
- **When it listens:** from your click until you click again, go to another page of the app, or close the window. It also listens while another window is in front.
- **Two voices for answers.** *Kokoro* speaks only English and runs on any PC. *VoxCPM2* speaks 30 languages, such as Malay, Arabic, Chinese and Spanish. It is 3.3 GB and needs a graphics card with 4 GB to spare.
- **What is left out:** code and signs. Of a long address you hear only the site, and of a long path only the name of the file.
- **With loudspeakers** the app may hear itself. It knows its own words and goes on. If it stops by mistake, use headphones.
- **Has another PC of yours the stronger card?** Then let that one listen or read aloud: *My PCs > Who does what*. Your voice goes there, encrypted, and nowhere else.
- **Everything else** is under Settings > Voice: the voice and its speed, the microphone, and whether answers are read always, only while the microphone is on, or never.

The makers of VoxCPM2 forbid using it to pass for somebody else, for fraud and for false news, and ask you to say so when a recording was made by it.

## Models on your own PC

*My PCs* runs open models on your own computer. They need no account, they have no limit, and what you write stays here.

1. **Open *My PCs*.** The app has looked at your graphics card, your RAM and your drives, and shows which models fit.
2. **Press *Get it* beside "Best for this computer".** The first time, llama.cpp comes along. That is the free program that runs the models. All of this is several gigabytes. A download that was cut off goes on where it was, also after a restart.
3. **Press *Optimize*.** The app gives the model real work and tries one setting after the other. What is clearly faster stays, and you see the numbers before and after. It takes ten minutes at most. Close games and videos first.
4. **Ask.** The model is in the list of every chat. The first question loads it, and ten minutes after the last one it gives the memory back.

What the marks mean:

| | |
|---|---|
| **Runs fast** | All of it fits on your graphics card |
| **Runs well** | The card does the heavy part, and the RAM holds the rest |
| **Runs slowly** | It runs, but so much of it is in RAM that it gets slow |
| **Without a card** | The processor does all the work |
| **Too large** | There is not enough memory for it |

**On a Mac** the graphics part of the chip works in the RAM, so there is only one memory. *Runs well* means that all of it fits where the graphics part works, and *Runs slowly* that the model is large for the chip. macOS keeps a part of the memory for itself: with 8 GB, small models run well.

**MLX, on a Mac.** Apple makes a program of its own for its chips, and many models on Hugging Face are published for it. To use them, choose *For MLX* beside the search at the bottom of *My PCs*, and get one. MLX comes along the first time. From then on such a model is one like the others.

- It needs macOS 15 or newer.
- You see at once if a model is of a kind that this MLX does not know yet.
- Models for MLX read and write texts. For pictures take the same model for llama.cpp.
- There is no *Optimize* for them, because MLX always works with the whole graphics part. How much a chat remembers goes by the memory of your Mac. What can be set is under *⋯ > Settings*.

**OpenVINO, on a PC with a chip by Intel.** Intel makes a program of its own for its processors and its graphics, and publishes models for it on Hugging Face. Choose *For OpenVINO* beside the search at the bottom of *My PCs*, and get one. OpenVINO comes along the first time. You see this only on Windows, and only with a processor or graphics by Intel.

- It takes the graphics by Intel if there are any, and the processor otherwise. If a model does not start with the graphics, the processor does it alone.
- Under *⋯ > Settings* you can leave all of the work to the processor, set how much a chat remembers, and how many answers run at the same time. There is no *Optimize*, because OpenVINO finds the rest by itself.
- The first start of a model takes longer when graphics do the work, because it is made ready for them once.

**Strata, for models that are larger than your card.** Some models are made of many experts, and only a few of them work on each word. Strata keeps those that are asked for most on the graphics card and the rest in RAM. Under *Models for Strata* on *My PCs* you see which ones fit your computer. *Get it* brings the model, and Strata with it the first time.

- It needs a graphics card: one by NVIDIA from the GTX 10 series on with a driver from 2025 or newer, one by AMD, or an Arc by Intel. Or a Mac with macOS 15.
- After the files have arrived, the model is made ready for your computer. That is part of the download and can take some minutes.
- If you change how much a chat remembers, the next question makes the model ready once more before it answers.
- There is no *Optimize* for these models, because Strata finds the best settings by itself.
- *Runs slowly* means that Strata asks for more RAM than your computer has. It then reads a part of the model from the drive for every answer.

**Betelgeuse, with a card of the RTX 30 series.** It is a copy of llama.cpp that was made for these cards and runs the same files. Install it on *My PCs*. Then every model has a new choice under *⋯ > Settings*: *Which program runs it*. *Optimize* measures with llama.cpp. If you remove Betelgeuse, llama.cpp runs everything again.

**What matters to you?** Optimize asks that first. *Balanced* is fast and remembers as much as costs no speed. *Fastest* remembers less of a long chat. *Longest memory* is for long work on code. Settings that could make answers worse are never tried.

**Several models** stay in memory together as long as they fit. When a new one needs the room, the one that was not used for longest leaves first, and never in the middle of an answer.

**When does the app take them by itself?** When no free model in the cloud can answer, so work goes on when the allowance is used up. Under Settings > Choosing models you can also compare them with the cloud, always take them first, or only use them when you pick them.

**Other models:** type a name or paste an address from Hugging Face at the bottom of the page. You see the licence, the size, and how each variant would run here, before anything is downloaded. Model files (GGUF) that you put into the folder yourself show up too, and so do folders with models for MLX on a Mac, or for OpenVINO on a PC with a chip by Intel. The folder can be on any drive.

**Do you have models already?** Under *Folder for models* choose the folder in which another program keeps them, for example LM Studio. They are used where they lie, nothing is copied, and nothing is written there until you download a model: what comes from then on goes there as well.

**Everything by hand:** ⋯ > *Settings* beside a model has every value that Optimize works with, and more. A field that you leave empty is decided at each start, from what is free at that moment.

**Ollama, LM Studio and others:** *Providers > Add your own* takes the address of any program that speaks OpenAI's or Anthropic's format, as many as you like, also on another PC. More in [Providers](PROVIDERS.md#add-a-service-of-your-own).

## Pictures, videos, music and sounds

Open models on your own computer make them. That needs no account, nothing is sent to a service, and you may use what comes out for your work too.

1. **Open *Media*** and choose what you want: *Pictures*, *Videos*, *Music*, *Sounds* or *Speech*.
2. **Press *Get it*** beside the model that is "Right for this computer". The first time, the program that runs it comes along. The button says how much all of that is.
3. **Say what you want to have,** and press the button at the bottom of the form. Of a picture you see a first look while it is being made.

What you have made stays on this page until you delete it. A click on a picture or a clip shows it large, with everything that belongs to it. Behind ⋯ you find *Use its words again* and, for a picture, *Begin a video with it*.

**Or ask for it in a chat:** "Draw a fox in the snow for the start page and put it into the folder images." Every model that can use tools has it made this way, also one in the cloud. It writes the description, your own computer makes the picture, and the picture itself is not sent to it.

| | Made by | Size | Made for a card with |
|---|---|---|---|
| **Pictures** | Z-Image-Turbo. It also writes readable words on signs | 8.8 GB, or 6.2 GB for the smaller one | 10 GB, or 4 GB |
| **Videos** | FastWan 2.2: clips of up to five seconds without sound, from words or from a picture | 10 GB | 8 GB |
| **Music** | ACE-Step 1.5: songs with singing in 20 languages, and music without | 5.8 GB | 8 GB |
| **Sounds** | MOSS-SoundEffect 2.0: up to 30 seconds, described in English or Chinese | 3.7 GB | 6 GB |
| **Speech** | The [voices](#speak-and-listen) that read answers aloud, up to 10,000 letters in one file | From 0.3 GB | None for English |

- **With a smaller card** it is slow, or it does not fit. The page says so before you download anything.
- **One thing after the other.** What you order in the meantime waits in line. You can stop each of them.
- **Your card is shared.** While something is being made, the models that answer on this computer wait. They come back when you ask them something. Models in the cloud go on answering.
- **The same again:** each piece has a number, its *seed*. On the same computer the same words, values and seed give the same result. Leave it empty, and it is another one each time.
- **Quick or fine.** The frames of a video are painted by a small model at the end. Under *More > Finish* you can choose *Fine*: the large one shows more detail, and takes many times as long.
- **Chats take the model that you use on this page.** With two for one kind of thing you choose under *More*.
- **On a Mac** the program for pictures and videos needs macOS 26 or newer. With 8 GB of memory, pictures and sounds work. Videos and music need more.

### Your own ComfyUI

Do you use [ComfyUI](https://www.comfy.org)? Then your workflows work from here too, with all of your models and LoRAs. You install, start and update ComfyUI yourself, the app only tells it what to do.

1. **Start ComfyUI** and run your workflow there once.
2. **Open *Media > Models and program*** and press *Take over a workflow* below *Your ComfyUI*. Choose what you have just made.
3. **Give it a name and tick what you want to set here,** such as the size, the steps or a LoRA. *Show at once* means that it stands in the form directly, and that chats can set it. The others are under *More*. Everything else stays as it is in the workflow.

Now it is one more model: write your words, press the button, and the result comes into the gallery. Chats take it as well, as long as it is the one *In use*.

- **It runs on another PC?** Start ComfyUI there with `--listen`, and enter its address under *Address*, such as `http://192.168.1.20:8188`. ComfyUI has no password, so do that only in a network that you trust.
- **You have a file?** *Take a file* reads what ComfyUI saves with *File > Export Workflow (API)*. The usual file of a workflow does not work.
- **Something is not known there?** Then a node is missing in ComfyUI. Install it there first.
- **Workflows with paid nodes are refused.** The app never spends money.

Do not make pictures or recordings that pass for real people or for real events. If somebody could be misled, say that a computer made it.

## Cut your videos

Write what you want, or do it by hand. Both change the same timeline, and you see it at once. Everything runs on your computer, and your own files are only read.

1. **Open *Video editor*** and press *Install it* beside FFmpeg, the free program that cuts videos. That is 65 MB on Windows and 31 MB on a Mac.
2. **Press *New video*** and choose a video. The editor opens beside a new chat.
3. **Write into the chat what should happen,** for example:
   - "Cut the silences and the ums."
   - "Make a 30-second vertical clip from the best part."
   - "Put the title Small shops at the top for the first three seconds."
   - "Add Malay and English subtitles."
4. **Watch it,** and press *Make the video*. You choose the name, the folder and the size, from 720p to 4K. No other file is written over.

**Take anything back** with the arrow or Ctrl+Z. The clock beside it lists every step, yours and those of the AI. A click on one brings the video back to how it was then.

**By hand** you have these fields below the timeline:

| | |
|---|---|
| **Cut** | Click a clip. Pull at its ends to make it shorter or longer, and pull it to another place. *Cut them* takes out pauses and ums, as short as you say |
| **Words** | *Write down what is said* makes a line for each sentence. Correct a line, and the subtitle is right. Subtitles are switched on here, in as many languages as you like |
| **Titles** | Words over the picture. Pull them to where they belong |
| **Sounds** | Music and sounds under the video, with their loudness |
| **Files** | More videos, pictures and sounds. *Look at its scenes* has a model say what can be seen in each |
| **Shape** | Wide, tall for telephones, square or portrait. For each clip you say what has to stay in view, or show it whole |

Keys: Space plays, S parts the clip at the red line, Delete takes out what is chosen, the arrows go picture by picture.

- **Words need one more download,** once: Whisper turbo with 0.9 GB, and the program for sounds. Both run on your computer. You say which language is spoken, one of 99.
- **What the model gets:** the words with their times and the list of your clips. To know what can be seen, a model that understands pictures looks at three stills of each scene. That is the kind of model your chat uses, so with one in the cloud the words and stills go there. For a video that is private, choose a model on your own computer.
- **From your project:** "Open talk.mp4 in the video editor and cut the pauses." From the page *Media*, a clip goes there with ⋯ > *Cut it in the video editor*.
- **The model does not watch every moment.** It can miss what happens between two stills. Watch the whole video before you show it to others.

## Several PCs together

Do you have more than one PC? Work at one of them, and let the others run models for it, all at the same time. This needs no account, and nothing goes through a cloud.

1. **Install the app on the other PC,** in the same way as here.
2. **Let it help.** Open *My PCs* there, choose *Help another PC*, and switch it on. If Windows or macOS asks whether the app may talk to the local network, say yes.
3. **Press *Show a code*** there. The code holds for ten minutes.
4. **Press *Add a PC*** on your main PC, also under *My PCs*. The app finds the other one by itself. Type the code, and from now on the two know each other.
5. **Choose models for it.** Click on the other PC, and you see what you know from this one: which models fit, *Get it*, *Optimize* and the settings. The work happens there, and you stay where you are.

**Who does what?** Left alone, your PCs do what one alone would do: they take over when the free models in the cloud are used up, and agents that work at the same time spread over them. Under *My PCs > Who does what* you give a kind of work to one PC, or to one model there. Then it goes there first. An example with three:

| | |
|---|---|
| **Main PC** | Splits big jobs into parts and writes the code |
| **Second PC** | Reviews it, with another model |
| **Third PC** | Makes summaries, listens and reads aloud |

- **If a PC is off,** another model does its work: on your other PCs or in the cloud. When it is on again, it is back by itself, also with a new address.
- **What a helper gets:** a question with what belongs to it, such as the parts of a file that the model has to read. It cannot reach your files, commands, keys and chats by itself, and it keeps nothing of what it was asked.
- **Nobody has to sit there.** On the helper the app starts when you sign in and goes on without its window. As long as your main PC is connected, the helper does not fall asleep. You can change all of that there.
- **One main PC for each helper.** A code for another one takes the place of the old one.
- **From another place** it works through [Tailscale](https://tailscale.com/download) on both PCs. Then type the address that Tailscale shows for the helper.
- **One model runs on one PC.** Spread over several, a large model would send much more than text through the network for every single word, and that is slow.

## Projects

A project is a folder on your computer plus some rules. Add one under *Projects* and choose what models may do there:

| | |
|---|---|
| **Look only** | Read files, change nothing |
| **Ask me first** | Every change and every command waits for your yes |
| **May change files** | Changes in the folder happen by themselves, commands still ask |
| **May work alone** | Also runs the project's own tests, checks and builds by itself |

In every mode the app asks before it deletes something, runs any other program, opens a web page or makes a commit, until you have allowed exactly that. Dangerous things, such as pushing code or touching files outside of the folder, ask every time.

On its page, choose "Not for training" or "Private" under *Who may read from here?* if the text in this folder must not go to services that learn from it or keep it. Fewer models are then available.

**Finding things by meaning.** The app reads the files of a project into a search index on your PC, so models find the right place without reading everything. Usually it goes by words. *Also find places by what they mean*, in the settings of the project, adds a small model on your PC: then a question also finds the place when it uses other words or another language. That model reads all files once, only when nothing else is going on. In a large project this can take hours, and the project's page shows how far it is.

## The live view

The button with the small window, above the messages, opens a page beside the chat: the one your agents build, or any other.

1. **Choose the project** below the message, or open a chat that has one. If an agent has started a program there, you see its page. Otherwise you see the pages in the folder, without any server.
2. **Use it** like any browser. When files change, it loads itself again.
3. **Point at something.** Press the button with the arrow, click on a part of the page, and write what should be different. *Esc* stops pointing.

- **The address** can be `localhost:3000`, a page of the project such as `about.html`, or a site on the internet. The small arrow beside it lists what there is to see in this project.
- **The size of a phone** is one click away. The page then gets a finger instead of a mouse.
- **While an agent has a page open,** you see that one and can look on. At the top you choose between its page and yours. If the view is closed, a dot on its button tells you.
- **With the keyboard:** what you type goes to the page. *F6* leaves it, *F5* loads it again, and *Alt* with an arrow goes back and forward.
- **It does not load again by itself?** Your own program may need that, or it is switched off under Settings > Tools > *Load the live view again by itself*.

It is a browser of its own that starts empty, so you are signed in nowhere. When you close the view, whatever was in it is gone. What it cannot do: sound, downloads, files that a page asks for, and the pickers for dates and colours. A date can be typed.

## The Brain

Models remember nothing from one chat to the next. The app does it for them: the page *Brain* holds short notes, and every model gets those that fit your question.

- **It learns by itself.** When a chat has been quiet for three minutes, a free model writes down what is worth knowing later: facts, decisions, lessons. Below the answer you then see *Learned 2 things*. One click shows them.
- **You can tell it.** Say "remember that prices are always shown with tax" in any chat, or press *New note* on the page.
- **Some notes wait for your OK.** They come from chats in which something from elsewhere was read, such as a web page or an attached file. Such a text can hide instructions, so no model gets the note before you have looked.
- **Every project has its own notes.** Others hold everywhere. You choose that when you change a note.
- **The pin** sends a note along with every question. **The lock** makes it private: only models on your own PCs get it, and a chat that has used it stays with them. The badge *Stays on your PCs* below the message box says so, and there you can lift it.
- **Something is wrong?** Change the note, switch it off or delete it. What you switch off is not learned again.

**Find by meaning.** Notes are found by their words. Press *Get it* on the page, and a small model (610 MB) also finds them when you say it in other words or in another language. It runs on the processor of your PC, or on another PC of yours: *My PCs > Who does what*.

**To another PC:** *Export* makes one file, and *Import* on the other PC brings it in. What is there already is not doubled, and of two versions the newer one stays. The app asks who made the file. If it was somebody else, every note waits for your OK. Keys are never in it.

How much it learns, and what waits for you, is under Settings > Brain. A single project can be left out in its own settings.

## Skills

A skill holds the instructions for one kind of work: how your release notes are written, how a report has to look, what has to be checked before something goes out. You write it down once, and every model can follow it.

1. **Open *Tools > Skills*** and press *New skill*.
2. **Say what it is for.** At first models read only this, so say when it is the right one: "Writes the release notes of a version. For every question about what is new."
3. **Write the instructions,** as you would explain it to somebody who has never done it.

- **Models use it by themselves** when it fits. In the chat you then see *Read a skill*.
- **Or you call it:** begin a message with `/` and its name, such as `/release-notes for version 1.4`. A list shows what there is while you type. That also works through Telegram and Discord, and for questions that you take to a website.
- ***Only when I call it*** keeps a skill to yourself. Models are not told about it.
- **More than instructions.** A skill is a folder. It can also hold texts to look something up in, templates, and programs that a model can run. Such a program asks you like any other command. ⋯ > *Show its folder* opens it.
- **The same skills elsewhere.** The format is the open one of [agentskills.io](https://agentskills.io), which Claude Code and other programs use too. *Bring in* takes a zip file, a folder, or the skills that Claude Code has on this computer. ⋯ > *Save as a file* gives one away.
- **Skills that came with a project** lie in its folder `.agents/skills` or `.claude/skills`. Models use one only after you have looked at it on the page of the project and said yes. If anything in it changes, you are asked again.

Bring in only skills from people you trust. Before one comes in, you see what it says, which programs it brings, and whether there are signs in it that nobody can see.

## Long jobs

- **The plan.** An agent that works on something longer writes a plan. You see it above the message box, with the step it is at. Click on it to see all of it.
- **Another model in the middle.** Pick one below the message at any time. It takes over at the next step and knows the goal, the decisions, what is done and what comes next. If it has too little room or lacks a tool, the app tells you, and everything stays as it is.
- **The ring beside the microphone** shows how full the memory of the model is. When it gets full, the oldest part goes along as a summary. Nothing is deleted, and the model can look up what is not in front of it any more.
- **Take one change back:** open the step in the chat, or the job under *Agent runs*, and press *Take this change back*. *Bring it back* does the opposite.
- **Go back to before a step or a question.** Open the step and choose *Go back to before this step*, or press the clock beside your question. You see what happens to each file before anything happens, and choose whether the files, the chat or both go back. The whole chat as it was goes to the archive.
- **Changes by somebody else** are left alone: if you have worked on a file yourself since then, the app says so and asks. It also tells you what cannot be taken back, such as something that was sent.
- **Asking again.** When you change a question, or let another model answer it, the files that the first answer has changed go back first. Otherwise the work would be done twice.

## Deep Work

Describe the goal as you would to a colleague, and what "done" means. The agents work in a copy of your project, so your files stay as they are until the work is finished and checked. Then you get one question with all changes in view. If you say no, the result is kept for a week, and you can look at it again.

In a project set to "May change files" or "May work alone" the finished work goes in without that question, unless files would be deleted or you changed the same files in the meantime. One click takes all of it back.

To see the plan before any work starts, switch on *Show me the plan first* under Settings > Agents.

## Planned jobs

Some work comes again and again: a summary every morning, a look at your project after every change, a long job as soon as there is an allowance for it. Plan it once under *Agent runs > Planned*, and it starts by itself.

1. **Say what should be done,** so that it can be done without you. Nobody may be there to ask.
2. **Choose when:** at set times, once a month, again and again, only once, when files change, or when a free allowance is back. Below that you see the next starts.
3. **Choose how, where and with what:** Instant to Deep Work, a project, and a model if you do not want to leave that to the app.

- **Your PC has to be on and awake, with the app open.** The page has two buttons for that: *Keep going in the background* when you close the window, and *Start when I sign in*. A start that was missed is made up for once, as soon as the app is back. Each job has a switch for that under *More*.
- **It may only look,** as long as you leave that switch on. Its answer then says what it would change. If you switch it off, the rules of the project count as always, and a question waits until you are back. Administrator rights are never part of it.
- **It never costs money,** whatever you have allowed elsewhere. If nothing is left of your free allowances, it waits for them.
- **The answers** are in a new chat each time, with the day in its name. The chat before it goes to the archive, unless you have pinned it or asked something there.
- **When files change:** the job starts once nothing has moved for half a minute, or as long as you say, and gets the names of the files. What planned jobs change themselves does not count. Neither do files that `.gitignore` leaves out, downloads that are not finished, and the mark that Word puts beside an open document.
- **A program that it leaves running** ends together with the job.
- **It did not start?** The line below the job says why. *All its runs* shows everything it has done so far.

## When the allowance is used up

The *Usage* page shows what is left of each account and when it comes back. If no free model is left, a job waits and goes on by itself. You can close the window meanwhile: the app offers to stay beside the clock. If you do not want to wait, pick another model below the message, and the job goes on with that one.

To get more out of what you have: use Instant for small things, start a new chat for a new topic (long chats are sent along again with every question), and connect a second or third service. A model [on your own PC](#models-on-your-own-pc) has no limit at all.

## Questions that you take to a website

ChatGPT, Qwen, DeepSeek, Kimi and GLM have websites that are free for people and closed to programs. So the app never opens, asks or reads them by itself, and no setting changes that. It does the work around it:

1. Choose the website as the model of a chat. It stands under *By hand, on a website*. Then ask as usual.
2. The app writes a text with everything that matters for this question. *Copy and open ChatGPT* copies it and opens the website in your own browser.
3. Paste it there and send it. The text of small files goes along. Pictures and other files you attach there yourself, and the app names them.
4. Copy the answer, come back, paste it and press *Use this answer*. The conversation goes on here, with the same website or with any other model.

A question waits for you for 24 hours, also when the app was closed in between. The page *By hand* shows all that wait. *Let a model answer* gives a question to a free model instead.

**One conversation, many chats there.** While a chat there has room, the app writes only what is new. When it is nearly full, or when you changed something here that it still remembers, the next text is for a new chat and brings along your instructions, a summary and the last questions with their answers. Tell the app the address of the chat there once, and the next time it opens the right one.

**What it cannot do.** A new chat never lifts a limit of a website, and the app cannot see how much you may still ask there. The answers come as text: they cannot use the app's tools or change your files. *Deep Work* and *Consensus* do not go there. *By hand* also says what each website does with your words. Projects that are not *Normal* and chats with private notes never go there.

## Which model is good at what?

The marks on the *Models* page start as a careful guess. Under *Benchmarks* the app can measure: a first look takes a few requests for each model. It never uses more than half of a daily allowance for this, and it stands back while you work. If you know better, move the mark yourself.

## On the go

Use the app when you are not at your PC, in one of two ways: write to it through Telegram or Discord, or open the whole app on your phone. The page *On the go* sets up both.

Your PC has to be on and awake, with the app open. When you close its window, the app can go on beside the clock: Settings > General. A PC that nobody touches falls asleep. *Keep this computer awake* on the page *On the go* prevents that.

### Telegram

1. **Make a bot.** Open [BotFather](https://t.me/BotFather) in Telegram, send it `/newbot`, and give the bot a name. BotFather answers with a token.
2. **Connect it.** Copy the token into *On the go* and press *Connect*.
3. **Tell the bot who you are.** Read the picture in the app with your phone, or press *Open Telegram*, and then *Start*. From then on it answers nobody but you.
4. **Write to it.** Your first message starts a chat.

If you switch on topics for your bot in BotFather, each chat gets a topic of its own.

### Discord

1. **Make an application** on [Discord's page for developers](https://discord.com/developers/applications). On its page *Bot*, make a token and copy it. Switch off *Public Bot* there, so that nobody else can add it.
2. **Connect it.** Paste the token into *On the go* and press *Connect*. The app learns from Discord whose bot it is.
3. **Add it to a server of yours,** even an empty one, because at Discord a bot can only write to people who share a server with it. *Add it* opens the right page. Then press *Try again*, and the bot writes to you.
4. **Write to it** in that direct message.

### What you can write there

| | |
|---|---|
| Anything | A question to the chat you are in. Pictures and files can come along |
| `/new` | Starts a new chat. The question can follow at once: `/new What tea goes with cheese?` |
| `/stop` | Stops the answer |
| `/chats` | Your chats there. Choose one and go on with it |
| `/mode` | Instant, Smart, Coding, Deep Work or Consensus |
| `/project` | The folder this chat works in |
| `/` and the name of a skill | Uses this [skill](#skills) for the question: `/release-notes for version 1.4` |
| `/help` | All of this |

- **The same chats are in the app.** You can begin on your phone and go on at your PC, and the other way round.
- **Projects** are closed to bots at first. Under *Chats through a bot* you open the ones a bot may work in. Parts of their files can then pass through the messenger.
- **When an agent asks you something,** it comes with two buttons. Deleting and other risky things need your yes in the app itself.
- **What you write while your PC is off** is answered when the app is open again, if that is within a day.
- **Telegram and Discord can read these chats.** For something private, open the whole app instead.

### The whole app

1. **Install [Tailscale](https://tailscale.com/download)** on this PC and on your phone, and sign in to the same account on both. It connects your devices with each other, wherever they are, and nobody else. It is free for personal use.
2. **Switch on *Open the app for my other devices*.** If something is missing, the app says what, with a link. The first time, Tailscale wants you to allow certificates on a page of its own.
3. **Press *Let a device in*,** and read the picture with the camera of your phone. On another computer, open the address and type the code.
4. **Press *Sign in*.** That was it. The same address opens the app from now on, so keep it as a bookmark.

- **What works there:** everything you do at your PC. Only a few things stay at the PC itself: opening folders on its screen, letting one more device in, and closing this door. If a command needs administrator rights, Windows asks on the screen of the PC.
- **A phone lost?** Shut it out under *On the go*. It is cut off at once, and needs a new code to come in again.
- **The name of your PC** in your Tailscale network becomes public, because certificates are listed in public. Nothing else does. You can change the name in Tailscale before you switch this on.

## More tools

*Tools* lists everything models can use on your computer, and lets you switch any of it off. Under *Tool servers* you can add programs that speak the Model Context Protocol (MCP). Paste the settings from their manual. The app shows exactly what would run and waits for your yes.

**Web search** needs one of two things under Settings > Tools: a free key from [Tavily](https://app.tavily.com), or the address of a SearXNG server of your own. Tavily gives 1,000 searches a month without a card. When they are used up, searching stops until the next month. Reading single web pages works without either.

### A browser for agents

Models can also open a page in Edge or Chrome, click, fill in forms and take pictures, for example to try out a shop you are building: "Open localhost:3000, order twelve boats and check the price." You see every step in the chat, and the picture too.

- They get an empty browser of their own that is deleted afterwards. It is never yours, so they are signed in nowhere.
- A new site asks you first. Whatever could send or change something there asks every time: a button, the Enter key, a password, or a link such as "log out".
- Sites listed under Settings > Tools > *Web pages without asking* do not ask. For a program on your own computer, put its address there, such as `localhost:3000`. Pages from the internet still cannot reach it.

### Administrator rights

This is only there on Windows, which allows some things only to an administrator, such as services, the firewall, or installing a program for everybody. In a chat with a project, an agent can ask you for that:

1. **Read the command.** The question shows all of it, and also what stands in a file of your project that it would run.
2. **Click *Allow, then Windows asks*,** and say yes in the box that Windows opens.
3. **The rights are now on for this chat.** A line above the text field says so. Every further command asks you again, but only in the app.
4. **Click *Switch off*** when the work is done. They also end after an hour without use, and when the app closes.

With the shield above the messages you can switch them on yourself beforehand. If agents should not even ask, switch off Settings > Tools > *Agents may ask for administrator rights*.

## On a Mac

The app needs a chip by Apple (M1 or newer) and macOS 15 or newer. Open the Terminal and enter this line:

```
curl -fsSL https://zaimzamzuri.my/savonius/mac | sh
```

It puts the app into Applications and opens it. The same line brings a new version, but inside the app one click does that too.

- **Take the line, not the zip file.** The app has no paid signature by Apple, and macOS blocks such an app when a browser has loaded it. If you did that anyway: open it once, then press *Open Anyway* under System Settings > Privacy & Security.
- **Your keys** lie in the keychain. After an update with the line macOS asks for the password of your Mac once, so that the new version may read them. Choose *Always Allow*. After an update inside the app it does not ask.
- **When macOS asks** whether the app may find devices in your local network, say yes if you want to use several computers together. For a folder in Documents, on the Desktop or in Downloads it asks as well.
- **Closing the window** ends the app when nothing is at work, unless you have told it to go on. Then its icon stays in the menu bar.
- **What is not there:** administrator rights for a chat.

## Backups

The app makes a copy of everything once a week and keeps the last five. *Back up now* and *Bring back* are under Settings > Data. Bringing one back restarts the app and keeps the present state as a backup first.

- Keys are never in a backup. On a new computer the app asks for them once more.
- A backup from another computer brings your chats, notes, projects and texts along. What you had allowed there you allow here once more: projects wait until you choose their folder and then ask before they change files, skills are switched off, tool servers wait for your yes, and providers that do not come with the app are switched off. Afterwards the app shows a list of it.
- Take only a backup file from somebody you trust. Its texts tell models how to behave.
- A backup has no password. Whoever has the file can read your chats.
- Put the folder on another drive if you want to be safe when this one breaks.

*All chats as text* saves a zip file that you can read without the app.

## Use it from other programs

Settings > Other programs opens an address on your computer that works like OpenAI's and like Anthropic's. Make an API there for each program, as many as you like. Each has its own key, its own format and its own model: one that always answers, or whichever the app or the program picks. The app shows the lines to copy into the other program.

A program can go on from an earlier answer, and when it loses its connection it can ask again without anything being done twice. If you allow it, it can also hand you a question for [a website](#questions-that-you-take-to-a-website). How all of this works, and what to enter in DeepSeek Harness, is in [API.md](API.md).

### Let another AI hand in jobs

If you use Claude Code, Codex, Gemini CLI or an editor with an AI in it, that AI can give work to this app: "Let Savonius write the tests for this file, and go on meanwhile." The job is done here by free models or your own, and the other AI fetches the answer.

Make a new API and choose *MCP*. Tick the projects it may work in, and copy the lines for your program. Below each project stands what a job can do there. Nobody is there to say yes, so a project that asks first can only be looked at.

You find the jobs under *Agent runs*, each with the name of the program. More in [API.md](API.md#jobs-over-mcp).

## New versions

Once a day the app looks whether there is a new version. A line at the top says so, and *What is new* shows what changed. *Install and restart* brings it here, checks who made it, waits until nothing is at work, and opens the app again. Your chats, keys and settings stay. If you do not want the app to look by itself, switch that off under Settings > General. *Look now* is under Settings > About.

## When something does not work

| What you see | What to do |
|---|---|
| Windows warns about the installer | It is not signed yet. Choose "More info", then "Run anyway". |
| macOS does not open the app | It was loaded with a browser. Use the [line for the Mac](#on-a-mac), or press *Open Anyway* under System Settings > Privacy & Security. |
| macOS asks for a password because of the keys | That is once after an update with the line. Enter the one of your Mac and choose *Always Allow*. |
| "No provider is connected yet" | Connect an account under *Providers*. |
| "None of your providers has a free model right now" | Prices have changed there, or its free models are gone. *Models* says why for each of them. Connect another service. |
| "Every free model that fits is busy or used up" | Wait until the time it names, or connect another service. |
| A model is "paused" after a charge | The service reported a price. Look at your account there. The app does not use this model again until you allow it. |
| "There is not enough free memory" for a model on this computer | Close other programs, take another model out, or choose a smaller one. ⋯ > *Load it anyway* tries it in spite of that. |
| "Getting … ready did not work" in the video editor | The message says why. Often the file is damaged, or it is no longer where it was |
| A picture, a clip or a sound does not get made | The message says why. If there was not enough memory, take a smaller size or a shorter time, or close a game or a video |
| A model on this computer does not start | The message has llama.cpp's own reason. Often it is an old graphics driver: bring it up to date, or take another build under llama.cpp > ⋯. |
| A model on this computer is slow | Press *Optimize* with games and videos closed. If it stays slow, take one that says "Runs fast" or "Runs well". |
| Your main PC does not find the other one | Is *Help another PC* switched on there, and are both in the same network? On Windows, open *If it cannot be reached* there and press *Let my network through*. On a Mac, switch the app on under System Settings > Privacy & Security > Local Network. Networks for guests often keep devices apart: use the usual one, or a cable. |
| A helper "is away" | It is off or asleep, or the app is not open there. It comes back by itself. A closed lid and *Sleep* in the start menu count more than its wish to stay awake. |
| A chat only offers models on your own PCs | A private note was used in it. *Stays on your PCs* below the message box lets the others in again, after a question. |
| It remembers something wrong | Change or delete the note on the page *Brain*. |
| A step cannot be taken back | The file was changed again since then. *Go back to before this step* shows you what would happen to it. |
| A planned job did not start | The line below it says why. Often the app was closed or the PC asleep. *Agent runs > Planned* offers both switches that help. |
| A model does not use a skill | Is it switched on under *Tools > Skills*? One that came with a project waits for your yes on the page of the project. If it is on, say more clearly in *What is it for?* when it is the right one, or begin your message with `/` and its name. |
| A key is refused | Make a new one at the service and enter it under *Providers* > ⋯ > *Change*. |
| A website says that you have reached its limit | Wait as long as it says, or press *Let a model answer*. A new chat there does not help. |
| "Something else has happened in this conversation" when you paste an answer | You asked something new in this chat before the answer came. Ask the question again, and paste the answer there. |
| "The microphone may not be used" | On Windows: Settings > Privacy & security > Microphone, "Let desktop apps access your microphone" has to be on. On a Mac: System Settings > Privacy & Security > Microphone. |
| No words appear while you speak | Look at the ring around the microphone: it grows when it hears you. If it does not, choose another one under Settings > Voice. |
| Words are written down in the wrong language | Set your language under Settings > Voice. *Qwen3-ASR 1.7B* there makes fewer mistakes than the small one, but needs twice the memory. |
| "Nothing answers at localhost:3000" in the live view | The program behind the page is not running. Ask the agent to start it. The page comes by itself once it answers. |
| "Windows keeps this program from writing here" | Windows' Controlled folder access protects Documents, Pictures and so on. Allow the app under Windows Security > Virus & threat protection > Ransomware protection, or use a project in another folder. |
| The bot does not answer | Is your PC on, with the app open, and is *Keep this computer awake* switched on? The page *On the go* shows whether the bot works, and what is wrong if it does not. |
| "Another program reads the messages of this bot" | The same bot is connected in the app on another PC. Close it there, or make a bot of its own for this PC. |
| Your phone cannot open the address | Tailscale has to be switched on there too. The first time, the certificate can take a minute. |
| The app says its data is damaged | Say yes to the backup it offers. The damaged files are kept. |
| Something else | Settings > About shows the log. It has no keys in it, and your words only if you switched that on. |

*Providers* > ⋯ > *Full check* asks an account up to four small questions and tells you what works there: answers, tools, fixed formats.

## Remove the app

On Windows, uninstall it like any other app. Chats, settings and keys stay for the next time, unless you tick the box that deletes them.

On a Mac, enter this in the Terminal:

```
curl -fsSL https://zaimzamzuri.my/savonius/mac | sh -s -- --remove
```

It also takes away what a drag into the Trash would leave: the start when you sign in and the command line. Your chats and keys stay. Add `--with-keys` to remove the keys too. The chats are in `~/Library/my.zaimzamzuri.savonius`.
