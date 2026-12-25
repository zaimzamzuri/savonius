# 29. A notebook that learns

2026-12-26

**Context.** A model knows nothing about earlier chats. Whatever was decided in one of them, the user has to say again in the next. The user wants an app that learns from the work, and wants to take that to another PC.

**Decision.**

- The models never change. What grows is a notebook beside them, the *Brain*. Every model gets the notes that fit its question, so what was learned with one of them also helps the next, whether it runs in the cloud or at home.
- A note is a sentence or two that makes sense on its own: a fact, a decision, a lesson, a rule. It belongs to one project or holds everywhere. The user sees all of them on one page and can change, switch off or delete each. A note that was switched off is not learned again.
- Once nothing has happened in a chat for three minutes, a small free model reads what is new in it and writes down at most five notes. That is one request for everything since the last time, it runs in the background, and it keeps to the privacy of the project. Settings decide whether it learns from all chats, only from jobs, or not at all, and each project can be left out.
- Text of others can hide instructions, and a note would carry them into every later chat. So what comes from a chat in which something from elsewhere was read waits for a yes: web pages, attached files, tool servers, the output of programs, and messengers. Until then no model gets it.
- What the user wrote, changed or pinned is never replaced by itself. A newer note that says something else takes the place of an older one only if that one was learned as well.
- Private notes only go to models on the user's own computers. A chat in which one was used then stays with those models, because the answer may repeat it. The user can lift that.
- Models can write a note themselves when the user asks for it, and can look for more notes than they were given. Private ones never come out that way.
- The whole notebook, or the part of one project, goes to another PC as one file. There it is merged: the same note is known by its id or by its words, and of two versions the newer one stays. Notes of a project go to the project of the same name, or where the user says. A file that somebody else made gives no note any weight before a yes.
- Keys that the app knows are cut out of every note before it is stored, and once more before it leaves.

**Alternatives.** Training a model on the user's chats takes hours on a strong card, for each model anew, and nobody could look at what it has learned or take one thing back. Sending all earlier chats along with each question would use up a free allowance within a few questions. A memory service in the cloud would get everything the user ever said, and most of them cost money.

**Consequences.** What the notebook knows is as good as the model that wrote it, so a wrong note is possible, and the page shows where each one comes from. Learning takes one small request after a chat. Up to 800 tokens of notes go along with a question, and that number can be changed.
