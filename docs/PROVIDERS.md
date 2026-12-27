# Providers

What each service gives away for free, what it wants for it, and how the app makes sure that nothing is charged.

**Read on 23 December 2026 from the providers' public pages, Google's on 27 December.** Free offers change every few weeks, so look again before you pay for anything. **None of the eleven has been tried with a real account yet.** The adapters are finished and tested against stand-ins that speak the same protocol. They are "implemented, awaiting credentials" until a check with your own key has worked.

## Which ones to connect

| Provider | Free part | What it wants | Your text | Our advice |
|---|---|---|---|---|
| **Google AI Studio** | 6 Gemini models with a context of a million tokens: 20 requests a day for each of the four strong ones, 500 for each of the two light ones. Gemma 4 in two sizes, 14,400 a day each | A project without billing. Not for the EEA, Switzerland and the United Kingdom | **Used to improve Google's products, people may read it** | Start here, with nothing private |
| **OpenRouter** | About a dozen `:free` models, 20 requests a minute, 50 a day | An account | Depends on the model, some keep it or learn from it | Good as the second one. The first one in the EEA, Switzerland and the United Kingdom |
| **Groq** | 3 models, for each one 10 requests a minute, 100 a day, 8,000 tokens a minute, 200,000 a day | An account on the Free plan, no payment method | Not used for training, logs up to 30 days against abuse | Good as the next one. It does not learn from your text |
| **Kenari** | 9 open models, 5 requests a minute, 50 a day | An account | It says it does not store it. It does not say who runs a model | Good. The only small deposit worth it, see below |
| **Inferaft** | DeepSeek V4.1 Flash, 5 million tokens a day, 2 million in 5 hours, **until 30 March 2027** | Google sign-in, no credits on the account | It says it does not store it, and says nothing about training | Good while it lasts. A young service |
| **dl.new** | DeepSeek V4.1 Flash, 641,000 counted tokens a week | A GitHub account that is some months old | It says it does not store it | Fine. It may refuse apps like this one |
| **Experiential Labs** | GPT-6 Luna and DeepSeek V4.1 Flash, 1 million tokens a day together | A card check with $1 | **Kept, used for training and sold** without names. Cannot be switched off | Only for text that anybody may read |
| **NVIDIA NIM** | Many open models | An account without a payment method | May be used to improve NVIDIA's models | For trying out and research only. Off until you say that this is your use |
| **NovAI** | 3 small GLM models, 10 calls a day | An account | May be recorded, goes to companies in China | Hardly worth it |
| **AIHubMix** | About 40 models, but only 10 calls in total | An account, personal use only | The makers of some models may learn from it | To look around |
| **LLM Gateway** | **Nothing at the moment**: 0 of 408 models are free | | The gateway does not learn from it | Not now |

Use one account per person at each service. Several of them forbid more, and the app does not help to get around that.

## Is a deposit worth it?

The app never buys anything and never asks you to. If you want to pay something once to get more for free:

| Provider | What you pay | What you get | Our advice |
|---|---|---|---|
| **Kenari** | Rp10,000 in total, about US$0.60 | 1,000 requests a day instead of 50 | **Worth it**, after a few days with the free 50. Pay only the least: there are no refunds, and no company is named. Whether its QR code takes a Malaysian app is not verified; crypto from US$1 is documented |
| **OpenRouter** | $10 of credits and a fee of 5.5% (at least $0.80) | 1,000 requests a day instead of 50 | Worth it only if you use the 50 up day after day. Unused credits may expire after a year |
| **Experiential Labs** | $1 card check | The free part at all | Only if you accept what happens to your text. The pages disagree on whether the dollar comes back |
| **AIHubMix** | From US$1 counts, but the smallest purchase in its documentation is **US$15** | 100 requests a day | No |
| **LLM Gateway** | At least $10 and 5% | More of a list that is empty | No |
| **NovAI** | $1 or $5, its pages disagree | No daily limit | No. Nobody is named who would owe you the money |
| **Inferaft** | | Nothing more for free, and the account could then be charged | No |
| **dl.new, Groq, Google, NVIDIA** | | Nothing to unlock. With billing switched on, Groq and Google charge from the first token | No |

If an account has money on it, tell the app. It then uses only what stops by itself when the free part is used up.

## How the app knows that something is free

A model may run only when every one of these holds. The router checks it, and the gateway checks it again right before a request leaves, also for a model that was picked by hand.

1. **The price is zero.** Either the provider's own list says so for this exact model, not more than 48 hours ago. Or the documentation names it as free, read not more than 45 days ago. For a service you added yourself your word counts, see [below](#add-a-service-of-your-own). A model on your own computer costs nothing.
2. **Nothing can be charged afterwards.** The provider answers with an error when the free part is used up, or you have confirmed that the setting for paid use is off.
3. **The offer still runs.** A promotion needs an end date that has not passed.
4. **Its use is allowed.** Trials and research access are off until you allow them.
5. **Nothing extra is billed.** The app never asks for a provider's own web search or other paid extras.

For an account without any money or card the last word is simpler: it cannot be charged, whatever a price list says. A known price above zero is refused even then.

And afterwards every answer is looked at, also a failed one:

- **It reports a cost, or carries a header that only paid requests have.** The model is paused at once, and you are told.
- **Another model answered**, on an account that may have money, and that model is not known to be free there. The model you asked for is paused. Once you allow it again, the same other name raises no alarm any more.
- **It shows the limits of a paid plan** although you said it is a free one. Then nothing of the whole account is used until you have said again what it has (*Providers > Change*).

If you never said whether there is money on an account, and it matters at this provider, the app takes it that there is.

What each provider can prove:

| | Where the proof comes from |
|---|---|
| OpenRouter, Kenari, dl.new, NovAI, LLM Gateway, AIHubMix | Its own model list, read again every six hours |
| Experiential Labs | Your account there, which lists the models that are free for you |
| Groq, Google, NVIDIA, Inferaft | The documentation, and your word that the account has no billing. Their lists show no prices |

## Good to know about each one

**Google AI Studio.** The *Projects* page there must show *Free* in the column *Billing Tier*. Google shows the limits only [after signing in](https://aistudio.google.com/rate-limit). These are the ones of a free project on 27 December 2026, for each model by itself. Yours may differ. Then change them in the app with *⋯ > Edit the profile*:

| | Requests a minute | Tokens a minute that you send | Requests a day |
|---|---|---|---|
| Gemini Helium, Gemini 4 Hydrogen, Gemini 3.8 Flash, Gemini 3.6 Flash | 5 | 250,000 | 20 |
| Gemini 3.5 Flash-Lite, Gemini 3.1 Flash-Lite | 15 | 250,000 | 500 |
| Gemma 4 31B, Gemma 4 26B | 30 | 16,000 | 14,400 |

A day ends at midnight in California. The limits belong to the project, so a second key brings nothing more. 16,000 tokens a minute are about 10,000 words, so long chats and large files do not go to Gemma 4. It has no paid price at Google, and [Google's page about it](https://gemma.ai/deployment/gemini-api/) says that it can use tools. Pictures, videos and music are not free there.

For apps that are offered to people in the EEA, Switzerland or the United Kingdom, Google's terms allow only the paid service. They ask for an age of 18 or more, and say that the service is for professional or business purposes and not for consumer use. Some accounts are asked to [confirm themselves with a phone](https://aistudio.google.com/docs/verification) before the free part works.
[Prices](https://aistudio.google.com/docs/pricing) · [limits](https://aistudio.google.com/docs/rate-limits) · [terms](https://aistudio.google.com/docs/terms)

**OpenRouter.** Make a key only for this app. Leave *Auto Recharge*, default plugins and your own provider keys (BYOK) switched off in the account. A negative balance blocks the free models too. Failed requests count against the 50. The free model `z-ai/glm-5.3:free` is marked to end on 7 January 2027.
[Limits](https://openrouter.ai/docs/api/reference/limits) · [free models](https://openrouter.ai/docs/guides/routing/model-variants/free) · [who sees your text](https://openrouter.ai/docs/guides/privacy/provider-logging)

**Groq.** The terms say the service is "not for consumer use". 8,000 tokens a minute means that one long question can use up a minute.
[Limits](https://console.groq.com/docs/rate-limits) · [your data](https://console.groq.com/docs/your-data) · [agreement](https://console.groq.com/docs/legal/services-agreement)

**Kenari.** Limit the key to free models and leave its paid abilities off. The list of free models changes often.
[Free models](https://kenari.id/en/docs/free-models.md) · [limits](https://kenari.id/en/docs/rate-limits.md) · [billing](https://kenari.id/en/docs/billing.md)

**Inferaft.** Its web address is from September 2026. Its own page showed that 65% of the requests of the last 30 days were completed, without saying what that means.
[Prices and limits](https://inferaft.com/pricing) · [terms](https://inferaft.com/terms)

**dl.new.** A token that the service has seen before (cached) counts for 2%. That is why its page speaks of 10 million tokens a week. It turns away programs that pool several accounts; this app uses one, but they may still refuse it.
[Free plan](https://dl.new/free) · [terms](https://dl.new/terms)

**Experiential Labs.** Keep *Keep going on credits* off. In December 2026 a user with a checked card reported being refused on every free model.
[Prices](https://www.experientiallabs.ai/pricing) · [free models](https://docs.experientiallabs.ai/kb/free-models) · [privacy](https://www.experientiallabs.ai/privacy)

**NVIDIA NIM.** The trial terms allow testing and evaluation, not daily work, and nothing confidential. No page gives a limit, so the app starts with a careful guess of 20 requests a minute.
[Product page](https://docs.api.nvidia.com/nim/docs/product)

**AIHubMix.** Give the key no fallback models: with them, a used-up free model is answered by a paid one. Do not set its spending cap to 0, because 0 means "no limit" there.
[Free models](https://aihubmix.com/models/free) · [billing](https://docs.aihubmix.com/en/console/billing.md)

**NovAI.** [Free page](https://aiapi-pro.com/free/index.html). **LLM Gateway.** [Limits](https://docs.llmgateway.io/resources/rate-limits). As soon as it has free models again, the app uses them by itself.

## Check it with your own key

- *Providers > Connect* reads the account and its model list. That asks no model. Some providers show the list to everybody, so there only an answer proves that the key works. The account says "the key was not tried yet" until then.
- *Try it* sends one tiny question.
- *Full check* (or `savonius try` in a terminal) sends up to four: an answer in pieces, a tool there and back, and a fixed format. It uses free models only and tells you what works.

## Add a service of your own

*Providers > Add your own* takes an address and, if the service wants one, a key. It works with everything that speaks OpenAI's Chat Completions format or Anthropic's Messages format: a program on this computer, another computer in your network, or a service on the internet. Add as many as you like. The app reads the list of models and finds out the format by itself, and that asks no model.

Nobody but you can know what such a service costs, so the form asks for it:

| Your answer | What the app does |
|---|---|
| **It runs on my own computer** | Always allowed, also in strict free mode. Only an address in your own network can be that |
| **It is free** | The app takes your word for it. A price above zero in the service's own list counts more |
| **It costs money, or I do not know** | The models are listed, and strict free mode never uses them |

**If this app runs on the other computer too,** [pair the two](GUIDE.md#several-pcs-together) instead. Then the line is encrypted, no port of a model stands open, and you look after the models there from here.

**A program on your own computer can pass your questions on to a paid service**, with a key of its own. The app cannot see that. In that case choose the third answer.

Services seldom say how long a conversation may be or whether a model can use tools. Where they do not, the app takes 32,768 tokens and models that can. *More* in the form changes both, and it takes the names of the models where there is no list of them.

A key is kept in the Windows Credential Manager, or in the keychain of a Mac, and only goes to the address it was given for. If you change the address to another computer, the form asks for the key again.

## How earlier steps are written

Models read a conversation through a template of their own. Some refuse all of it when a step does not look the way they expect, or leave a part out without a word. A job can go from one model to the next, so the app writes the earlier steps anew for each:

| Models | What the app does |
|---|---|
| Mistral and its relatives | The names of tool calls get nine letters or digits, and after a result the model speaks before you do |
| Kimi | Tool calls are numbered through the whole conversation |
| Llama 3, gpt-oss, GigaChat | One tool call in each message. They refuse more, or see only the first |
| All | Two messages of the same side in a row become one, and all instructions stand at the start |

If a server still refuses the steps, it gets them in another form: with an empty thought beside each if it misses those, and at last in plain words. A profile needs no setting for that.

## Change a profile or add a provider

What the app knows about a provider is one text file in [config/providers](../config/providers). *Providers > ⋯ > Edit the profile* opens it. Your version is kept in the data folder and replaces the built-in one. A service that you added with its address is such a file too. *Write a profile* starts one from nothing, for everything the form does not ask. The app speaks OpenAI's Chat Completions, Anthropic's Messages and Google's Gemini protocol.

The smallest useful profile:

```toml
schema = 1
id = "myserver"
name = "My server"
version = "2026-12-25"
summary = "A model on my own computer."
website = "https://example.com"
protocol = "openai_chat"
base_url = "http://127.0.0.1:11434/v1"
auth = { kind = "none" }
class = "OWN_COMPUTER"
overage = { kind = "stops" }
pricing = { proof = "user", url = "https://example.com", checked = "2026-12-25" }

[discovery]
path = "/models"

[[tier]]
id = "own"
label = "My own computer"
funded = false
limit = [{ metric = "concurrent", window = "in_flight", limit = 1, scope = "account", source = "user" }]

[[model]]
id = "name-of-the-model"
caps = { context_window = 32768, max_output = 4096, tools = true }
```

| Part | What it says |
|---|---|
| `protocol` | `openai_chat`, `anthropic_messages` or `gemini` |
| `class` | `OWN_COMPUTER` (only for an address in your own network), `RECURRING_FREE`, `TOPUP_UNLOCKED_FREE`, `VERIFICATION_UNLOCKED_FREE`, `RECURRING_FREE_CREDIT`, `TEMPORARY_FREE_PROMOTION` (needs `promotion_ends`), `RESEARCH_ONLY`, `TRIAL_CREDIT`, `PAID`, `UNKNOWN` |
| `overage` | What happens above the free part: `stops`, `setting` (with the name of the setting that has to be off), `charges`, `unknown` |
| `pricing` | `proof = "catalogue"`: the model list proves the price. `proof = "listed"`: a page does, and each free model is named here with `free = true`. `proof = "user"`: you say that everything there is free |
| `[discovery]` | Where the model list is, which entries count (`only`, `leave_out`), what marks a free one (`free`, `prices`), and where each fact stands. Without a `path` the models named in the profile are all there are |
| `[request]` | How it wants to be asked, where that differs. `no_answer_format = true`: it is not known whether it takes an answer format, so the wish only stands in the question. `thinking_limit_field` names the field for the most tokens that a model may think |
| `[[tier]]` | A plan with its limits. `funded` says whether money or a card is on such an account |
| `limit` | `metric`: requests, request_units, tokens_total, tokens_input, tokens_output, tokens_uncached, concurrent. `window`: second, minute, hour, day, week, month, total, in_flight or a length such as 5h. `scope`: account, model, family, pool, project and others. `reset`: rolling, or calendar with time zone, time and weekday. `source`: where the number is from; `assumed` marks a guess |
| `report`, `alarm` | Reply headers that tell what is left, and those that must never appear on a free request |
| `[live_limits]`, `[account]` | Addresses where the provider publishes its limits, or tells about your account |
| `[[model]]` | What the list does not say about a model, or `skip` with the reason to leave it out |
| `[privacy]`, `uses`, `notes` | What you should know before you send something there |

A profile with a mistake is not used at all, and the app says what is wrong with it. Addresses must be encrypted (`https://`), except for computers in your own network, and the key only ever goes to the host in `base_url`.
