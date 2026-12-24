# Interface for other programs

Editors, chat programs and scripts that know OpenAI's Chat Completions can use all your free models through one address on your computer. The app has to run for this, also in the background.

## Switch it on

1. *Settings > Other programs*: switch on *Open for other programs*.
2. Make a key. It is shown once.
3. In your program choose "OpenAI compatible" and enter

| | |
|---|---|
| Address | `http://127.0.0.1:8080/v1` (the port can be changed) |
| Key | the one you made |
| Model | `orchestrator/smart` |

Without a window: `savonius serve` keeps the engine running in a terminal.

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

OpenAI's list, with four more fields where they are known: `name`, `context_window`, `max_output_tokens`, `simulated`.

### `POST /v1/chat/completions`

```
curl http://127.0.0.1:8080/v1/chat/completions \
  -H "Authorization: Bearer YOUR-KEY" \
  -H "Content-Type: application/json" \
  -d '{"model": "orchestrator/smart", "messages": [{"role": "user", "content": "Hello"}]}'
```

| Works | Notes |
|---|---|
| `messages` with system, developer, user, assistant, tool | |
| `stream`, `stream_options.include_usage` | Signs of life every ten seconds during a wait |
| `tools`, `tool_choice` | Type `function` only. Your program runs them. Not with `deep-work` and `consensus` |
| `response_format` | `json_object` and `json_schema`. Only models that can do it are used |
| Pictures, sound, files | As data (`data:image/png;base64,…`), never as a link |
| `temperature`, `top_p`, `max_tokens`, `max_completion_tokens`, `stop`, `seed`, `reasoning_effort` | Left out for a model that refuses them |
| `n` | Only 1 |

Not there: embeddings, pictures as output, speech, the Responses API.

An answer tells where it came from in `routing` (provider, model, why, attempts, simulated), and in the headers `X-Route-Provider` and `X-Route-Model`. If a provider does not say how many tokens were used, `usage` is left out instead of showing an invented zero.

`"simulated": true` marks a practice answer: no provider is connected yet.

## Work in a project

A key can be tied to one project. Requests with it that bring no tools of their own can then use the app's tools there, with the permissions of that project. Whatever would have to ask you is refused, because nobody is there to answer. A key without a project gets answers and none of the app's tools.

## Errors

In OpenAI's shape: `{"error": {"message", "type", "code", "param"}}`. The message says what to do.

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
