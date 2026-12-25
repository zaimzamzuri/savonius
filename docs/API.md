# Interface for other programs

Editors, chat programs, agents and scripts that speak OpenAI's Chat Completions or Anthropic's Messages can use all your free models through one address on your computer. The app has to run for this, also in the background.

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

Name, format, model and project can be changed later, and the key stays the same. Both formats work with every key. The one you choose only decides which address and which lines the window shows to copy.

## Models

| Name | What answers |
|---|---|
| `orchestrator/instant`, `orchestrator/smart`, `orchestrator/coding` | The app picks a model for each request |
| `orchestrator/deep-work` | A team with a plan. Takes minutes |
| `orchestrator/consensus` | Several models, and what they agree on |
| `openrouter/z-ai/glm-5.3:free` | This model at this provider |
| `glm-5.3` | This model, wherever it is free |

`GET /v1/models` lists what can be used right now.

## Addresses

### `GET /v1/models`, `GET /v1/models/{id}`

OpenAI's list, with four more fields where they are known: `name`, `context_window`, `max_output_tokens`, `simulated`. With the header `anthropic-version` it is Anthropic's list.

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

Not there: embeddings, pictures as output, speech, the Responses API.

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

An answer tells where it came from in `routing` (provider, model, why, attempts, simulated), and in the headers `X-Route-Provider` and `X-Route-Model`. In OpenAI's format `usage` is left out if a provider does not say how many tokens were used, instead of showing an invented zero.

`"simulated": true` marks a practice answer: no provider is connected yet.

## Work in a project

A key can be tied to one project. Requests with it that bring no tools of their own can then use the app's tools there, with the permissions of that project. Whatever would have to ask you is refused, because nobody is there to answer. The privacy of the project and its own lists of models hold for every request with that key, also when the program brings tools or names a model. A key without a project gets answers and none of the app's tools.

The model also gets the notes of that project from [the Brain](GUIDE.md#the-brain), but never private ones, and none that hold everywhere. Nothing is learned from what programs ask.

## Errors

In the shape of the format that was asked in: `{"error": {"message", "type", "code", "param"}}`, or `{"type": "error", "error": {"type", "message"}}` for Anthropic's. The message says what to do.

| Status | Code | Meaning |
|---|---|---|
| 401 | `invalid_api_key` | No key, or a wrong one |
| 402 | `paid_route_blocked` | This model costs money. Nothing was sent |
| 403 | `forbidden` | The request does not come from this computer |
| 404 | `model_not_found` | |
| 400 | `context_length_exceeded` | Too long for every free model |
| 429 | `rate_limited`, `quota_exhausted` | `Retry-After` says when to try again |
| 502, 504 | `provider_unavailable`, `network_timeout` and others | Every provider that was tried failed |

## Limits and safety

- 60 requests a minute for each key. You can change that.
- Only programs on this computer can connect, unless you open it to your network.
- **Nothing sent to this address can make the app spend money.** There is no switch for it.
- Requests use the same allowances as the chat and show up on the *Usage* page.
- Work of `deep-work` and `consensus` appears under *Agent runs* and in the archived chats.
