# 34. What other programs can rely on

2026-12-25

**Context.** Editors and agents use the app through the formats of OpenAI and Anthropic. They are written against the real services, so they take for granted what those do: that an error has a certain name, that a field either works or is refused, and that asking again after a lost connection is harmless. Several of them, such as [DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness), prefer OpenAI's newer format, [Responses](https://platform.openai.com/docs/api-reference/responses).

**Decision.**

- **Nothing is left out in silence.** A field that no model here can serve is refused by name. A field that has no effect is listed in the header `X-Ignored-Fields`. A field nobody knows is listed too.
- **An error says whether to ask again.** Names and statuses are those the official libraries know, `Retry-After` comes where a time is known, and `X-Should-Retry: false` where asking again is of no use. When a conversation is too long, the words are also those that programs look for.
- **An answer that broke off is never told as a whole one.** After the first visible word no other model takes over, and the last event says how it ended.
- **Two ways to go on.** With Responses an answer never changes, and the next one names it. So a conversation can go on from any point, and in more than one way. With the older formats a conversation has a name in a header and a number that grows. A request that takes it to be elsewhere gets a conflict and not a mixed-up conversation.
- **The app does not shorten a program's conversation.** The program does not see what was left out, and many shorten it themselves once the error tells them.
- **Doing things once.** A request with an `Idempotency-Key` is found again by its key, its name, and a hash of everything in it. While the first is at work, others join it. A plain answer is held in memory for a day and at most 32 MB, because writing it down would keep texts that the program did not ask to keep. Work of the app itself is noted as soon as it is begun, and it is never begun again for the same request, not even after a restart. A failure of a plain question is forgotten, because trying again is what the name is for.
- **What is kept belongs to one key and one project.** It is on this computer, up to 100 MB for each key, and goes when nobody has used it for as long as details of jobs are kept.
- **Websites stay with the user.** `web/chatgpt` as the model gets a clear refusal, unless the request can wait in the background and the user has allowed it for this key. Then it becomes a question [by hand](0033-websites-by-hand.md).

**Alternatives.** Telling conversations apart by the key, the model or the first words would guess wrong sooner or later, and then two of them get mixed. Keeping every plain answer on the disk would make repeats work after a restart too, but against what a program expects of the older formats. Shortening long conversations here would hide a loss.

**Consequences.** Programs that sent fields without effect may see an error where there was none before. An answer that a program loses while the app is closed is only there again if it was kept. Between beginning work and noting it lies a moment: if the app ends exactly there, the work stands in the list as interrupted, and the same request begins it anew.
