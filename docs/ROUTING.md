# Routing

How the app picks a model for a question. No model is asked for this, the same facts always give the same choice, and every choice can be explained: *Why this model?* beside an answer shows it.

A **route** is one model at one provider through one of your accounts. The same model at two providers is two routes.

## 1. What is the question about?

Words in the question show its kind (chat, code, reasoning, extraction, pictures, writing, review, tools, planning) and how hard it is (low, medium, high). The words are in [config/classify.toml](../config/classify.toml), and you can add your own language. Attached files, long texts and the mode count too.

## 2. Reasons against a route

A route is out if anything here is true. Each reason is kept in plain words.

- **Money.** Its price is not proven to be zero, or something could be charged. See [Providers](PROVIDERS.md#how-the-app-knows-that-something-is-free).
- **You said so.** The route, the provider or the account is switched off, or the model is on your list to leave alone.
- **Privacy.** The project is "Private" or "Not for training", and the provider does not promise that.
- **It cannot do it.** Tools, pictures, a fixed format or the length of the text.
- **Its allowance is used up**, in any of its windows, for what this request may need at most.
- **It is resting** after an error, or it has already failed at this request.
- **It is only practice**, and a real provider is connected.
- **It is on your own computer**, and you want those only when you pick them.

## 3. Points for the rest

Five parts, each from 0 to 1, times the weights of the mode:

| Mode | Ability | Allowance | Reliability | Speed | Room |
|---|---|---|---|---|---|
| Instant | 0.25 | 0.25 | 0.15 | 0.30 | 0.05 |
| Smart | 0.40 | 0.25 | 0.15 | 0.10 | 0.10 |
| Coding | 0.50 | 0.20 | 0.15 | 0.05 | 0.10 |
| Deep Work, Consensus | 0.50 | 0.20 | 0.18 | 0.02 | 0.10 |

You can change every number under Settings > Choosing models.

- **Ability** is the mark for this kind of task, divided by what the task needs: 0.62 for an easy one, 0.85 for a medium one, 1 for a hard one, and never more than 1. So for small talk a small model is as good as a large one, and allowance and speed decide.
- **Allowance** is what would be left after this request in the tightest window, less a part for a request that takes a big bite at once. Windows of a minute or less count little, because they are over soon. If a provider names no number, this part is at most 0.6.
- **Reliability** is the share of requests of the last 14 days that worked, starting from four made-up requests at 90%. Used-up allowances and your Stop button do not count against a route.
- **Speed** starts from a guess and moves to what was seen: the seconds for an answer of 500 tokens, set against ten seconds.
- **Room** is the part of the model's window that stays free. It counts double for texts above 32,000 tokens.

Then a few additions:

| | |
|---|---|
| On your list of favourites | +0.08 for the first, +0.04 for the second and so on |
| Already at work on this conversation or task | +0.06, because the provider can reuse what it has read |
| Strong but rationed model for an easy or medium task | −0.15 or −0.04 |
| Failed just now | −0.05 for each time, at most −0.20 |
| Wrote tool calls that could not be read | up to −0.40 |
| The provider trains on what it receives | −0.03 |
| Instant mode, and the model cannot stop thinking | −0.05 |
| Little room for the answer | −0.05 |

**The reserve.** When a quarter or less of a daily or longer allowance of a strong, rationed model is left, it is kept for hard tasks. It is used for others only if nothing else is free. Small work in between, such as titles and what [the Brain](GUIDE.md#the-brain) learns, gets such a model only while more than half of its allowance is left and nothing smaller is free.

**Your own computers.** Models on this PC and services that run on your own computers have no price and no allowance, but your computer does the work. *Settings > Choosing models > Models on your own computers* says when they get their turn:

| | |
|---|---|
| **When the free ones elsewhere are used up** (usual) | Only if no free model in the cloud can answer now |
| **Like all others** | They get points like every other route |
| **Before all others** | The cloud is asked only if none of them can do it |
| **Only when I pick one** | Never by themselves |

**Who does what.** Under *My PCs > Who does what* you can give a kind of work to one of your PCs, or to one model there. That comes before the table above, before points and before favourites. All others wait behind it, for when it cannot do the work: the PC is away, the text is too long for its models, or the answer failed. Two things still count more: a model that you pick for one question, and your list of models to leave alone.

**Several PCs at the same time.** A PC that is already writing an answer gets 0.15 points less, and 0.45 at most when it writes several. So agents that work at once spread over your PCs.

Loading a model takes time. So if a free one in the cloud is back within a minute, the app waits for that one, unless a model of your own is in memory already. Titles and other small helper work never load a model, unless you gave that work to a PC. How fast a model is on your computer cannot be guessed from what it does elsewhere, so its speed starts from the same careful number for all of them and then follows what is measured here.

## 4. Marks: a guess, then measurements

Each model starts with a guess from [config/priors.toml](../config/priors.toml), and the app shows it as a guess. Results of your own [benchmarks](decisions/0012-benchmarks.md) take over step by step: eight tests weigh as much as the guess. What the same model did at another provider moves the start, and what this route did itself counts most. Results older than 90 days are left out. If you set a mark yourself, it counts instead of all this.

## 5. When a route fails

Before anything of the answer was shown, the next route takes over by itself, up to four in all. After that the text is kept, and another model is asked to go on where it stopped ([decision 6](decisions/0006-changing-models-in-mid-answer.md)).

How long a route rests:

| What happened | Rest |
|---|---|
| Limit per minute reached | Until the time the provider names, or 20 seconds, doubling up to 10 minutes. "At once" counts as no time |
| Daily allowance used up | Until it comes back, or an hour if nobody knows when |
| Outage, lost connection, empty answer | 3 seconds, doubling up to 15 minutes |
| Model not found | 12 hours |
| Payment required, account not allowed | 6 hours |
| Key refused | The account is marked, and you are told |
| A charge, or an answer from another model that may cost money | Paused until you allow it again |
| Signs of a paid plan on a free account | The whole account is paused until you say what it has |

A good answer ends the rest, but not one that began after its question was sent: with several requests at a time, one can be refused while another is still being answered.

If every route is only waiting for its limit per minute, the app waits up to 75 seconds. A job of a team waits longer and goes on by itself.

## 6. Another model in the middle of a job

The next step of a job can go to another model, because the old one failed, because its allowance is used up, or because you picked another one. The newcomer gets the earlier steps in a form that it can read ([Providers](PROVIDERS.md#how-earlier-steps-are-written)). What it cannot see any more stands on a card that the app writes from its own records: the goal, the plan, what was decided and done, which files were changed, and what failed ([decision 31](decisions/0031-long-work-with-changing-models.md)). A route only takes over if all of that fits into its window.

You can pick another model while a job is at work. The app first checks that this one can be used, that the work fits, and that it can use tools and see pictures if the job needs that. If not, nothing changes and you are told why. Otherwise it takes over at the next step. A job that waits for the allowance of the old model goes on at once. In Consensus several models answer, each on its own, so there you have to stop first.

## Quotas

What is left is always worked out from a ledger, never from a counter ([decision 2](decisions/0002-sqlite-and-the-ledger.md)). Before a request, the most it can use is held in every window at once, in one transaction. Afterwards the hold is replaced by what was really used. If a provider does not say what a request used, the estimate stays booked and is marked as an estimate. The same holds when no answer came at all: it may have done the work. Only a clear refusal costs no tokens. When a provider reports less than the app has counted, its number counts, because other programs may use the same account.

A key can be connected once, because a second entry would count the same allowance twice. The app cannot see that two different keys belong to one account, so connect only one of them. If you remove an account and add it again, its count begins at zero, and the first answers show what is really left.

## Pick a model yourself

In the chat you can choose a model. Then no other is used in its place, and if it cannot be used you are told why. The rules about money hold for it too. Only if you switch *strict free mode* off under Settings > Costs may a model you picked by hand cost something. The automatic choice never does.
