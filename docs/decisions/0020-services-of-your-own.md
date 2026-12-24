# 20. Services of your own, and APIs for your programs

2026-12-25

**Context.** People have more than the services this app knows: a model server on another PC, a gateway at work, a new service with a free part. And they have programs that want an API of their own, each with another model.

**Decision.**

- *Add your own* takes an address and, if needed, a key. The app finds the list of models and the format by itself, OpenAI's Chat Completions or Anthropic's Messages. The result is a profile file like every other, so everything else about it can still be changed.
- Only the user can know what such a service costs, so the form asks, and nothing is chosen beforehand. "It runs on my own computer" is accepted only for an address in the user's own network. "I do not know" means that strict free mode never uses it.
- For other programs there is one address, and as many keys as the user likes. A key says which model answers, in which format its lines to copy are shown, and whether it may work in a project.
- Both formats work with every key, because the address already tells them apart.

**Alternatives.** An address with a port of its own for each API would mean more doors to guard, and Windows would ask about its firewall each time.

**Consequences.** A program on the user's own computer can pass questions on to a paid service with a key of its own. The app cannot see that. The form and the documents say so.
