"""One model, run by MLX, for the app that starts this file. By hand it is of no use.

The server that comes with mlx-lm answers everybody, reads pages from the web and loads whatever model a question names. This
one answers only to the key of the app, only on this computer and only with the model it was started with. It speaks about
itself in the way of llama-server, so that the app needs to know only one language.
"""

import argparse
import hmac
import io
import json
import os
import sys
from functools import partial
from http.server import ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
MIB = 1 << 20
# Freed memory that MLX keeps for the next step. Without a limit it keeps all of it.
SPARE = 512 * MIB

KEY = os.environ.pop("LLAMA_API_KEY", "")
# Everything is here already. Nothing may be fetched, and the user's own folders are left alone.
os.environ.update(
    HF_HUB_OFFLINE="1",
    TRANSFORMERS_OFFLINE="1",
    HF_HUB_DISABLE_TELEMETRY="1",
    HF_HOME=str(HERE / "cache"),
    TOKENIZERS_PARALLELISM="false",
)
sys.path.insert(0, str(HERE / "site"))


def say(text):
    """The app reads these lines. They hold no words of a conversation."""
    print(text, file=sys.stderr, flush=True)


def leave(error):
    """The app sees the end and says why. A server without its model would only keep the memory."""
    words = str(error).strip().splitlines() or [""]
    say(f"error: {type(error).__name__}: {words[0][:600]}")
    os._exit(1)


try:
    import logging

    # What mlx-lm writes down can hold what people ask.
    logging.disable(logging.CRITICAL)
    import mlx.core as mx
    from mlx_lm import __version__ as VERSION
    from mlx_lm import server, stream_generate
    from mlx_lm.utils import maybe_set_recommended_wired_limit
except BaseException as e:
    leave(e)

usual_processors = server._make_logits_processors


def processors(args):
    limit = getattr(args, "limit", None)
    return [*usual_processors(args), *([limit] if limit else [])]


server._make_logits_processors = processors


class Limit:
    """Ends a thought that has become too long: the model then writes these words, whatever else it had in mind."""

    def __init__(self, tokenizer, most, words, inside):
        self.start, self.end = list(tokenizer.think_start_tokens), list(tokenizer.think_end_tokens)
        self.last_words = tokenizer.encode(words, add_special_tokens=False) + self.end
        self.most, self.inside = most, inside
        self.steps, self.begin, self.over = 0, 0, False
        self.rest = None

    def thinks(self, made):
        def last(what):
            places = (n for n in range(len(made) - len(what), -1, -1) if made[n : n + len(what)] == what)
            return next(places, -1)

        begun, ended = last(self.start), last(self.end)
        return begun > ended or (self.inside and ended < 0)

    def __call__(self, tokens, logits):
        # Only counted, never looked at: that would make every single word slower.
        self.steps += 1
        if self.steps == 1:
            self.begin = tokens.size
        if self.over or self.steps <= self.most:
            return logits
        if self.rest is None:
            self.rest = self.last_words if self.thinks(tokens[self.begin :].tolist()) else []
        if not self.rest:
            self.over = True
            return logits
        word, self.rest = self.rest[0], self.rest[1:]
        self.over = not self.rest
        return mx.where(mx.arange(logits.shape[-1]) == word, 0.0, -mx.inf).astype(logits.dtype)[None]


class Memory:
    """What was taken so far. The names of the lines are those of llama.cpp."""

    model = 0
    most = 0

    @classmethod
    def loaded(cls):
        cls.model = mx.get_active_memory()
        mx.reset_peak_memory()
        say(f"mlx:       MLX0 model buffer size = {cls.model / MIB:.2f} MiB")

    @classmethod
    def look(cls):
        now = mx.get_peak_memory() - cls.model
        if now > cls.most + MIB:
            cls.most = now
            say(f"mlx:       MLX0 compute buffer size = {now / MIB:.2f} MiB")


class Conversations(server.LRUPromptCache):
    """All conversations together get so many bytes, the one that is being worked on as well. The oldest go first."""

    def __init__(self, most):
        super().__init__()
        self.most = most

    def insert_cache(self, *args, **kwargs):
        super().insert_cache(*args, **kwargs)
        while len(self) and mx.get_active_memory() - Memory.model > self.most:
            self.trim_to(n_sequences=len(self) - 1)


class Calls:
    """Small models often write the right call of a tool and leave out the tags around it. An answer that begins like a call
    of a tool that was offered is one. llama.cpp reads it in the same way."""

    def __init__(self, ctx, tools, tag):
        names = [t["function"]["name"] for t in tools if t.get("function", {}).get("name")]
        self.begins = [f'{{"name":{json.dumps(name)},"arguments":' for name in names]
        self.ctx, self.tag, self.usual, self.found = ctx, tag, ctx.tool_parser, False
        ctx.tool_parser = self.parse

    def judge(self, said):
        """Whether it is a call. None: it can still become one."""
        seen, fence = "".join(said.split()), "```json"
        if fence.startswith(seen):
            return None
        seen = seen.removeprefix(fence).removeprefix("```")
        if any(seen.startswith(b) for b in self.begins):
            return True
        return None if any(b.startswith(seen) for b in self.begins) else False

    def read(self, answer):
        """Passes on what the model writes, and puts the tag before a call that has none."""
        state = self.ctx.text_sm.make_state(self.ctx.initial_state)
        said, held, open_ = "", [], True
        for part in answer:
            if not open_:
                yield part
                continue
            held.append(part)
            if part.finish_reason != "stop":
                state, pieces = server.TextStateMachine.split(state, part.text)
                said += "".join(text for kind, text in pieces if kind == "normal")
                open_ = all(kind != "tool" for kind, _ in pieces)
            it_is = self.judge(said) if open_ and said.strip() else False
            if it_is is None and part.finish_reason is None:
                continue
            open_ = open_ and not said.strip()
            if it_is:
                text = "".join(h.text for h in held)
                begin = text.rfind(said.lstrip())
                if begin >= 0:
                    self.found = True
                    held[0].text = text[:begin] + self.tag + text[text.index("{", begin) :]
                    for h in held[1:]:
                        h.text = ""
            yield from held
            held = []

    def parse(self, text, tools=None):
        if not self.found:
            return self.usual(text, tools)
        out, rest = [], text.strip()
        # Several can stand one after the other. What follows the last one says nothing.
        while rest.startswith("{"):
            call, end = json.JSONDecoder().raw_decode(rest)
            given = call.get("arguments")
            given = json.loads(given) if isinstance(given, str) else given
            if not isinstance(given, dict) or not isinstance(call.get("name"), str):
                raise ValueError("not a call")
            out.append({"name": call["name"], "arguments": given})
            rest = rest[end:].lstrip(", \r\n\t")
        return out


class Generator(server.ResponseGenerator):
    ready = False

    def __init__(self, provider, conversations, context):
        # The thread that loads the model begins at once.
        self.context = context
        super().__init__(provider, conversations)

    def _run_generate(self):
        try:
            self._generate()
        except BaseException as e:
            leave(e)

    def _generate(self):
        self.model_provider.load_default()
        Memory.loaded()
        # The first words take longest, and here nobody waits for them. A model that cannot answer shows it now.
        model, tokenizer = self.model_provider.model, self.model_provider.tokenizer
        for _ in stream_generate(model, tokenizer, "Hello", max_tokens=4):
            pass
        Memory.look()
        self.ready = True
        super()._generate()

    def generate(self, request, args, progress_callback=None):
        ctx, answer = super().generate(request, args, progress_callback)
        # Models with other marks write their calls in other forms, and those have not been seen without them.
        if request.tools and getattr(ctx.tool_parser, "__module__", "").endswith(".json_tools"):
            answer = Calls(ctx, request.tools, self.model_provider.tokenizer.tool_call_start).read(answer)
        return ctx, answer

    def _tokenize(self, tokenizer, request, args):
        more = args.chat_template_kwargs or {}
        most, words = more.pop("limit", None), more.pop("limit_words", "")
        out = super()._tokenize(tokenizer, request, args)
        prompt, state = out[0], out[3]
        room = self.context - len(prompt)
        if room < 1:
            raise ValueError(
                f"request ({len(prompt)} tokens) exceeds the available context size ({self.context} tokens)"
            )
        args.max_tokens = min(args.max_tokens, room)
        if most and tokenizer.has_thinking:
            args.limit = Limit(tokenizer, most, words, state == "reasoning")
        return out


class Door(ThreadingHTTPServer):
    daemon_threads = True

    def handle_error(self, *_):
        """Somebody who stops an answer hangs up, which is no fault. Of anything else the name is enough: its words could come
        from a conversation, and this goes into a file."""
        error = sys.exc_info()[1]
        if not isinstance(error, ConnectionError):
            say(f"error: {type(error).__name__}")


class Handler(server.APIHandler):
    protocol_version = "HTTP/1.0"

    def log_message(self, *_):
        pass

    def _set_cors_headers(self):
        """No page in a browser may ask here."""

    def _set_completion_headers(self, status_code=200):
        # mlx-lm says "not found" to every question that cannot be answered. The model is there, though.
        super()._set_completion_headers(400 if status_code == 404 and self.command == "POST" else status_code)

    def give(self, status, what):
        text = json.dumps(what).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(text)))
        self.end_headers()
        self.wfile.write(text)

    def wrong(self, status, why):
        self.give(status, {"error": {"code": status, "message": why}})

    def may(self):
        """The right key, or nothing."""
        given = self.headers.get("Authorization", "")
        if KEY and hmac.compare_digest(given.encode(), f"Bearer {KEY}".encode()):
            return True
        self.wrong(401, "Invalid API Key")
        return False

    def do_OPTIONS(self):
        self.wrong(403, "Not for browsers")

    def do_GET(self):
        generator = self.response_generator
        if self.path == "/health":
            if generator.ready:
                self.give(200, {"status": "ok"})
            else:
                self.wrong(503, "Loading model")
        elif self.may():
            if self.path != "/props":
                return self.wrong(404, "Not found")
            tokenizer = generator.model_provider.tokenizer
            tools = bool(tokenizer.has_tool_calling)
            self.give(
                200,
                {
                    "default_generation_settings": {"n_ctx": generator.context},
                    "modalities": {"vision": False, "audio": False},
                    "chat_template_caps": {
                        "supports_tools": tools,
                        "supports_tool_calls": tools,
                        "supports_parallel_tool_calls": tools,
                    },
                    "build_info": f"mlx-lm {VERSION}, mlx {mx.__version__}",
                },
            )

    def do_POST(self):
        if not self.may():
            return
        if self.path != "/v1/chat/completions":
            return self.wrong(404, "Not found")
        try:
            body = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)))
            text = json.dumps(self.plain(body)).encode()
        except Exception:
            return self.wrong(400, "This is not a question that can be read")
        self.rfile = io.BytesIO(text)
        self.headers.replace_header("Content-Length", str(len(text)))
        super().do_POST()
        Memory.look()

    def plain(self, body):
        """Only what this server is there for. Everything else a question can name is left out."""
        args = self.response_generator.cli_args
        out = {k: body[k] for k in ("messages", "stream", "stream_options", "stop", "seed") if body.get(k) is not None}
        for message in out["messages"]:
            if isinstance(message.get("content"), list):
                message["content"] = "".join(p["text"] for p in message["content"])
        if body.get("tool_choice") != "none" and body.get("tools"):
            out["tools"] = body["tools"]
        for name, usual in args.usual.items():
            out[name] = usual if body.get(name) is None else body[name]
        most = body.get("max_tokens") or body.get("max_completion_tokens")
        out["max_tokens"] = most or self.response_generator.context
        level = body.get("reasoning_effort")
        more = {}
        if level is not None:
            more["enable_thinking"] = level != "none"
            if level != "none":
                more["reasoning_effort"] = level
        if body.get("reasoning_budget_tokens"):
            more["limit"] = int(body["reasoning_budget_tokens"])
            more["limit_words"] = str(body.get("reasoning_budget_message") or "")
        out["chat_template_kwargs"] = more
        return out


def usual(model):
    """How a word is chosen if the question does not say it: as the makers of the model advise, or as llama.cpp does it."""
    out = {"temperature": 0.8, "top_p": 0.95, "top_k": 40, "min_p": 0.05}
    try:
        advice = json.loads((model / "generation_config.json").read_text())
    except (OSError, ValueError):
        return out
    known = {k: advice[k] for k in ("temperature", "top_p", "top_k", "min_p") if isinstance(advice.get(k), (int, float))}
    if not known:
        return out
    if advice.get("do_sample") is False:
        return {"temperature": 0.0}
    return {"temperature": 0.8, "min_p": 0.0} | known


def main():
    read = argparse.ArgumentParser()
    read.add_argument("--list-devices", action="store_true")
    read.add_argument("--model", type=Path)
    read.add_argument("--port", type=int)
    read.add_argument("--context", type=int, default=32768)
    read.add_argument("--answers", type=int, default=1)
    read.add_argument("--conversations", type=int, default=0, help="MB")
    read.add_argument("--exact", type=int, choices=(4, 8))
    given = read.parse_args()

    if given.list_devices:
        say("Available devices:")
        if mx.metal.is_available():
            about = mx.device_info()
            size = about["max_recommended_working_set_size"] // MIB
            say(f"  MLX0: {about['device_name']} ({size} MiB, {size} MiB free)")
        return

    # With the processor alone an answer would take forever.
    if not mx.metal.is_available():
        leave(RuntimeError("this Mac shows no graphics part"))
    maybe_set_recommended_wired_limit()
    mx.set_cache_limit(SPARE)

    # Everything that mlx-lm asks for, with its own usual values where the app has no wish.
    args = argparse.Namespace(
        model=str(given.model),
        usual=usual(given.model),
        adapter_path=None,
        draft_model=None,
        num_draft_tokens=0,
        trust_remote_code=False,
        chat_template="",
        use_default_chat_template=False,
        chat_template_args={},
        allowed_origins=[],
        temp=0.8,
        top_p=0.95,
        top_k=40,
        min_p=0.05,
        max_tokens=given.context,
        decode_concurrency=given.answers,
        prompt_concurrency=given.answers,
        prefill_step_size=2048,
        prompt_cache_bytes=None,
        kv_bits=given.exact,
        kv_group_size=64,
        quantized_kv_start=0,
        pipeline=False,
    )
    try:
        # First the place, then the model: whoever comes too late should not have to wait for it.
        httpd = Door(("127.0.0.1", given.port), None)
    except OSError:
        say("start: couldn't bind HTTP server socket, hostname: 127.0.0.1")
        os._exit(1)
    generator = Generator(server.ModelProvider(args), Conversations(given.conversations * MIB), given.context)
    httpd.RequestHandlerClass = partial(Handler, generator, system_fingerprint="mlx")
    httpd.serve_forever()


if __name__ == "__main__":
    main()
