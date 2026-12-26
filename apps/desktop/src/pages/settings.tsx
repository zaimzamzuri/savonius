import { ArrowDown, ArrowUp, Download, FolderOpen, RotateCcw, X } from "lucide-react";
import { type ReactNode, createContext, useContext, useEffect, useMemo, useRef, useState } from "react";
import { asProblem, far, get, post, put, save } from "../lib/api";
import { useData } from "../lib/data";
import { CodeBlock, Outside } from "../lib/markdown";
import { go, usePlace } from "../lib/route";
import { MODES, change, useModels, useTools } from "../lib/state";
import { CTRL } from "../lib/system";
import type { Mode, State } from "../lib/types";
import { languages, useVoice } from "../lib/voice";
import { Badge, Button, Card, CopyButton, Empty, Fold, IconButton, Input, Link, Loading, Notice, Page, Search, Segments, Select, Switch, Tabs, TextArea, Trouble, ask, attempt, cx, toast } from "../ui";
import { Browse } from "../ui/folder";
import { Rotor } from "../ui/rotor";
import { Versions } from "../update";
import { Apis, baseOf } from "./apis";
import { Backups } from "./backups";
import { Microphones, Speakers, VoiceModels } from "./voice";
import { WebSearch } from "./web-search";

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
    <span className="flex min-w-0 items-center gap-2">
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
    <Pick path="look.send_with" label="Send a message with" options={[["enter", "Enter"], ["ctrl_enter", `${CTRL}+Enter`]]} note="The other one makes a new line." />
    <Toggle path="look.show_thinking" label="Show that a model is thinking" note="A small line with how much it has thought so far. The thoughts themselves are not kept." />
    <Toggle path="data.practice" label="Practice answers" note="While no real account is connected, simple rules on this computer answer, so that you can try everything. They are always marked as practice." />
    {useContext(Here).state.desktop && (
      <>
        <Toggle path="desktop.stay" label="Keep going in the background" note="When the window is closed, jobs, tool servers and the local API go on. An icon beside the clock brings the window back." />
        <Toggle path="desktop.call" label="Call me" note="Its sign in the taskbar or in the Dock moves when a job is done or has a question while you are in another window." />
        <Toggle path="desktop.autostart" label="Start when I sign in" note="In the background, only with the icon beside the clock." />
        <Toggle path="desktop.awake" label="Stay awake while it works" note="The computer does not fall asleep in the middle of an answer, a download or a test. The screen may still go dark." />
      </>
    )}
    <Toggle path="desktop.look_for_updates" label="Look for new versions" note="Asks GitHub once a day whether there is a newer version, and says nothing about you. Nothing is installed before you click on it." />
  </>
);
function LookPart() {
  return (
    <>
      <Pick path="look.theme" label="Theme" options={[["system", far ? "Like the device" : "Like the system"], ["light", "Light"], ["dark", "Dark"]]} />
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
      <Toggle path="look.reduce_motion" label="Less movement" note={`Follows ${far ? "the device" : "the system"} by itself. Switch it on to have less here anyway.`} />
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
      <Pick
        path="routing.own_computers"
        label="Models on your own computers"
        note="When the app takes them by itself. They cost nothing and need no internet, but your computer does the work."
        options={[["last", "When the free ones elsewhere are used up"], ["mixed", "Like all others"], ["first", "Before all others"], ["never", "Only when I pick one"]]}
      />
      <Names path="routing.prefer" ordered label="Providers you like" note="A little push for them, best first. Not a promise: a used-up provider is still left out." options={providers} add="Add a provider" />
      <Names path="routing.avoid" label="Leave out" note="Providers or model lines that are never picked by themselves. You can still pick them by hand." options={[...providers, ...families]} add="Add a provider or model line" />
      <Number path="routing.reserve" part label="Kept for hard tasks" note="This part of a strong model's small allowance is only used for hard tasks." />
      <Number path="routing.guess_weight" label="Trust in the starting guess" unit="tests" note="After this many of your own test results, they count as much as the guess about a model." />
      <Number path="routing.max_attempts" label="Models to try" unit="at most" note="When one does not answer, the next one is asked." />
      <Number path="routing.max_wait_seconds" label="Wait for a short limit" unit="seconds" note="If every model has just reached its limit per minute, the app waits this long before it gives up." />
      <Number path="routing.per_account" label="Requests at the same time" unit="per account" note="Used where a provider does not say how many it allows." />
      <Aside>
        Your own marks for a model are on the <Link to="/models">Models page</Link>: open a model there. Which of your PCs does what is on the page <Link to="/pcs/work">My PCs</Link>.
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
    <Toggle path="agents.keep_going" label="Finish the plan" note="A model that stops while its own plan still has open steps is asked once to go on, or to say why not. That takes one more request." />
  </>
);
const Memory = () => (
  <>
    <Number path="context.fill" part label="Fill a model's window up to" note="The rest is a safety margin, because every model counts tokens a little differently." />
    <Number path="context.answer_tokens" label="Room for the answer" unit="tokens" />
    <Number path="context.summarize_above" label="Sum up older messages above" unit="tokens" note="Long chats cost a lot of allowance with every question. The oldest part is then sent as a summary. Nothing is deleted." />
    <Toggle path="context.retrieve" label="Add fitting parts of the project" note="Looks through the files and notes of the project for what matches your question. This happens on your computer." />
    <Number path="context.retrieve_tokens" label="At most" unit="tokens" note="For these added parts." />
    <Toggle path="context.read_once" label="Local models read everything only once" note="What a model on your own computers has read stays as it is, and only what is new comes on top. That makes long chats and jobs faster. Switch it off for a server that reads every request from the start anyway." />
  </>
);
const BrainPart = () => (
  <>
    <Pick
      path="brain.learn"
      label="Learn by itself"
      note="When a chat has come to rest, a free model writes down what is worth knowing later. That takes one small request."
      options={[["all", "From all chats"], ["jobs", "Only from work with tools and in projects"], ["off", "Never"]]}
    />
    <Pick path="brain.ask" label="Wait for my OK" note="A web page or a file from elsewhere can hide instructions. Notes from such chats wait until you have read them." options={[["outside", "When something from elsewhere was read"], ["all", "Always"]]} />
    <Number path="brain.tokens" label="Room for notes" unit="tokens" note="The most of them that go along with a question. 0: none." />
    <Toggle path="brain.meaning" label="Find by meaning" note="Finds notes, and places in projects that want it, also when they use other words or another language. A small model on your computer does that. You get it on the Brain page." />
    <Aside>
      The notes are on the <Link to="/brain">Brain page</Link>, with export and import. Learning can also be switched off for a single project, in its settings.
    </Aside>
  </>
);
function ToolPart() {
  const found = useTools().data?.browser;
  const { state, words } = useContext(Here);
  return (
    <>
      <Number path="tools.command_seconds" label="Time for one command" unit="seconds" />
      <Number path="tools.output_kb" label="Output that a model sees" unit="kilobytes" note="Longer output is kept as a file, and the model gets the beginning and the end." />
      <Number path="skills.tokens" label="Room for the list of skills" unit="tokens" note="Models read what each skill is for. If that takes more than this, it gets shorter, and the names stay. 0: only the names." />
      <Row<string[]> path="tools.hosts" wide label="Web pages without asking" note="Agents may read these and also click there. One name in each line. *.example.com stands for all names below it, and localhost:3000 for a program you are building. Any other page asks you first.">
        {(value, save) => <Draft key={value.join()} value={value.join("\n")} label="Web pages without asking" rows={2} placeholder={"docs.python.org\n*.wikipedia.org\nlocalhost:3000"} onDone={(t) => save(t.split(/\s+/).filter(Boolean))} />}
      </Row>
      {words.every((w) => "web search tavily key free searches".includes(w)) && <WebSearch />}
      <Text path="tools.search_url" label="Your own search server" placeholder="https://…" note="The address of a SearXNG server, for example one on your own computer. It works beside Tavily or without it." />
      {state.settings.tools.search_url && <Pick path="tools.search_first" label="Search the web with" note="If the first one cannot answer, the other one is asked." options={[["tavily", "Tavily first"], ["own", "My own server first"]]} />}
      <Text path="tools.browser" label="Browser for agents" placeholder={found ?? ""} note="Empty: the first that is found. Edge, Chrome and browsers built like them work. The live view uses it too. Both get an empty profile that is deleted afterwards, never yours." />
      <Toggle path="tools.watch_files" label="Notice what commands change" note="Looks at the files of a project before and after a command runs there, so that its changes can be taken back, too." />
      <Toggle path="tools.live_reload" label="Load the live view again by itself" note="When files of the project have changed, and not while you type in it." />
      {state.admin.here !== "none" && (
        <>
          <Toggle path="tools.admin_ask" label="Agents may ask for administrator rights" note="When Windows refuses something without them. You see every such command and decide, and Windows asks you once for each chat. Off: only in a chat where you have switched them on yourself, with the shield above the messages." />
          <Number path="tools.admin_minutes" label="Administrator rights end after" unit="minutes" note="Without use. 0: only when you switch them off, or close the app." />
        </>
      )}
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

function Api() {
  const { state, words } = useContext(Here);
  const base = `${baseOf(state)}/v1`;
  return (
    <>
      {state.desktop && (
        <Toggle
          path="desktop.terminal"
          label="Use it in a terminal"
          note={<>Puts the command <code>{state.brand.slug}</code> into every new terminal, for example <code>{state.brand.slug} ask "What is new in this folder?" --project .</code></>}
        />
      )}
      <Toggle path="api.on" label="Open for other programs" note="Editors, scripts, agents and chat programs that speak OpenAI's or Anthropic's format can then use all your free models and the ones on your PCs. Other AIs, such as Claude Code, can hand in whole jobs over MCP." />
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
      {!words.length && <Apis state={state} />}
      <Number path="api.port" label="Port" />
      <Number path="api.requests_per_minute" label="Requests a minute for one key" />
      <Toggle
        path="api.network"
        label="Also for other computers on your network"
        note="Off: only programs on this computer can reach it."
        sure={async (on) => !on || (await ask({ title: "Open it to your network?", text: "Every computer and phone in the same network can then try to connect. They still need a key. Your system may ask you about its firewall.", yes: "Open it" })) !== null}
      />
    </>
  );
}

type File = "prompts" | "roles" | "kits" | "benchmarks" | "ums";
interface Words {
  files: Record<File, { path: string; text: string | null; default: string }>;
  problems: string[];
}
const FILES: [File, string, string][] = [
  ["prompts", "Texts for models", "Everything the app itself says to models. Every text in your version replaces the one with the same name."],
  ["roles", "Roles", "The agents a plan can use. Change one by writing it again with the same id, or add roles of your own."],
  ["kits", "Tool groups", "Which tools go together, and which words in a question bring them along."],
  ["benchmarks", "Tests", "The questions models are tested with and the rules their answers are checked by. Write one again with the same id to change it, or add tests from your own work: they show best what a model can do for you."],
  ["ums", "Ums", "The sounds people make while they think, for each language. The video editor cuts them out and leaves them out of subtitles."],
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
          {!far && (
            <Button small icon={FolderOpen} onClick={() => attempt(() => post("/system/open", { what: "data" }))}>
              Open the folder
            </Button>
          )}
        </div>
      )}
      {!words.length && <Backups state={state} />}
      <Number path="data.backup_every_days" label="Make a backup every" unit="days" note="0: never. The app waits for a pause in its work." />
      <Number path="data.keep_backups" label="Keep the newest" unit="backups" note="Of those the app makes by itself. The ones you make stay until you delete them." />
      <Row<string> path="data.backup_folder" label="Where backups go" note="Another drive, or a folder that is copied to the cloud, still has them when this drive breaks.">
        {(value, save) => (
          <span className="flex max-w-full items-center gap-2">
            <Typed key={value} value={value} label="Where backups go" placeholder="In the app's own folder" onDone={save} className="w-64! min-w-0 font-mono text-[0.8rem]" />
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
      <Number path="data.keep_run_days" label="Keep the details of finished jobs" unit="days" note="0: for good. The chats and their answers stay. Answers for other programs go when none has used them for so long." />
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
        <Outside href={`${state.brand.source}/releases`}>All versions</Outside>
        <Outside href={`${state.brand.source}/issues`}>Report a fault</Outside>
      </div>
      <Versions state={state} />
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
              {!far && (
                <Button small kind="quiet" icon={FolderOpen} onClick={() => attempt(() => post("/system/open", { what: "logs" }))}>
                  Open the folder
                </Button>
              )}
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

const ThisPc = () => (
  <>
    <Number path="local.idle_minutes" label="Take a model out of the memory after" unit="minutes" note="When nobody asked it anything for so long. The next question brings it back. 0: it stays until you stop it." />
    <Number path="local.optimize_minutes" label="Time for Optimize" unit="minutes" note="The most it takes for one model. With more time it can try more." />
    <Aside>
      The models, their folder and llama.cpp are on the page <Link to="/pcs">My PCs</Link>, and so is letting this computer help another PC. When the app takes these models by itself is under <Link to="/settings/choosing">Choosing models</Link>.
    </Aside>
  </>
);

function VoicePart() {
  const { state, words } = useContext(Here);
  const { data: v, error, reload } = useVoice();
  if (!v) return words.length ? null : error ? <Trouble error={error} retry={reload} /> : <Loading />;
  const model = (id: string) => v.models.find((m) => m.id === id);
  return (
    <>
      {!words.length && <VoiceModels v={v} />}
      <Pick path="voice.language" label="You speak" note="Short words are understood better when this is set." options={[["", "Several languages, it finds out by itself"], ...languages(model(v.listens)?.languages ?? [])]} />
      <Row<string> path="voice.microphone" label="Microphone">
        {(value, save) => <Microphones value={value} desktop={state.desktop} onPick={save} />}
      </Row>
      <Pick path="voice.aloud" label="Read answers aloud" note="At any other time the loudspeaker below an answer reads it." options={[["speaking", "While the microphone is on"], ["always", "Always"], ["never", "Never"]]} />
      <Row<string> path="voice.speaker" label="Voice">
        {(value, save) => <Speakers v={v} value={value} onPick={save} />}
      </Row>
      {model(v.reads)?.speed && <Number path="voice.speed" label="Speed of the voice" unit="times" note="From 0.5 to 2. At 1 it speaks as it was made." />}
    </>
  );
}

const SECTIONS: [string, string, () => ReactNode, string][] = [
  ["general", "General", General, ""],
  ["look", "Look", LookPart, ""],
  ["costs", "Costs", Costs, "The app never uses anything that is not proven to be free. Here you say what that means for you."],
  ["choosing", "Choosing models", Choosing, "How the app picks a model when you do not pick one yourself."],
  ["this-pc", "This computer", ThisPc, "For models that run on this computer."],
  ["voice", "Voice", VoicePart, "Speak instead of typing, and have the answers read aloud. Both happen on your own computer: your voice goes nowhere else, and only the text goes to the model that you use."],
  ["agents", "Agents", Agents, "Limits for Deep Work, Coding and Consensus, so that a job cannot run away with your allowance."],
  ["memory", "Long chats", Memory, "What a model gets to read with every question."],
  ["brain", "Brain", BrainPart, "What the app keeps from one chat for the next."],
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
