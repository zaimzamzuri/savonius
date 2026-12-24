import { ArrowDown, ArrowUp, Download, FolderOpen, KeyRound, Plus, RotateCcw, Trash2, X } from "lucide-react";
import { type ReactNode, createContext, useContext, useEffect, useMemo, useRef, useState } from "react";
import { asProblem, get, post, put, remove, save } from "../lib/api";
import { touch, useData } from "../lib/data";
import { when } from "../lib/format";
import { CodeBlock, Outside } from "../lib/markdown";
import { go, usePlace } from "../lib/route";
import { MODES, change, useModels, useProjects, useTools } from "../lib/state";
import type { Mode, State } from "../lib/types";
import { Badge, Button, Card, CopyButton, Dialog, Empty, Field, Fold, IconButton, Input, Link, Loading, Notice, Page, Search, Segments, Select, Switch, Tabs, TextArea, Trouble, ask, attempt, cx, toast } from "../ui";
import { Browse } from "../ui/folder";
import { Rotor } from "../ui/rotor";
import { Backups } from "./backups";
import { ProjectPicker } from "./chat/pickers";

const Here = createContext<{ state: State; words: string[] }>(null!);
const at = (from: unknown, path: string) => path.split(".").reduce<unknown>((v, k) => (v as Record<string, unknown> | undefined)?.[k], from);
const wrap = (path: string, value: unknown) => path.split(".").reduceRight<unknown>((v, k) => ({ [k]: v }), value) as Parameters<typeof change>[0];

/** One setting: what it is, what it does, its control, and the way back to the default. */
function Row<T>({ path, label, note, wide, children }: { path: string; label: string; note?: ReactNode; wide?: boolean; children: (value: T, save: (v: T | null) => Promise<void>) => ReactNode }) {
  const { state, words } = useContext(Here);
  const [error, setError] = useState("");
  const value = at(state.settings, path) as T;
  const usual = at(state.defaults, path) as T;
  const text = `${label} ${typeof note === "string" ? note : ""} ${path}`.toLowerCase();
  if (!words.every((w) => text.includes(w))) return null;
  const save = async (v: T | null) => {
    try {
      await change(wrap(path, v));
      setError("");
    } catch (e) {
      setError(asProblem(e).message);
    }
  };
  const changed = JSON.stringify(value) !== JSON.stringify(usual);
  return (
    <div data-row className={cx("border-b border-line px-4 py-3 last:border-0", wide ? "flex flex-col gap-2" : "flex flex-wrap items-center gap-x-6 gap-y-2")}>
      <div className="min-w-56 flex-1">
        <div className="flex items-center gap-1 text-sm">
          {label}
          {changed && <IconButton small icon={RotateCcw} label={`Back to the default${typeof usual === "object" || usual === "" ? "" : `: ${String(usual)}`}`} onClick={() => save(null)} />}
        </div>
        {note && <div className="max-w-xl text-[0.8125rem] text-faint">{note}</div>}
        {error && <div className="text-[0.8125rem] text-bad">{error}</div>}
      </div>
      {children(value, save)}
    </div>
  );
}
type Common = { path: string; label: string; note?: ReactNode };
const Toggle = (p: Common & { sure?: (on: boolean) => Promise<boolean> }) => (
  <Row<boolean> {...p}>
    {(value, save) => <Switch hideLabel label={p.label} on={value} onChange={async (on) => (!p.sure || (await p.sure(on))) && save(on)} />}
  </Row>
);
function Number({ unit, part, sure, ...p }: Common & { unit?: string; part?: boolean; sure?: (n: number) => Promise<boolean> }) {
  return (
    <Row<number> {...p}>
      {(value, save) => (
        <Typed
          key={value}
          value={String(part ? Math.round(value * 100) : value)}
          unit={part ? "%" : unit}
          label={p.label}
          onDone={async (t) => {
            const n = part ? globalThis.Number(t) / 100 : globalThis.Number(t);
            if (sure && !(await sure(n))) return false;
            await save(n);
          }}
          number
        />
      )}
    </Row>
  );
}
/** Saved when the field is left or Enter is pressed, so that a half-typed number never counts. `false` from `onDone`: put the old value back. */
function Typed({ value, unit, label, onDone, number, className, placeholder }: { value: string; unit?: string; label: string; onDone: (v: string) => unknown; number?: boolean; className?: string; placeholder?: string }) {
  const [text, setText] = useState(value);
  // A question that opens after Enter takes the focus away, and that must not ask a second time.
  const busy = useRef(false);
  const done = async () => {
    if (busy.current || text === value || (number && (text.trim() === "" || globalThis.Number.isNaN(globalThis.Number(text))))) return;
    busy.current = true;
    if ((await onDone(text.trim())) === false) setText(value);
    busy.current = false;
  };
  return (
    <span className="flex items-center gap-2">
      <Input
        className={className ?? (number ? "w-24! text-right tabular-nums" : "w-72!")}
        inputMode={number ? "decimal" : undefined}
        aria-label={label}
        placeholder={placeholder}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onBlur={done}
        onKeyDown={(e) => {
          if (e.key === "Enter") done();
          if (e.key === "Escape") setText(value);
        }}
      />
      {unit && <span className="w-20 text-[0.8125rem] text-faint">{unit}</span>}
    </span>
  );
}
const Pick = <T extends string>({ options, ...p }: Common & { options: [T, string][] }) => (
  <Row<T> {...p}>{(value, save) => (options.length <= 3 ? <Segments label={p.label} value={value} options={options} onPick={save} /> : <Select aria-label={p.label} className="w-auto!" value={value} options={options} onPick={save} />)}</Row>
);
const Text = ({ placeholder, ...p }: Common & { placeholder?: string }) => <Row<string> {...p}>{(value, save) => <Typed key={value} value={value} label={p.label} placeholder={placeholder} onDone={save} />}</Row>;
function Long({ rows = 3, placeholder, ...p }: Common & { rows?: number; placeholder?: string }) {
  return (
    <Row<string> {...p} wide>
      {(value, save) => <Draft key={value} value={value} label={p.label} rows={rows} placeholder={placeholder} onDone={save} />}
    </Row>
  );
}
function Draft({ value, label, rows, placeholder, onDone }: { value: string; label: string; rows: number; placeholder?: string; onDone: (v: string) => void }) {
  const [text, setText] = useState(value);
  return (
    <>
      <TextArea aria-label={label} style={{ minHeight: `${rows * 1.6 + 1}em` }} value={text} placeholder={placeholder} onChange={(e) => setText(e.target.value)} />
      {text !== value && (
        <div className="flex gap-2">
          <Button small kind="main" onClick={() => onDone(text)}>
            Save
          </Button>
          <Button small kind="quiet" onClick={() => setText(value)}>
            Undo
          </Button>
        </div>
      )}
    </>
  );
}
/** A list of names from a set, in an order that may matter. */
function Names({ options, ordered, add, ...p }: Common & { options: [string, string][]; ordered?: boolean; add: string }) {
  const known = new Map(options);
  return (
    <Row<string[]> {...p}>
      {(value, save) => (
        <div className="flex w-80 flex-col gap-1.5">
          {value.map((id, i) => (
            <div key={id} className="flex h-8 items-center gap-1 rounded-lg bg-sunken pr-0.5 pl-3 text-[0.8375rem]">
              <span className="min-w-0 flex-1 truncate">
                {ordered && <span className="text-faint">{i + 1}. </span>}
                {known.get(id) ?? id}
              </span>
              {ordered && i > 0 && <IconButton small icon={ArrowUp} label="Higher" onClick={() => save(value.with(i, value[i - 1]).with(i - 1, id))} />}
              {ordered && i < value.length - 1 && <IconButton small icon={ArrowDown} label="Lower" onClick={() => save(value.with(i, value[i + 1]).with(i + 1, id))} />}
              <IconButton small icon={X} label="Remove" onClick={() => save(value.filter((x) => x !== id))} />
            </div>
          ))}
          <Select aria-label={add} value="" options={[["", add], ...options.filter(([id]) => !value.includes(id))]} onPick={(id) => id && save([...value, id])} />
        </div>
      )}
    </Row>
  );
}

/** A remark under the settings. Out of the way while somebody searches. */
const Aside = ({ children }: { children: ReactNode }) => (useContext(Here).words.length ? null : <p className="px-4 py-3 text-[0.8125rem] text-faint">{children}</p>);

// The sections -----------------------------------------------------------------------------------

const General = () => (
  <>
    <Long path="data.instructions" label="What every model should know" note="Goes along with every question: who you are, how you like your answers, which language." placeholder="For example: I sell online. Keep answers short and in simple English." />
    <Pick path="look.start_mode" label="Mode of a new chat" options={MODES.map((m) => [m.id, m.name] as [Mode, string])} />
    <Pick path="look.send_with" label="Send a message with" options={[["enter", "Enter"], ["ctrl_enter", "Ctrl+Enter"]]} note="The other one makes a new line." />
    <Toggle path="look.show_thinking" label="Show that a model is thinking" note="A small line with how much it has thought so far. The thoughts themselves are not kept." />
    <Toggle path="data.practice" label="Practice answers" note="While no real account is connected, simple rules on this computer answer, so that you can try everything. They are always marked as practice." />
    {useContext(Here).state.desktop && (
      <>
        <Toggle path="desktop.stay" label="Keep going in the background" note="When the window is closed, jobs, tool servers and the local API go on. An icon beside the clock brings the window back." />
        <Toggle path="desktop.call" label="Blink in the taskbar" note="When a job is done or has a question while you are in another window." />
        <Toggle path="desktop.autostart" label="Start together with Windows" note="In the background, only with the icon beside the clock." />
      </>
    )}
  </>
);
function LookPart() {
  return (
    <>
      <Pick path="look.theme" label="Theme" options={[["system", "Like Windows"], ["light", "Light"], ["dark", "Dark"]]} />
      <Row<string> path="look.accent" label="Colour" note="For buttons, links and marks. Light and dark each get a shade that can be read well.">
        {(value, save) => (
          <span className="flex items-center gap-1.5">
            {["", "#2563eb", "#7c3aed", "#c2410c", "#be185d", "#475569"].map((c) => (
              <button key={c} type="button" aria-label={c || "Default"} aria-pressed={value === c} onClick={() => save(c || null)} className={cx("size-7 rounded-full border-2 border-panel outline-offset-1", value === c && "outline-2 outline-text")} style={{ background: c || "#0c7c5d" }} />
            ))}
            <input type="color" aria-label="Your own colour" data-tip="Your own colour" className="ml-1 size-7 rounded-full" value={value || "#0c7c5d"} onChange={(e) => save(e.target.value)} />
          </span>
        )}
      </Row>
      <Number path="look.text_size" label="Text size" unit="pixels" note="From 11 to 24. Everything in the window grows with it." />
      <Pick path="look.density" label="Space" options={[["comfortable", "Comfortable"], ["compact", "Compact"]]} />
      <Toggle path="look.reduce_motion" label="Less movement" note="Follows Windows by itself. Switch it on to have less here anyway." />
    </>
  );
}

const CLASSES: [string, string, string][] = [
  ["RECURRING_FREE", "Free and renews", "A free allowance that comes back every day, week or month."],
  ["TOPUP_UNLOCKED_FREE", "Free after a one-time top-up", "You paid something once. The free models stay free, and the credit is never touched."],
  ["VERIFICATION_UNLOCKED_FREE", "Free after a verification", "A card or an identity was checked once."],
  ["RECURRING_FREE_CREDIT", "Free credit that renews", "Credit in money that the provider gives every month and that stops by itself."],
  ["TEMPORARY_FREE_PROMOTION", "Free for a limited time", "Promotions. The app stops using them on the day they end."],
  ["RESEARCH_ONLY", "For research only", "Its terms forbid daily or business use. Needs “Research” below as well."],
  ["TRIAL_CREDIT", "Trials", "An amount that comes once and never again."],
];
function Costs() {
  const { state } = useContext(Here);
  return (
    <>
      <Toggle
        path="cost.strict_free"
        label="Strict free mode"
        note="Only what is proven to be free is used. The automatic choice keeps to this in any case."
        sure={async (on) =>
          on ||
          (await ask({
            title: "Leave strict free mode?",
            text: "Then you may pick a model that costs money yourself, for a single chat. The provider charges you for it. The automatic choice still uses only what is free.",
            yes: "Leave it",
            bad: true,
          })) !== null
        }
      />
      {!state.settings.cost.strict_free && (
        <div className="px-4 pb-3">
          <Notice tone="warn">Strict free mode is off. A model that you pick by hand can cost money.</Notice>
        </div>
      )}
      <Row<string[]> path="cost.classes" label="What counts as free for you" wide>
        {(value, save) => (
          <div className="grid gap-x-8 gap-y-2.5 sm:grid-cols-2">
            {CLASSES.map(([id, name, note]) => (
              <Switch key={id} label={name} note={note} on={value.includes(id)} onChange={(on) => save(on ? [...value, id] : value.filter((c) => c !== id))} />
            ))}
          </div>
        )}
      </Row>
      <Pick path="cost.use_case" label="What you use it for" note="Some providers allow their free models only for certain uses. The app leaves out the ones that do not fit." options={[["personal", "Personal"], ["commercial", "Business"], ["research", "Research"]]} />
      <Number path="cost.catalogue_max_hours" label="Trust a price list for" unit="hours" note="An older list counts as unknown, and unknown is never used." />
      <Number path="cost.documentation_max_days" label="Trust a documented price for" unit="days" note="Only matters for accounts with money or a card on them." />
    </>
  );
}

const PARTS: [string, string][] = [["capability", "Skill"], ["quota", "Allowance"], ["reliability", "Reliable"], ["speed", "Speed"], ["context", "Room"]];
function Choosing() {
  const { state } = useContext(Here);
  const models = useModels().data ?? [];
  const providers = useMemo(() => [...new Map(models.map((m) => [m.provider_id, m.provider]))].sort((a, b) => a[1].localeCompare(b[1])) as [string, string][], [models]);
  const families = useMemo(() => [...new Set(models.flatMap((m) => [m.lineage, m.family]))].filter(Boolean).sort().map((f) => [f, f] as [string, string]), [models]);
  const usual = state.defaults.routing.weights;
  return (
    <>
      <Row<Record<string, Record<string, number>>> path="routing.weights" label="What counts most" wide note="How much each side counts when models are compared. Only the relation matters: 4 against 2 is the same as 2 against 1.">
        {(value, save) => (
          <div className="overflow-x-auto">
            <table className="text-[0.8375rem]">
              <thead>
                <tr className="text-[0.78rem] text-faint [&>th]:px-1.5 [&>th]:pb-1 [&>th]:font-medium">
                  <th className="text-left">Mode</th>
                  {PARTS.map(([k, n]) => (
                    <th key={k}>{n}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {MODES.filter((m) => usual[m.id]).map((m) => (
                  <tr key={m.id}>
                    <td className="pr-4">{m.name}</td>
                    {PARTS.map(([k, n]) => {
                      const now = value[m.id]?.[k] ?? 0;
                      return (
                        <td key={k} className="px-1.5 py-0.5">
                          <Typed key={now} number className="w-18! text-right tabular-nums" label={`${n} in ${m.name}`} value={String(now)} onDone={(t) => save({ [m.id]: { [k]: globalThis.Number(t) } } as never)} />
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Row>
      <Names path="routing.prefer" ordered label="Providers you like" note="A little push for them, best first. Not a promise: a used-up provider is still left out." options={providers} add="Add a provider" />
      <Names path="routing.avoid" label="Leave out" note="Providers or model lines that are never picked by themselves. You can still pick them by hand." options={[...providers, ...families]} add="Add a provider or model line" />
      <Number path="routing.reserve" part label="Kept for hard tasks" note="This part of a strong model's small allowance is only used for hard tasks." />
      <Number path="routing.guess_weight" label="Trust in the starting guess" unit="tests" note="After this many of your own test results, they count as much as the guess about a model." />
      <Number path="routing.max_attempts" label="Models to try" unit="at most" note="When one does not answer, the next one is asked." />
      <Number path="routing.max_wait_seconds" label="Wait for a short limit" unit="seconds" note="If every model has just reached its limit per minute, the app waits this long before it gives up." />
      <Number path="routing.per_account" label="Requests at the same time" unit="per account" note="Used where a provider does not say how many it allows." />
      <Aside>
        Your own marks for a model are on the <Link to="/models">Models page</Link>: open a model there.
      </Aside>
    </>
  );
}
const Agents = () => (
  <>
    <Number path="agents.workers" label="Agents at the same time" unit="in all" />
    <Number path="agents.per_project" label="Agents in one project" unit="at a time" note="Only one of them changes files in the same place." />
    <Number path="agents.children" label="Tasks in one plan" unit="at most" />
    <Number path="agents.depth" label="Helpers of helpers" unit="levels" note="How deep an agent may hand on work. 0: not at all." />
    <Number path="agents.model_calls" label="Model calls for one task" unit="at most" />
    <Number path="agents.tool_calls" label="Tool calls for one task" unit="at most" />
    <Number path="agents.task_minutes" label="Time for one task" unit="minutes" />
    <Number path="agents.run_minutes" label="Time for one job" unit="minutes" />
    <Number path="agents.run_requests" label="Requests for one job" unit="at most" note="0: as many as the free allowances give." />
    <Number path="agents.run_tokens" label="Tokens for one job" unit="at most" note="0: no limit of your own." />
    <Number path="agents.voices" label="Opinions in Consensus" unit="models" note="From 2 to 5. Models of the same line count as one opinion." />
    <Number path="agents.repairs" label="Do it again after a failed check" unit="times" />
    <Toggle path="agents.approve_plan" label="Show me the plan first" note="Deep Work waits for your yes before the agents start." />
    <Toggle path="agents.copies" label="Work in a copy of the project" note="Your files stay as they are until you have seen all changes together. Switch it off to let agents work in the folder itself." />
    <Toggle path="agents.go_on" label="Go on by itself" note="A job that had to stop because every allowance was used up goes on when one is back." />
  </>
);
const Memory = () => (
  <>
    <Number path="context.fill" part label="Fill a model's window up to" note="The rest is a safety margin, because every model counts tokens a little differently." />
    <Number path="context.answer_tokens" label="Room for the answer" unit="tokens" />
    <Number path="context.summarize_above" label="Sum up older messages above" unit="tokens" note="Long chats cost a lot of allowance with every question. The oldest part is then sent as a summary. Nothing is deleted." />
    <Toggle path="context.retrieve" label="Add fitting parts of the project" note="Looks through the files and notes of the project for what matches your question. This happens on your computer." />
    <Number path="context.retrieve_tokens" label="At most" unit="tokens" note="For these added parts." />
  </>
);
function ToolPart() {
  const found = useTools().data?.browser;
  return (
    <>
      <Number path="tools.command_seconds" label="Time for one command" unit="seconds" />
      <Number path="tools.output_kb" label="Output that a model sees" unit="kilobytes" note="Longer output is kept as a file, and the model gets the beginning and the end." />
      <Row<string[]> path="tools.hosts" wide label="Web pages without asking" note="Agents may read these and also click there. One name in each line. *.example.com stands for all names below it, and localhost:3000 for a program you are building. Any other page asks you first.">
        {(value, save) => <Draft key={value.join()} value={value.join("\n")} label="Web pages without asking" rows={2} placeholder={"docs.python.org\n*.wikipedia.org\nlocalhost:3000"} onDone={(t) => save(t.split(/\s+/).filter(Boolean))} />}
      </Row>
      <Text path="tools.search_url" label="Web search" placeholder="https://…" note="The address of a SearXNG server, for example one on your own computer. Without it there is no web search." />
      <Text path="tools.browser" label="Browser for agents" placeholder={found ?? "C:\\…\\chrome.exe"} note="Empty: the first that is found. Edge, Chrome and browsers built like them work. Agents always get an empty profile that is deleted afterwards, never yours." />
      <Aside>
        Which tools are on, and what they may do without asking, is on the <Link to="/tools">Tools page</Link>.
      </Aside>
    </>
  );
}
const Network = () => (
  <>
    <Number path="network.first_answer_seconds" label="Wait for the first word" unit="seconds" note="Free models can be slow when many people use them." />
    <Number path="network.silence_seconds" label="Longest silence in an answer" unit="seconds" />
    <Number path="network.refresh_hours" label="Read the model lists every" unit="hours" note="New free models appear by themselves, and models that begin to cost money are switched off." />
  </>
);

const Bench = () => (
  <>
    <Number path="bench.requests_a_day" label="Test requests a day, for each account" unit="requests" />
    <Number path="bench.leave" part label="Always leave for you" note="Tests stop when less than this is left of a daily or weekly allowance." />
    <Number path="bench.wait_seconds" label="Longest wait for a short limit" unit="seconds" note="Many free accounts take only a few requests a minute. A test waits this long for its turn, then the model is left out for today." />
    <Toggle path="bench.automatic" label="Test new models by itself" note="Takes a first look at free models that were never tested, once an hour at most and only while nothing else is going on." />
  </>
);

interface Key {
  id: string;
  name: string;
  hint: string;
  scopes: { project_id: string | null };
  created_at: number;
  last_used_at: number | null;
}
function Api() {
  const { state, words } = useContext(Here);
  const { data: keys } = useData<Key[]>("/keys", "keys");
  const projects = useProjects().data ?? [];
  const [making, setMaking] = useState(false);
  const base = `${state.api.address ?? `http://127.0.0.1:${state.settings.api.port}`}/v1`;
  return (
    <>
      {state.desktop && (
        <Toggle
          path="desktop.terminal"
          label="Use it in a terminal"
          note={<>Puts the command <code>{state.brand.slug}</code> into every new terminal, for example <code>{state.brand.slug} ask "What is new in this folder?" --project .</code></>}
        />
      )}
      <Toggle path="api.on" label="Open for other programs" note="Editors, scripts and chat programs that know the OpenAI interface can then use all your free models through one address." />
      {state.settings.api.on && !words.length && (
        <div className="border-b border-line px-4 py-3 text-sm">
          {state.api.problem ? (
            <Notice tone="bad">{state.api.problem}</Notice>
          ) : (
            <div className="flex items-center gap-2">
              <Badge tone="good">Running</Badge>
              <code className="select-all">{base}</code>
              <CopyButton text={base} label="Copy the address" />
            </div>
          )}
        </div>
      )}
      <Number path="api.port" label="Port" />
      <Number path="api.requests_per_minute" label="Requests a minute for one key" />
      <Toggle
        path="api.network"
        label="Also for other computers on your network"
        note="Off: only programs on this computer can reach it."
        sure={async (on) => !on || (await ask({ title: "Open it to your network?", text: "Every computer and phone in the same network can then try to connect. They still need a key. Windows may ask you about its firewall.", yes: "Open it" })) !== null}
      />
      {!words.length && (
        <div className="px-4 py-3">
          <div className="mb-2 flex items-center">
            <h3 className="flex-1 text-sm">Keys</h3>
            <Button small icon={Plus} onClick={() => setMaking(true)}>
              New key
            </Button>
          </div>
          {!keys?.length && <p className="text-[0.8125rem] text-faint">No key yet. A program cannot connect without one.</p>}
          <ul>
            {keys?.map((k) => (
              <li key={k.id} className="flex items-center gap-3 border-t border-line py-2 text-sm first:border-0">
                <KeyRound size={15} aria-hidden className="text-faint" />
                <span className="min-w-0 flex-1">
                  <span className="font-medium">{k.name}</span> <span className="text-faint">…{k.hint}</span>
                  <span className="block text-[0.8125rem] text-faint">
                    {k.last_used_at ? `Last used ${when(k.last_used_at)}` : "Never used"}
                    {k.scopes.project_id && ` · may work in ${projects.find((p) => p.id === k.scopes.project_id)?.name ?? "a project"}`}
                  </span>
                </span>
                <IconButton
                  small
                  icon={Trash2}
                  label={`Delete ${k.name}`}
                  onClick={async () => {
                    const yes = await ask({ title: `Delete the key “${k.name}”?`, text: "The program that uses it can no longer connect.", yes: "Delete", bad: true });
                    if (yes === null) return;
                    await attempt(() => remove(`/keys/${k.id}`), "Deleted.");
                    touch("keys");
                  }}
                />
              </li>
            ))}
          </ul>
          <Fold title="How to connect a program">
            <div className="flex flex-col gap-2 text-sm">
              <p className="text-soft">Choose “OpenAI compatible” in the program, and give it the address above, a key from here, and one of these names as the model:</p>
              <ul className="flex flex-wrap gap-1.5">
                {MODES.map((m) => (
                  <li key={m.id}>
                    <Badge tip={m.about}>
                      <code>orchestrator/{m.id}</code>
                    </Badge>
                  </li>
                ))}
              </ul>
              <CodeBlock lang="bash" text={`curl ${base}/chat/completions \\\n  -H "Authorization: Bearer YOUR-KEY" \\\n  -H "Content-Type: application/json" \\\n  -d '{"model": "orchestrator/smart", "messages": [{"role": "user", "content": "Hello"}]}'`} />
            </div>
          </Fold>
        </div>
      )}
      {making && <NewKey onClose={() => setMaking(false)} />}
    </>
  );
}
function NewKey({ onClose }: { onClose: () => void }) {
  const [name, setName] = useState("");
  const [project, setProject] = useState<string | null>(null);
  const [secret, setSecret] = useState("");
  const make = () =>
    attempt(async () => {
      const k = await post<{ secret: string }>("/keys", { name, scopes: { project_id: project } });
      setSecret(k.secret);
      touch("keys");
    });
  return (
    <Dialog
      title={secret ? "Copy the key now" : "New key"}
      onClose={onClose}
      footer={
        secret ? (
          <Button kind="main" onClick={onClose}>
            Done
          </Button>
        ) : (
          <>
            <Button kind="quiet" onClick={onClose}>
              Cancel
            </Button>
            <Button kind="main" disabled={!name.trim()} onClick={make}>
              Make the key
            </Button>
          </>
        )
      }
    >
      {secret ? (
        <div className="flex flex-col gap-3 text-sm">
          <p>It is shown only this once. The app keeps nothing but a fingerprint of it.</p>
          <div className="flex items-center gap-2 rounded-lg bg-sunken py-1 pr-1 pl-3">
            <code className="min-w-0 flex-1 break-all select-all">{secret}</code>
            <CopyButton text={secret} label="Copy the key" />
          </div>
        </div>
      ) : (
        <div className="flex flex-col gap-4">
          <Field label="Name" note="So that you know later which program uses it.">
            {(id) => <Input id={id} autoFocus value={name} placeholder="For example: my editor" onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && name.trim() && make()} />}
          </Field>
          <Field label="May it work in a project?" note="Then models that this program asks can use the app's tools there. Whatever would need your yes is refused, because nobody is there to answer.">
            {() => <ProjectPicker project={project} onPick={setProject} empty="No, only answers" />}
          </Field>
        </div>
      )}
    </Dialog>
  );
}

type File = "prompts" | "roles" | "kits" | "benchmarks";
interface Words {
  files: Record<File, { path: string; text: string | null; default: string }>;
  problems: string[];
}
const FILES: [File, string, string][] = [
  ["prompts", "Texts for models", "Everything the app itself says to models. Every text in your version replaces the one with the same name."],
  ["roles", "Roles", "The agents a plan can use. Change one by writing it again with the same id, or add roles of your own."],
  ["kits", "Tool groups", "Which tools go together, and which words in a question bring them along."],
  ["benchmarks", "Tests", "The questions models are tested with and the rules their answers are checked by. Write one again with the same id to change it, or add tests from your own work: they show best what a model can do for you."],
];
function Texts() {
  const { data, error, reload } = useData<Words>("/words", "words");
  const [name, setName] = useState<File>("prompts");
  const [text, setText] = useState<string | null>(null);
  const [problem, setProblem] = useState("");
  useEffect(() => {
    setText(null);
    setProblem("");
  }, [name, data]);
  if (error) return <Trouble error={error} retry={reload} />;
  if (!data) return <Loading />;
  const file = data.files[name];
  const shown = text ?? file.text ?? "";
  const save = async (t: string) => {
    try {
      await put(`/words/${name}`, { text: t });
      toast(t.trim() ? "Saved. It counts from the next question on." : "Back to the app's own.");
    } catch (e) {
      setProblem(asProblem(e).message);
    }
  };
  return (
    <div className="flex flex-col gap-3 p-4">
      <Tabs value={name} onPick={setName} options={FILES.map(([id, n]) => [id, n])} />
      <p className="text-sm text-soft">{FILES.find((f) => f[0] === name)![2]}</p>
      {data.problems.map((p) => (
        <Notice key={p} tone="bad">
          {p}
        </Notice>
      ))}
      {problem && <Notice tone="bad">{problem}</Notice>}
      <TextArea aria-label="Your version" most={520} style={{ minHeight: "9em" }} className="font-mono text-[0.82rem]!" value={shown} placeholder="Nothing changed yet. Copy a part from below, change it here, and save." onChange={(e) => setText(e.target.value)} />
      <div className="flex gap-2">
        <Button kind="main" small disabled={text === null || text === (file.text ?? "")} onClick={() => save(shown)}>
          Save
        </Button>
        {file.text && (
          <Button kind="quiet" small onClick={() => save("")}>
            Back to the app's own
          </Button>
        )}
      </div>
      <Fold title="The app's own">
        <CodeBlock lang="toml" text={file.default} />
      </Fold>
    </div>
  );
}

function Data() {
  const { state, words } = useContext(Here);
  const forget = async (what: string, title: string, text: string) => {
    const yes = await ask({ title, text, yes: "Delete for good", bad: true });
    if (yes !== null) await attempt(() => post("/forget", { what }), "Deleted.");
  };
  return (
    <>
      {!words.length && (
        <div className="flex flex-wrap items-center gap-3 border-b border-line px-4 py-3">
          <div className="min-w-56 flex-1">
            <div className="text-sm">Where everything is kept</div>
            <code className="text-[0.8rem] break-all text-faint select-all">{state.data}</code>
            <div className="max-w-xl text-[0.8125rem] text-faint">To keep it somewhere else, start the app with “--data” and a folder.</div>
          </div>
          <Button small icon={FolderOpen} onClick={() => attempt(() => post("/system/open", { what: "data" }))}>
            Open the folder
          </Button>
        </div>
      )}
      {!words.length && <Backups state={state} />}
      <Number path="data.backup_every_days" label="Make a backup every" unit="days" note="0: never. The app waits for a pause in its work." />
      <Number path="data.keep_backups" label="Keep the newest" unit="backups" note="Of those the app makes by itself. The ones you make stay until you delete them." />
      <Row<string> path="data.backup_folder" label="Where backups go" note="Another drive, or a folder that is copied to the cloud, still has them when this drive breaks.">
        {(value, save) => (
          <span className="flex items-center gap-2">
            <Typed key={value} value={value} label="Where backups go" placeholder="In the app's own folder" onDone={save} className="w-64! font-mono text-[0.8rem]" />
            <Browse small start={value} onPick={save} />
          </span>
        )}
      </Row>
      {!words.length && (
        <div className="flex flex-wrap items-center gap-3 border-b border-line px-4 py-3">
          <div className="min-w-56 flex-1">
            <div className="text-sm">All chats as text</div>
            <div className="max-w-xl text-[0.8125rem] text-faint">A zip file with a text file for each chat and its files beside it. It can be read without this app, but not brought back into it.</div>
          </div>
          <Button small icon={Download} onClick={() => attempt(() => save("/conversations/export", `${state.brand.slug}-chats-${new Date().toLocaleDateString("sv")}.zip`))}>
            Save them
          </Button>
        </div>
      )}
      <Number path="data.keep_chat_days" label="Delete chats that were not used for" unit="days" note="0: never. They go for good, with their files. Pinned chats stay." sure={sureOfOldChats} />
      <Number path="data.keep_run_days" label="Keep the details of finished jobs" unit="days" note="0: for good. The chats and their answers stay." />
      <Number path="data.keep_log_days" label="Keep the log" unit="days" note="The log has times, models and troubles, and never a key." />
      <Pick path="data.log_level" label="What the log says" options={[["error", "Only errors"], ["warn", "Errors and warnings"], ["info", "The usual"], ["debug", "Every request"]]} note="More of it helps to find a fault, and makes the log longer." />
      <Toggle
        path="data.log_words"
        label="Write questions and answers into the log"
        note="Only for finding a fault. While this is off, your words are never in the log."
        sure={async (on) => !on || (await ask({ title: "Write your words into the log?", text: "Every question, answer and file text that goes to a model is then in a plain text file on this computer, until the log is deleted. Switch it off again when you are done.", yes: "Switch it on" })) !== null}
      />
      {!words.length && (
        <div className="flex flex-col gap-2 px-4 py-3">
          <div className="text-sm">Delete</div>
          <div className="flex flex-wrap gap-2">
            <Button small kind="bad" onClick={() => forget("conversations", "Delete all chats?", "Every chat with its answers, jobs and attached files. Projects and their files stay.")}>
              All chats
            </Button>
            <Button small kind="bad" onClick={() => forget("usage", "Delete the usage history?", "The list of all requests and their numbers. What is used of today's allowances stays known, so that you do not run into limits.")}>
              Usage history
            </Button>
            <Button small kind="bad" onClick={() => forget("log", "Delete the log?", "It is only needed to find out why something went wrong.")}>
              Log
            </Button>
          </div>
        </div>
      )}
    </>
  );
}
async function sureOfOldChats(days: number) {
  if (!(days > 0)) return true;
  const n = (await get<{ conversations: number }>(`/forget?days=${Math.round(days)}`).catch(() => null))?.conversations;
  const now = n === undefined ? "" : n === 0 ? "None of your chats is that old today. " : `${n === 1 ? "1 chat is" : `${n} chats are`} that old and will be deleted within a few hours. `;
  return (await ask({ title: `Delete chats that were not used for ${days === 1 ? "a day" : `${days} days`}?`, text: `${now}They go for good, with their files. Pinned chats stay. Backups made before still have them.`, yes: "Delete old chats", bad: true })) !== null;
}
function About() {
  const { state } = useContext(Here);
  const { data: log } = useData<string[]>("/log?lines=400", "log");
  return (
    <div className="flex flex-col gap-4 p-4 text-sm">
      <div className="flex items-center gap-4">
        <Rotor size={44} />
        <div>
          <div className="text-lg font-semibold">
            {state.brand.name} <span className="font-normal text-faint">{state.version}</span>
          </div>
          <div className="text-soft">{state.brand.tagline}</div>
        </div>
      </div>
      <p className="max-w-2xl text-soft">
        {state.brand.about}. Free software under the {state.brand.licence} licence: use it, look into it, change it and pass it on. It comes without any warranty.
      </p>
      <div className="flex flex-wrap gap-x-5 gap-y-1 text-accent [&_a:hover]:underline">
        <Outside href={state.brand.website}>Website</Outside>
        <Outside href={state.brand.source}>Source code</Outside>
        <Outside href={`${state.brand.source}/releases`}>New versions</Outside>
        <Outside href={`${state.brand.source}/issues`}>Report a fault</Outside>
      </div>
      {state.problems.map((p) => (
        <Notice key={p} tone="warn">
          {p}
        </Notice>
      ))}
      <Fold title="Log" note="Useful when something went wrong">
        {log?.length ? (
          <div className="flex flex-col gap-2">
            <div className="flex gap-2">
              <CopyButton text={log.join("\n")} label="Copy the log" />
              <Button small kind="quiet" icon={FolderOpen} onClick={() => attempt(() => post("/system/open", { what: "logs" }))}>
                Open the folder
              </Button>
            </div>
            <pre className="max-h-96 overflow-auto rounded-xl bg-sunken p-3 text-[0.75rem] leading-relaxed">{log.join("\n")}</pre>
          </div>
        ) : (
          <p className="text-faint">Empty.</p>
        )}
      </Fold>
      <Fold title="Work of other people in this app" note="Names and licences">
        <Licences />
      </Fold>
    </div>
  );
}
/** Half a megabyte of licence texts, loaded only when somebody wants to read them. */
function Licences() {
  const [text, setText] = useState("");
  if (text) return <pre className="max-h-96 overflow-auto rounded-xl bg-sunken p-3 text-[0.75rem] leading-relaxed whitespace-pre-wrap">{text}</pre>;
  return (
    <Button small onClick={() => attempt(async () => setText(await (await fetch("/licences.txt")).text()))}>
      Show them
    </Button>
  );
}

const SECTIONS: [string, string, () => ReactNode, string][] = [
  ["general", "General", General, ""],
  ["look", "Look", LookPart, ""],
  ["costs", "Costs", Costs, "The app never uses anything that is not proven to be free. Here you say what that means for you."],
  ["choosing", "Choosing models", Choosing, "How the app picks a model when you do not pick one yourself."],
  ["agents", "Agents", Agents, "Limits for Deep Work, Coding and Consensus, so that a job cannot run away with your allowance."],
  ["memory", "Long chats", Memory, "What a model gets to read with every question."],
  ["tools", "Tools", ToolPart, ""],
  ["network", "Network", Network, ""],
  ["benchmarks", "Benchmarks", Bench, "Tests use the same free allowances as you do. Here you say how much of them."],
  ["api", "Other programs", Api, ""],
  ["texts", "Texts and roles", Texts, "For people who like to tune: the words behind the app."],
  ["data", "Data", Data, "Everything is kept on this computer. A provider only gets what its model has to read for the answer: your question, the chat so far, and the files and pages that belong to it."],
  ["about", "About", About, ""],
];

export default function Settings({ state }: { state: State }) {
  const place = usePlace();
  const [text, setText] = useState("");
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const shown = SECTIONS.find((s) => s[0] === place.parts[1]) ?? SECTIONS[0];
  const list = words.length ? SECTIONS.filter((s) => !["texts", "about"].includes(s[0])) : [shown];
  return (
    <Here.Provider value={{ state, words }}>
      <Page title="Settings" actions={<Search value={text} onChange={setText} placeholder="Search settings" className="w-60" />}>
        <div className="flex gap-8 max-md:flex-col">
          <nav aria-label="Settings" className="flex shrink-0 gap-0.5 max-md:flex-wrap md:w-40 md:flex-col">
            {SECTIONS.map(([id, name]) => (
              <a
                key={id}
                href={`/settings/${id}`}
                aria-current={!words.length && id === shown[0] ? "page" : undefined}
                onClick={(e) => {
                  e.preventDefault();
                  setText("");
                  go(`/settings/${id}`);
                }}
                className={cx("rounded-lg px-3 py-1.5 text-sm no-underline", !words.length && id === shown[0] ? "bg-tint font-medium text-accent" : "text-soft hover:bg-sunken hover:text-text")}
              >
                {name}
              </a>
            ))}
          </nav>
          <div className="flex min-w-0 flex-1 flex-col gap-6">
            {list.map(([id, name, Part, about]) => (
              <section key={id} className={cx(words.length > 0 && "not-has-[[data-row]]:hidden")}>
                <h2 className="text-base">{name}</h2>
                {about && !words.length && <p className="mt-0.5 text-sm text-soft">{about}</p>}
                <Card className="mt-3">
                  <Part />
                </Card>
              </section>
            ))}
            {words.length > 0 && (
              <div className="hidden [:not(:has([data-row]))>&]:block">
                <Empty title="No setting has these words" />
              </div>
            )}
          </div>
        </div>
      </Page>
    </Here.Provider>
  );
}
