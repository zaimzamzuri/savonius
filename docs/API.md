# Interface for other programs

Editors, chat programs, agents and scripts that speak OpenAI's Chat Completions or Responses, or Anthropic's Messages, can use all your free models through one address on your computer. Other AIs, such as Claude Code, can hand in whole jobs: see [Jobs over MCP](#jobs-over-mcp). The app has to run for this, also in the background.

## Switch it on

1. *Settings > Other programs*: switch on *Open for other programs*.
2. *New API*: give it a name, the format your program speaks, and the model that answers. The key is shown once.
3. In your program enter

| | OpenAI's format | Anthropic's format |
|---|---|---|
| Address | `http://127.0.0.1:8080/v1` | `http://127.0.0.1:8080` |
| Key | the one you made | the same |
| Model | `orchestrator/smart` | `orchestrator/smart` |

The port can be changed. Without a window: `savonius serve` keeps the engine running in a terminal.

## Several at once, each with its own model

Make as many as you like, one for each program. They all work at the same time, and each key can have its own model:

- **The program chooses.** The name it sends decides, see the list below.
- **The app chooses**, in one of its five ways, whatever name the program sends.
- **One model** answers, whatever name the program sends. That helps with programs that only know the names of one company. `GET /v1/models` then lists just this one.

Name, format, model and project can be changed later, and the key stays the same. Both formats, OpenAI's and Anthropic's, work with every key that is made for one of them. The one you choose only decides which address and which lines the window shows to copy. A key for MCP hands in jobs and does nothing else.

## Models

| Name | What answers |
|---|---|
| `orchestrator/instant`, `orchestrator/smart`, `orchestrator/coding` | The app picks a model for each request |
| `orchestrator/deep-work` | A team with a plan. Takes minutes |
| `orchestrator/consensus` | Several models, and what they agree on |
| `openrouter/z-ai/glm-5.3:free` | This model at this provider |
| `glm-5.3` | This model, wherever it is free |
| `web/chatgpt`, `web/qwen`, `web/deepseek`, `web/kimi`, `web/glm` | You, on that website. See [Questions that you take to a website](#questions-that-you-take-to-a-website) |

`GET /v1/models` lists what can be used right now.

## Addresses

### `GET /v1/models`, `GET /v1/models/{id}`

OpenAI's list, with more fields where they are known: `name`, `context_window`, `max_output_tokens`, `simulated`, `by_hand`. With the header `anthropic-version` it is Anthropic's list.

### `POST /v1/chat/completions`

```
curl http://127.0.0.1:8080/v1/chat/completions \
  -H "Authorization: Bearer YOUR-KEY" \
  -H "Content-Type: application/json" \
  -d '{"model": "orchestrator/smart", "messages": [{"role": "user", "content": "Hello"}]}'
```

The same in PowerShell:

```
$ask = @{
  Uri = "http://127.0.0.1:8080/v1/chat/completions"
  Method = "Post"
  ContentType = "application/json"
  Headers = @{ "Authorization" = "Bearer YOUR-KEY" }
  Body = '{"model":"orchestrator/smart","messages":[{"role":"user","content":"Hello"}]}'
}
(irm @ask).choices.message.content
```

| Works | Notes |
|---|---|
| `messages` with system, developer, user, assistant, tool | Several instructions become one at the start, because many models read only the first |
| `stream`, `stream_options.include_usage` | Signs of life every ten seconds during a wait |
| `tools`, `tool_choice` | Type `function` only. Your program runs them. Not with `deep-work` and `consensus` |
| `response_format` | `json_object` and `json_schema`. Only models that can do it are used |
| Pictures, sound, files | As data (`data:image/png;base64,…`), never as a link |
| `temperature`, `top_p`, `max_tokens`, `max_completion_tokens`, `stop`, `seed`, `reasoning_effort` | Left out for a model that refuses them |
| `n` | Only 1 |

What nobody here can do is refused by name: several answers at once, `logprobs`, `logit_bias`, sound as output, `web_search_options`, the old `functions`. Not there: embeddings, pictures as output, speech.

### `POST /v1/responses`

```
curl http://127.0.0.1:8080/v1/responses \
  -H "Authorization: Bearer YOUR-KEY" \
  -H "Content-Type: application/json" \
  -d '{"model": "orchestrator/smart", "input": "Hello"}'
```

| Works | Notes |
|---|---|
| `input` | A text or a list: messages, `function_call`, `function_call_output`, `item_reference` |
| `previous_response_id` | Goes on from an answer, see [Conversations](#conversations) |
| `instructions` | For this one answer, as at OpenAI |
| `stream` | All events in the official order |
| `store` | `true` unless you say otherwise. `false`: nothing is written down |
| `background` | For the app's own work and for questions that you take to a website. Ask for the answer later with its id |
| `tools`, `tool_choice`, `parallel_tool_calls` | Type `function` only. Your program runs them |
| `text.format` | `json_object` and `json_schema` |
| Pictures and files | As data, never as a link or a file id |
| `reasoning.effort`, `temperature`, `top_p`, `max_output_tokens` | Left out for a model that refuses them |

`GET /v1/responses/{id}` shows an answer that is kept, `POST /v1/responses/{id}/cancel` stops one in the background, and `DELETE /v1/responses/{id}` deletes it. Refused by name: `conversation`, `prompt`, `context_management`, `moderation`, and tools that only exist at OpenAI, such as its web search. Not there: the list of `input_items`, and reading a kept answer as a stream.

### `POST /v1/messages`, `POST /v1/messages/count_tokens`

```
curl http://127.0.0.1:8080/v1/messages \
  -H "x-api-key: YOUR-KEY" \
  -H "anthropic-version: 2023-06-01" \
  -H "Content-Type: application/json" \
  -d '{"model": "orchestrator/smart", "max_tokens": 1000, "messages": [{"role": "user", "content": "Hello"}]}'
```

| Works | Notes |
|---|---|
| `messages`, `system` | Text, `tool_use`, `tool_result`. Pictures and documents as data (`base64`), never as a link |
| `stream` | A `ping` every ten seconds during a wait |
| `tools`, `tool_choice` | Tools with an `input_schema`. Tools that only exist at Anthropic, such as its web search, are refused by name |
| `output_config` | `effort`, and `format` with a `json_schema` |
| `temperature`, `top_p`, `max_tokens`, `stop_sequences` | Left out for a model that refuses them |
| `thinking` | `disabled` is respected as far as a model can, and `budget_tokens` by the models on your own PCs, up to half of the answer. Blocks from earlier answers are left out, because only the model that wrote them can read them |

`count_tokens` is the app's own careful guess. No model is asked for it. Where a provider does not say how many tokens were used, `usage` holds such a guess too, because this format cannot leave it out. For the work of a team it counts the question and the answer and not what happened in between. Not used here: `cache_control`, `top_k`, `metadata`. Refused: `mcp_servers`.

### What an answer says about itself

An answer tells where it came from in `routing` (provider, model, why, attempts, simulated), and in the headers `X-Route-Provider` and `X-Route-Model`. In OpenAI's formats `usage` is left out if a provider does not say how many tokens were used, instead of showing an invented zero. Fields of a request that have no effect here are named in the header `X-Ignored-Fields`.

`"simulated": true` marks a practice answer: no provider is connected yet.

### `GET /health`, `GET /ready`

For scripts, without a key. `/health` says that the app runs. `/ready` says whether a small question would be answered now: 200, or 503 if not.

## Conversations

Chat Completions and Messages carry the whole conversation in every request, and nothing of it is kept. Two ways need only what is new.

**From answer to answer.** Send the `id` of an answer from `/v1/responses` as `previous_response_id`. Two requests may go on from the same answer: then the conversation goes on in two ways.

**Under a name.** With `/v1/chat/completions` and `/v1/messages`, give the conversation a name in a header:

| Header | Meaning |
|---|---|
| `X-Conversation-ID` | A name of your choice, 1 to 200 letters. Each key has its own names |
| `X-Expected-Revision` | If you like: how many answers the conversation has, as the last answer said in `X-Conversation-Revision`. If somebody else was faster, you get 409 instead of a mixed-up conversation. `0`: it has to be new |
| `X-Conversation-Mode` | `append`, the usual one: the request holds only what is new. `full`: it holds the whole conversation, and its beginning has to be what is kept |

```
curl http://127.0.0.1:8080/v1/chat/completions \
  -H "Authorization: Bearer YOUR-KEY" \
  -H "Content-Type: application/json" \
  -H "X-Conversation-ID: tea" \
  -d '{"model": "orchestrator/smart", "messages": [{"role": "user", "content": "And with milk?"}]}'
```

Tools and settings count for one request, so send them each time. New system messages take the place of the old ones. Of two requests for the same conversation at the same time, the second gets 409 and may ask again after a second. When a conversation is too long for every free model, the error says so. Nothing is left out in silence: begin another one with a short summary.

**What is kept:** the questions and answers of both ways, on this computer, up to 100 MB for each key. The ones that nobody has used for the longest time make room, and go after the time under *Settings > Data > Keep the details of finished jobs*. *Settings > Other programs* shows how much there is and can delete it for each key. A key only finds its own answers, and only while it stays in the same project.

## Questions that you take to a website

The app never asks ChatGPT, Qwen, DeepSeek, Kimi or GLM on their websites by itself. A program can hand you a question for them instead:

1. Allow it for the key: *It may hand you questions for chat websites*.
2. The program sends `POST /v1/responses` with `"model": "web/chatgpt"` and `"background": true`.
3. The question waits on the page *By hand*. You take it there and bring the answer back.
4. The program asks `GET /v1/responses/{id}` until `status` is no longer `in_progress`. `routing.waits_until` says how long the question waits.

Without `background` the answer is 409 `intervention_required`, because no program can wait that long.

## The same request twice

A program that loses its connection does not know whether it was heard. Give each request a name in the header `Idempotency-Key` (1 to 255 letters, such as a random id). When the program sends the same request again, letter by letter and with the same name, it gets the answer of the first one, marked with `Idempotent-Replayed: true`. Nothing is asked, counted or done a second time.

- With such a name the answer is finished also when the program hangs up. Whoever comes back in the middle of a stream gets it from its first word on.
- The same name with something else in the request: 409 `idempotency_conflict`.
- A request that failed may be sent again under the same name.
- Work of the app itself (`deep-work`, `consensus`, a key with a project) is begun only once. If it failed or was interrupted, the request says so each time, until you let the work go on in the app. Then it gets the answer.
- A name holds for 24 hours. After a new start of the app, only answers that are kept and work of the app itself are still known.

OpenAI's library for JavaScript makes and sends such names by itself after `client.idempotencyHeader = "Idempotency-Key"`. Tried on 26 December 2026 with a line that broke twice.

## DeepSeek Harness

DeepSeek's own agent (`dsh`) can work with your free models. In its *Settings > Models > Custom model API* enter:

| Field | Value |
|---|---|
| Provider ID | `free-models`, or another name in small letters |
| Base URL | `http://127.0.0.1:8080/v1` |
| API protocol | OpenAI Responses or OpenAI completions, both work |
| API key | The one you made |
| Model | `orchestrator/coding`, or another name from the list above |

Tried with requests as it sends them, and not with the program itself. Its makers call it an early version without a security audit.

## Work in a project

A key can be tied to one project. Requests with it that bring no tools of their own can then use the app's tools there, with the permissions of that project. Whatever would have to ask you is refused, because nobody is there to answer. The privacy of the project and its own lists of models hold for every request with that key, also when the program brings tools or names a model. A key without a project gets answers and none of the app's tools.

The model also gets the notes of that project from [the Brain](GUIDE.md#the-brain), but never private ones, and none that hold everywhere. Nothing is learned from what programs ask. [Skills](GUIDE.md#skills) that lie in the project and have your yes are there as well, and never your own ones.

## Jobs over MCP

An AI that works with tools can use the app as a tool server, over the [Model Context Protocol](https://modelcontextprotocol.io). It hands in a job, goes on with its own work, and reads the answer later. So the AI you pay for can leave work to free models and to those on your PCs.

1. *Settings > Other programs*: switch on *Open for other programs*.
2. *New API*: choose *MCP* as what the program speaks, and tick the projects it may work in.
3. Copy the lines for your program. The window has them for Claude Code, Codex, Gemini CLI and others, with address and key filled in.

For Claude Code it is one line in a terminal:

```
claude mcp add --transport http savonius --scope user http://127.0.0.1:8080/mcp --header "Authorization: Bearer YOUR-KEY"
```

Then ask that AI for it, for example: "Let Savonius look for mistakes in the documents, and tell me what it found."

| Tool | What it does |
|---|---|
| `start_job` | Hands in a job: `task` in words, `project` where the key has several, and `way`: one agent, one for programming, a team, several opinions, or a quick answer. With `after` it goes on in the conversation of an earlier job. The id comes back at once |
| `check_job` | How far a job is, with its plan and its last steps. When it is over: the answer, the files it has changed, and how the tests went. With `wait_seconds`, 50 at most, it answers as soon as the job is over |
| `stop_job` | Ends a job. What it has done so far stays |
| `list_jobs` | The newest 20 jobs of this key |

- **A job works in the projects you ticked,** with the app's own tools and the rights of that project. Nobody is there to say yes, so whatever would have to ask you is refused. To let jobs change files, choose *May change files* for the project, and *May work alone* if they are to run its tests as well. Where a project says *Ask me first*, they only look. What a team has written there is kept for you with the job, as `changes.patch`.
- **Without a project** it answers questions, without files and without tools.
- **It never costs money,** whatever you have allowed elsewhere.
- **You see every job** under *Agent runs*, with the name of the program, and its conversation in the archived chats. When you write there yourself, the program can no longer go on with it.
- **Each key knows only its own jobs,** and up to eight can be open at once. When you delete the key or take a project away from it, its open jobs there stop.
- **A key for MCP** cannot ask models, and the other keys cannot hand in jobs.

It speaks the versions 2024-11-05 to 2026-07-28 of the protocol over HTTP. Every request is a `POST` of up to 4 MB with the key as `Authorization: Bearer …`. There are tools and nothing else: no sessions, no streams, no prompts, no resources, and no page to sign in.

## Errors

In the shape of the format that was asked in: `{"error": {"message", "type", "code", "param"}}`, or `{"type": "error", "error": {"type", "message"}}` for Anthropic's. The message says what to do.

| Status | Code | Meaning |
|---|---|---|
| 400 | `invalid_request` | Something in the request is wrong. `param` names the field |
| 400 | `unsupported_feature` | Nobody here can do that. It is not left out in silence |
| 400 | `context_length_exceeded` | Too long for every free model |
| 400 | `content_filter` | The model declined to answer |
| 401 | `invalid_api_key` | No key, or a wrong one |
| 402 | `paid_route_blocked` | This model costs money. Nothing was sent |
| 403 | `forbidden` | The request does not come from this computer |
| 403 | `permission_required`, `provider_disabled` | The key may not ask for answers by hand, or the website is switched off |
| 404 | `model_not_found`, `conversation_not_found` | |
| 409 | `intervention_required` | Only you can take this question there |
| 409 | `conversation_conflict` | The conversation is not where the request takes it to be |
| 409 | `idempotency_conflict` | The name was used for another request |
| 409 | `cancelled` | The work was stopped in the app |
| 413 | `request_too_large` | More than 64 MB |
| 429 | `rate_limit_exceeded` | Too many requests for the moment. `Retry-After` says when to try again |
| 429, 503 | `free_entitlement_unavailable` | The free allowances are used up, or the provider wants money |
| 503 | `no_eligible_provider` | No free model may answer this |
| 503, 504 | `provider_unavailable`, `provider_timeout` | Every provider that was tried failed |
| 503 | `run_failed` | Work of the app ended without an answer. It may have changed something, so look in the app before you ask again |

Where asking again by itself is of no use, the answer has the header `X-Should-Retry: false`. An error in the middle of a stream comes as its last event.

## Limits and safety

- 60 requests a minute for each key, to ask models or to look at jobs. You can change that.
- Only programs on this computer can connect, unless you open it to your network.
- **Nothing sent to this address can make the app spend money.** There is no switch for it.
- Requests use the same allowances as the chat and show up on the *Usage* page.
- Work of `deep-work` and `consensus` appears under *Agent runs* and in the archived chats. It stops when the program hangs up, unless the request has an `Idempotency-Key`.
