# 26. Chats through Telegram and Discord

2026-12-25

**Context.** Whoever is not at their PC wants to ask the app something from a phone, begin a new chat there, and find it in the app later. Nobody can reach the PC from the internet, and that should stay so. And a phone, or an account at a messenger, gets into other hands more easily than a PC.

**Decision.**

- The user makes a bot of their own at Telegram, at Discord, or at both. The app fetches what is written to it and sends the answer back. So nothing on the PC has to be reachable: no address, no open port, no server of ours in between.
- Only one account is listened to. Discord tells the app whose bot it is. Telegram does not, so the app shows a code that holds for ten minutes and five tries, and whoever sends it to the bot is its owner. Everybody else gets no answer.
- What is written there is a question like any other: the same chats, ways to ask, models, allowances and tools. At Telegram each topic is a chat of its own if the user has switched topics on for the bot. Otherwise everything belongs to one chat until `/new`.
- Each message is written down before anything is done with it, together with how far everything was read. So none gets lost when the app is closed, and none is asked twice. Where nobody can know whether it was asked, the bot says so.
- From there an agent may do less. Its questions come with two buttons, but whatever deletes something or is dangerous needs the yes in the app itself, also where the user has allowed it for good. There are no administrator rights. What cannot be shown there in full can only be answered with no.
- Projects are closed to bots until the user opens them one by one. Projects marked "Not for training" or "Private" never open.
- What a model writes is taken apart and put together again for each service. So an answer can bring no buttons, load no pictures from elsewhere, and call nobody.
- An older backup does not bring back a bot that was taken away since, or an open project that was closed.

**Alternatives.** One bot for everybody would need a server of ours that sees all messages. Having messages delivered (a webhook) needs an address on the internet. Ready libraries exist for both services, but the app needs only a few of their calls.

**Consequences.** Telegram and Discord can read what goes through them, so the page that connects a bot says that, and the bot says it too. The PC has to be on. Telegram [keeps messages for 24 hours](https://core.telegram.org/bots/api#getting-updates), and the app reads those of the last day at Discord too when it comes back. Both services only take so many messages in a time, so a preview grows in steps of seconds and not word by word.
