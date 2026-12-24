# 4. What is known about providers is data

2026-12-23

**Context.** Free offers change every few weeks. Code should not have to.

**Decision.** One TOML file per provider in `config/providers`: address, protocol, limits with their scope, reset and source, prices with their proof and date, privacy, quirks of the protocol, promotions with an end. They are built into the program. A file with the same name in the app's data folder replaces the built-in one, and a new file adds a provider. Two adapters do all the work: Chat Completions and Gemini.

Limits carry where they come from: said by the provider's interface, published, promised for an account, assumed. "Assumed" means a careful guess on our side, and "no number" means that there is a limit nobody publishes.

**Consequences.** Every profile was read from public pages on 23 December 2026. None has been tried with a real key yet, and the app says so until a check with the user's account has worked.
