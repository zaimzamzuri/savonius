import { CircleStop, Code2, Play, Plus, Trash2, X } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { type Problem, asProblem, lines, post, send } from "../lib/api";
import { brief, plural, took } from "../lib/format";
import { CodeBlock, Markdown } from "../lib/markdown";
import { usePlace } from "../lib/route";
import { byTouch } from "../lib/screen";
import { CTRL } from "../lib/system";
import { useModels, useTools } from "../lib/state";
import type { Model, State, ToolCall, Usage } from "../lib/types";
import { Badge, Button, Card, CopyButton, Dialog, Empty, Field, Fold, IconButton, Input, Link, Notice, Page, Segments, Select, Switch, TextArea, Trouble, cx } from "../ui";
import { Rotor } from "../ui/rotor";
import { ModelPicker } from "./chat/pickers";

interface Said {
  role: "user" | "assistant";
  text: string;
}
interface Setup {
  models: (string | null)[];
  system: string;
  said: Said[];
  temperature: string;
  top_p: string;
  max: string;
  stop: string;
  seed: string;
  effort: string;
  tools: string[];
  format: "free" | "json" | "schema";
  schema: string;
  stream: boolean;
}
const SCHEMA = `{
  "type": "object",
  "properties": {
    "name": { "type": "string" },
    "age": { "type": "integer" }
  },
  "required": ["name", "age"],
  "additionalProperties": false
}`;
const EMPTY: Setup = { models: [null], system: "", said: [{ role: "user", text: "" }], temperature: "", top_p: "", max: "", stop: "", seed: "", effort: "", tools: [], format: "free", schema: SCHEMA, stream: true };
/** Kept while the window is open, so that a look at another page loses nothing. */
let kept: Setup = EMPTY;

interface Done {
  type: "done";
  fits: { ok: boolean; problem: string | null } | null;
  message: { text: string; tool_calls: ToolCall[] };
  finish: string;
  usage: Usage;
  route_id: string;
  model: string;
  provider: string;
  upstream: string;
  answered_as: string | null;
  simulated: boolean;
  attempts: number;
  first_token_ms: number | null;
  latency_ms: number;
  cut: string | null;
}
interface Result {
  text: string;
  thinking: number;
  model: string;
  done: Done | null;
  problem: { message: string; advice?: string } | null;
}

function body(s: Setup, route: string | null) {
  const num = (t: string) => (t.trim() === "" || Number.isNaN(Number(t)) ? undefined : Number(t));
  const text = (t: string) => [{ type: "text", text: t }];
  return {
    route_id: route,
    mode: "smart",
    stream: s.stream,
    tool_names: s.tools,
    request: {
      messages: [...(s.system.trim() ? [{ role: "system", parts: text(s.system) }] : []), ...s.said.filter((m) => m.text.trim()).map((m) => ({ role: m.role, parts: text(m.text) }))],
      temperature: num(s.temperature),
      top_p: num(s.top_p),
      max_output_tokens: num(s.max),
      seed: num(s.seed),
      stop: s.stop ? s.stop.split("\n").filter(Boolean) : undefined,
      reasoning_effort: s.effort || undefined,
      response_format: s.format === "json" ? { type: "json" } : s.format === "schema" ? { type: "schema", name: "answer", schema: JSON.parse(s.schema) } : undefined,
    },
  };
}

/** What the chosen models can take. Unknown counts as possible: the provider then says so itself. */
function limits(models: Model[]) {
  const all = (fit: (m: Model) => boolean) => models.every(fit);
  const takes = (name: string) => all((m) => !m.caps.parameters.length || m.caps.parameters.includes(name));
  const levels = models.map((m) => m.caps.reasoning_levels).filter((l) => l.length);
  return {
    temperature: takes("temperature"),
    top_p: takes("top_p"),
    stop: takes("stop"),
    seed: takes("seed"),
    tools: all((m) => m.caps.tools !== false),
    json: all((m) => m.caps.json_mode !== false || m.caps.structured_output === true),
    schema: all((m) => m.caps.structured_output !== false),
    effort: all((m) => m.caps.reasoning !== false),
    levels: levels.length ? levels[0].filter((l) => levels.every((x) => x.includes(l))) : ["low", "medium", "high"],
    most: Math.min(...models.map((m) => m.caps.max_output ?? Number.POSITIVE_INFINITY)),
  };
}

function Answer({ r, model, live, raw }: { r: Result | undefined; model: Model | undefined; live: boolean; raw: boolean }) {
  const d = r?.done;
  const text = d ? d.message.text : (r?.text ?? "");
  return (
    <Card className="flex min-w-0 flex-col">
      <header className="flex items-center gap-2 border-b border-line px-4 py-2.5">
        {live && <Rotor size={15} turning />}
        <div className="min-w-0 flex-1">
          <div className="truncate text-sm font-medium">{d?.model ?? model?.name ?? (r?.model || "The router picks")}</div>
          <div className="truncate text-[0.78rem] text-faint">{d?.provider ?? model?.provider ?? ""}</div>
        </div>
        {(d?.simulated || model?.simulated) && <Badge tone="warn">practice</Badge>}
        {text && <CopyButton text={text} label="Copy the answer" />}
      </header>
      <div className="min-h-24 flex-1 px-4 py-3">
        {r?.problem && (
          <Notice tone="bad">
            {r.problem.message}
            {r.problem.advice && <div className="text-soft">{r.problem.advice}</div>}
          </Notice>
        )}
        {live && !text && <p className="text-sm text-faint">{r?.thinking ? `Thinking, ${brief(r.thinking)} characters so far` : "Waiting for the first word"}</p>}
        {text && (raw || d?.fits ? <pre className="text-[0.82rem] whitespace-pre-wrap wrap-anywhere">{text}</pre> : <Markdown text={text} live={live} className="text-[0.92rem]" />)}
        {d?.message.tool_calls?.map((c) => (
          <div key={c.id} className="mt-2">
            <div className="mb-1 text-[0.8125rem] text-soft">
              Wants to use <code>{c.name}</code>
            </div>
            <CodeBlock lang="json" text={pretty(c.arguments)} />
          </div>
        ))}
        {d?.cut && <Notice tone="warn">The answer broke off: {d.cut}</Notice>}
      </div>
      {d && (
        <dl className="grid grid-cols-2 gap-x-4 gap-y-0.5 border-t border-line px-4 py-2.5 text-[0.8rem] sm:grid-cols-4 [&_dd]:tabular-nums [&_dt]:text-faint">
          <Fact name="First word">{d.first_token_ms ? took(d.first_token_ms) : "–"}</Fact>
          <Fact name="In all">{took(d.latency_ms)}</Fact>
          <Fact name="Tokens read">{d.usage.input_tokens === undefined ? "?" : brief(d.usage.input_tokens)}</Fact>
          <Fact name="Tokens written">{d.usage.output_tokens === undefined ? "?" : `${brief(d.usage.output_tokens)}${d.usage.reasoning_tokens ? ` (${brief(d.usage.reasoning_tokens)} thinking)` : ""}`}</Fact>
          <Fact name="Ended">{{ stop: "by itself", length: "at the length limit", tool_calls: "with a tool call" }[d.finish] ?? d.finish}</Fact>
          <Fact name="Answered as">{d.answered_as ?? d.upstream}</Fact>
          {d.attempts > 1 && <Fact name="Tried">{plural(d.attempts, "time")}</Fact>}
          {d.fits && (
            <div className="col-span-full">
              <dt className="sr-only">Format</dt>
              <dd className={d.fits.ok ? "text-good" : "text-bad"}>{d.fits.ok ? "Keeps to the format." : `Does not keep to the format: ${d.fits.problem}`}</dd>
            </div>
          )}
        </dl>
      )}
    </Card>
  );
}
const Fact = ({ name, children }: { name: string; children: ReactNode }) => (
  <div className="min-w-0">
    <dt>{name}</dt>
    <dd className="truncate" title={typeof children === "string" ? children : undefined}>
      {children}
    </dd>
  </div>
);
const pretty = (json: string) => {
  try {
    return JSON.stringify(JSON.parse(json), null, 2);
  } catch {
    return json;
  }
};

export default function Playground(_: { state: State }) {
  const place = usePlace();
  const models = useModels().data ?? [];
  const tools = useTools().data?.tools ?? [];
  const [s, setAll] = useState<Setup>(kept);
  const set = (what: Partial<Setup>) => setAll((now) => ({ ...now, ...what }));
  useEffect(() => {
    kept = s;
  }, [s]);
  const wanted = place.query.get("models");
  useEffect(() => {
    if (wanted) set({ models: wanted.split(",").slice(0, 4) });
  }, [wanted]);
  const [results, setResults] = useState<Record<number, Result>>({});
  const [at, setAt] = useState<number[]>([]);
  const [raw, setRaw] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const [sent, setSent] = useState<unknown>(null);
  const stop = useRef<AbortController | null>(null);
  useEffect(() => () => stop.current?.abort(), []);
  const chosen = s.models.map((id) => models.find((m) => m.id === id));
  const can = useMemo(() => limits(chosen.filter((m) => !!m)), [s.models, models]);
  const refusing = s.format === "free" ? [] : chosen.filter((m) => m && (s.format === "json" ? m.caps.json_mode === false && !m.caps.structured_output : m.caps.structured_output === false)).map((m) => m!.name);
  const busy = at.length > 0;
  const ready = s.said.some((m) => m.text.trim());

  const one = async (i: number, route: string | null, signal: AbortSignal) => {
    const put = (f: (r: Result) => Result) => setResults((all) => ({ ...all, [i]: f(all[i] ?? { text: "", thinking: 0, model: "", done: null, problem: null }) }));
    try {
      const answer = await send("POST", "/playground", body(s, route), signal);
      if (!s.stream) {
        const d = (await answer.json()) as Done;
        put((r) => ({ ...r, done: d }));
      } else
        for await (const { data } of lines(answer)) {
          const e = data as { type: string; text: string; chars: number; model: string; message: string; advice?: string };
          if (e.type === "text_delta") put((r) => ({ ...r, text: r.text + e.text }));
          else if (e.type === "thinking") put((r) => ({ ...r, thinking: e.chars }));
          else if (e.type === "route_selected") put((r) => ({ ...r, text: "", thinking: 0, model: e.model }));
          else if (e.type === "done") put((r) => ({ ...r, done: data as Done }));
          else if (e.type === "failed") put((r) => ({ ...r, problem: { message: e.message, advice: e.advice } }));
        }
    } catch (e) {
      const p = asProblem(e);
      put((r) => ({ ...r, problem: signal.aborted ? { message: "Stopped." } : { message: p.message, advice: p.advice } }));
    }
    setAt((now) => now.filter((x) => x !== i));
  };
  const run = () => {
    setError(null);
    try {
      body(s, null);
    } catch {
      setError(asProblem(new Error("The format is not valid JSON.")));
      return;
    }
    stop.current = new AbortController();
    setResults({});
    setAt(s.models.map((_, i) => i));
    s.models.forEach((id, i) => void one(i, id, stop.current!.signal));
  };
  const look = async () => {
    setError(null);
    try {
      setSent(await post("/playground/preview", body(s, s.models[0])));
    } catch (e) {
      setError(asProblem(e));
    }
  };
  const first = results[0]?.done;
  const off = (ok: boolean) => (ok ? undefined : "Not possible with the chosen model.");
  return (
    <Page wide title="Playground" about="One request, exactly as you set it up. Nothing is added, and no tool is really run.">
      <div className="grid items-start gap-6 lg:grid-cols-[20rem_1fr]">
        <Card className="flex flex-col gap-4 p-4">
          <div>
            <div className="mb-1.5 text-[0.8125rem] font-medium">{s.models.length > 1 ? "Models to compare" : "Model"}</div>
            <div className="flex flex-col gap-1.5">
              {s.models.map((id, i) => (
                <div key={i} className="flex items-center gap-1">
                  <div className="min-w-0 flex-1">
                    <ModelPicker wide automatic side="bottom" route={id} onPick={(r) => set({ models: s.models.with(i, r) })} />
                  </div>
                  {s.models.length > 1 && <IconButton small icon={X} label="Remove this model" onClick={() => set({ models: s.models.filter((_, k) => k !== i) })} />}
                </div>
              ))}
              {s.models.length < 4 && (
                <Button small kind="quiet" icon={Plus} className="self-start" onClick={() => set({ models: [...s.models, models.find((m) => m.ready && !s.models.includes(m.id))?.id ?? null] })}>
                  Compare with another one
                </Button>
              )}
            </div>
          </div>
          <Field label="Instructions" note="What the model should be and how it should answer.">
            {(id) => <TextArea id={id} value={s.system} onChange={(e) => set({ system: e.target.value })} />}
          </Field>
          <div className="grid grid-cols-2 gap-3">
            <Field label="Temperature" note={off(can.temperature)}>
              {(id) => <Input id={id} inputMode="decimal" placeholder="usual" disabled={!can.temperature} value={can.temperature ? s.temperature : ""} onChange={(e) => set({ temperature: e.target.value })} data-tip="0 is always the same, 1 and more is freer" />}
            </Field>
            <Field label="Top P" note={off(can.top_p)}>
              {(id) => <Input id={id} inputMode="decimal" placeholder="usual" disabled={!can.top_p} value={can.top_p ? s.top_p : ""} onChange={(e) => set({ top_p: e.target.value })} />}
            </Field>
            <Field label="Longest answer" note={Number.isFinite(can.most) ? `up to ${brief(can.most)} tokens` : undefined}>
              {(id) => <Input id={id} inputMode="numeric" placeholder="as it fits" value={s.max} onChange={(e) => set({ max: e.target.value })} />}
            </Field>
            <Field label="Thinking" note={off(can.effort)}>
              {(id) => <Select id={id} disabled={!can.effort} value={can.effort ? s.effort : ""} options={[["", "usual"], ...can.levels.map((l) => [l, l] as [string, string])]} onPick={(effort) => set({ effort })} />}
            </Field>
          </div>
          <Field label="Answer as">
            {() => <Segments label="Format" value={s.format} onPick={(format) => set({ format })} options={[["free", "Text"], ["json", "JSON"], ["schema", "Fixed form"]]} />}
          </Field>
          {refusing.length > 0 && <Notice tone="warn">{refusing.join(" and ")} cannot do this and will say no.</Notice>}
          {s.format === "schema" && <TextArea aria-label="JSON Schema" className="font-mono text-[0.78rem]!" value={s.schema} onChange={(e) => set({ schema: e.target.value })} />}
          <Fold title="Tools to offer" note={s.tools.length ? String(s.tools.length) : undefined}>
            {!can.tools && <p className="mb-2 text-[0.8125rem] text-warn">A chosen model cannot use tools.</p>}
            <ul className="flex max-h-56 flex-col gap-1 overflow-y-auto">
              {tools.map((t) => (
                <li key={t.name}>
                  <label className="flex items-center gap-2 text-[0.8375rem]">
                    <input type="checkbox" className="accent-accent" disabled={!can.tools} checked={s.tools.includes(t.name)} onChange={(e) => set({ tools: e.target.checked ? [...s.tools, t.name] : s.tools.filter((n) => n !== t.name) })} />
                    {t.title}
                  </label>
                </li>
              ))}
            </ul>
          </Fold>
          <Fold title="More">
            <div className="flex flex-col gap-3">
              <Field label="Stop at" note={off(can.stop) ?? "One text in each line."}>
                {(id) => <TextArea id={id} disabled={!can.stop} value={s.stop} onChange={(e) => set({ stop: e.target.value })} />}
              </Field>
              <Field label="Seed" note={off(can.seed) ?? "The same number gives more similar answers."}>
                {(id) => <Input id={id} inputMode="numeric" disabled={!can.seed} value={s.seed} onChange={(e) => set({ seed: e.target.value })} />}
              </Field>
              <Switch on={s.stream} onChange={(stream) => set({ stream })} label="Word by word" note="Off: the answer comes in one piece." />
            </div>
          </Fold>
          <Button small kind="quiet" onClick={() => (setAll(EMPTY), setResults({}))} className="self-start">
            Start afresh
          </Button>
        </Card>

        <div className="flex min-w-0 flex-col gap-4">
          <Card className="flex flex-col gap-3 p-4">
            {s.said.map((m, i) => (
              <div key={i} className="flex items-start gap-2">
                <button type="button" onClick={() => set({ said: s.said.with(i, { ...m, role: m.role === "user" ? "assistant" : "user" }) })} data-tip="Change who says it" className={cx("mt-1.5 w-14 shrink-0 text-left text-[0.8125rem] font-medium touch:mt-0 touch:py-2", m.role === "user" ? "text-text" : "text-accent")}>
                  {m.role === "user" ? "You" : "Model"}
                </button>
                <TextArea
                  aria-label={m.role === "user" ? "Your message" : "The model's message"}
                  autoFocus={!byTouch() && i === s.said.length - 1}
                  value={m.text}
                  placeholder={i ? "" : byTouch() ? "Your message" : `Your message. ${CTRL}+Enter sends it.`}
                  style={{ minHeight: "4.2em" }}
                  onChange={(e) => set({ said: s.said.with(i, { ...m, text: e.target.value }) })}
                  onKeyDown={(e) => e.key === "Enter" && (e.ctrlKey || e.metaKey) && ready && !busy && run()}
                />
                {s.said.length > 1 && <IconButton small icon={Trash2} label="Remove this message" className="mt-0.5" onClick={() => set({ said: s.said.filter((_, k) => k !== i) })} />}
              </div>
            ))}
            <div className="flex flex-wrap items-center gap-2">
              {busy ? (
                <Button icon={CircleStop} onClick={() => stop.current?.abort()}>
                  Stop
                </Button>
              ) : (
                <Button kind="main" icon={Play} disabled={!ready} onClick={run}>
                  Send
                </Button>
              )}
              <Button kind="quiet" icon={Code2} disabled={!ready} onClick={look}>
                What is sent
              </Button>
              <Button
                kind="quiet"
                icon={Plus}
                onClick={() => {
                  // Go on from the answer that is there, or from an empty line.
                  const more: Said[] = first && s.models.length === 1 && s.said.at(-1)?.role === "user" ? [{ role: "assistant", text: first.message.text }] : [];
                  set({ said: [...s.said, ...more, { role: "user", text: "" }] });
                }}
              >
                {first && s.models.length === 1 ? "Go on from here" : "One more message"}
              </Button>
              <span className="ml-auto text-[0.8125rem] text-faint">
                {s.models.length > 1 ? `Sends ${s.models.length} requests: one from the allowance of each model.` : "Uses one request of the free allowance."}
              </span>
            </div>
            {error && <Trouble error={error} />}
          </Card>
          {!models.some((m) => m.ready) && (
            <Empty title="No model is ready">
              <Link to="/providers">Connect a provider</Link> first.
            </Empty>
          )}
          {(busy || Object.keys(results).length > 0) && (
            <>
              <div className="flex justify-end">
                <Switch on={raw} onChange={setRaw} label="Show the plain text" />
              </div>
              <div className={cx("grid gap-4", s.models.length > 1 && "xl:grid-cols-2")}>
                {s.models.map((id, i) => (
                  <Answer key={i} r={results[i]} model={models.find((m) => m.id === id)} live={at.includes(i)} raw={raw} />
                ))}
              </div>
            </>
          )}
        </div>
      </div>
      {sent !== null && (
        <Dialog title="Exactly this is sent" width="46rem" onClose={() => setSent(null)}>
          <p className="mb-3 text-sm text-soft">Your API key goes along in a header. It is left out here.</p>
          <CodeBlock lang="json" text={JSON.stringify(sent, null, 2)} />
        </Dialog>
      )}
    </Page>
  );
}
