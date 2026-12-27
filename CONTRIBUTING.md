# Helping

## Without writing code

The most useful thing right now: **connect a service with your own account and tell us what the app says.** The connections were written from the public documents of the services, and nobody has tried them with real accounts yet.

1. Connect the service in the app (*Providers*).
2. Press *Full check* in its menu, or run `savonius try` in a terminal. That is at most four small questions, on free models only.
3. [Tell us](https://github.com/zaimzamzuri/savonius/issues/new/choose) what worked and what did not.

**Never post a key**, and look over what you paste: a log can hold parts of your texts.

A free offer has changed? That is worth a report too. What the app knows about a service is one file in [config/providers](config/providers), so you can also change it there and send it.

Found a hole in the safety? Please [report it in private](https://github.com/zaimzamzuri/savonius/security/advisories/new).

## With code

- How to build and test it, and the rules that never bend, are in [CLAUDE.md](CLAUDE.md). People can read it as well as programs.
- How it is put together: [Architecture](docs/ARCHITECTURE.md). Why it is so: [Decisions](docs/decisions/README.md).
- One topic for each change, and a test for each fault you fix.
- What changes for users goes into the documents in the same change.
- Few new dependencies. Their licences have to fit the AGPL-3.0, and `node scripts/notices.mjs` writes them into the list in the app.
- Sign your commits off (`git commit -s`). With that you say that you may give us this code ([DCO](https://developercertificate.org)). There is nothing else to sign, and the code stays yours.

For something large, please open an issue first, so that nobody works for nothing.
