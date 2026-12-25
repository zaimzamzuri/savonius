# 33. Chat websites, used by hand

2026-12-25

**Context.** ChatGPT, Qwen, DeepSeek, Kimi and GLM answer people for free on their websites. Many tools drive these websites with a script, or with a cookie that was taken from the browser. The terms that could be read [forbid that](https://openai.com/policies/terms-of-use/) or do not allow it, it breaks whenever a page changes, and in the end it costs the user their account. Still, somebody who uses these websites anyway wants one conversation, and not five of them that know nothing of each other.

**Decision.**

- The app never opens, asks or reads these websites. No setting, no key and no yes changes that. A yes of the user would not help either, because the permission is not theirs to give. If a maker allows it in writing one day, that is a new decision.
- They are no routes. The router, the summaries, the helpers and the ledger of allowances do not know them, so nothing in the app can choose one by itself, not even by mistake.
- The user carries the question. The app writes the text, copies it and opens the address in the user's own browser. The answer comes back by pasting. What the user says about the model and the address is written down as their words and never checked.
- The conversation is here, and the chats there are only places where it goes on. For each of them the app knows how far it knows the conversation. If that still fits and there is room, only what is new is written. Otherwise the text is for a new chat, with the instructions, the notes and files that fit, a summary, and the last questions with their answers.
- How much a chat there holds is a careful guess with its source beside it, and the user can change it. At most 80 % of it are used, with room for the answer.
- An answer belongs behind the message it was written for and nowhere else. If something else has happened there in the meantime, it is refused. The same answer twice is there once.
- The run waits for up to 24 hours. It is not at work then, so nothing is held up and a restart does not matter. After that it is given up, and nothing is ever asked again by itself.
- Whether a question may go there is decided before anything is written: not from projects that are not *Normal*, not from a chat that has used private notes, not for a team of agents, and not from a messenger, where nobody could paste.

**Alternatives.** A browser that the app drives, also with the user's own sign-in, is what the terms forbid. An extension that reads the page would be the same with another name. Leaving these websites out would have been the simplest, but people use them, and copying by hand without help loses the context each time. A new chat for every question would be easier to write, but it wastes the room that a free account has.

**Consequences.** It takes a person for every question. The app can never say how much is left at a website. An answer from there is text: it cannot use tools, so work in a project needs a model of the app. When a website changes its address or its terms, the list has to be read and dated again.
