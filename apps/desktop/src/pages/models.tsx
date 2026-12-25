import { ArrowDownUp, Brain, Braces, Eye, MessageSquare, Scale, SlidersHorizontal, Wrench } from "lucide-react";
import { type ReactNode, useMemo, useState } from "react";
import { patch } from "../lib/api";
import { useData } from "../lib/data";
import { brief, compact, day, number, percent, plural, took, until, when } from "../lib/format";
import { Outside } from "../lib/markdown";
import { go, usePlace } from "../lib/route";
import { atHome, change } from "../lib/state";
import type { Capabilities, Mark, Model, State } from "../lib/types";
import { Badge, Button, Card, Dialog, Dot, Empty, Link, Loading, Meter, Notice, Page, Search, Select, Switch, type Tone, Trouble, attempt, cx, toast } from "../ui";
import { Levels } from "./chat/inspector";
import { PrivacyBadge } from "./providers";

export const KINDS: [string, string][] = [
  ["chat", "Conversation"],
  ["coding", "Code"],
  ["reasoning", "Reasoning"],
  ["writing", "Writing"],
  ["extraction", "Finding facts in text"],
  ["vision", "Pictures"],
  ["review", "Checking work"],
  ["tool_agent", "Using tools"],
  ["orchestration", "Planning"],
];

type Sort = "fit" | "name" | "window" | "left" | "speed" | "provider";

const mark = (m: Model, kind: string) => m.marks?.[kind]?.mark ?? 0;
const reliability = (m: Model) => (m.record && m.record.requests >= 3 ? m.record.succeeded / m.record.requests : null);

function sorted(list: Model[], by: Sort, kind: string): Model[] {
  const value: Record<Sort, (m: Model) => number | string> = {
    fit: (m) => -mark(m, kind),
    left: (m) => -(m.left ?? (m.ready ? 0.5 : -1)),
    speed: (m) => -(m.record?.tokens_per_second ?? 0),
    window: (m) => -(m.caps.context_window ?? 0),
    provider: (m) => m.provider,
    name: (m) => m.name.toLowerCase(),
  };
  const v = value[by];
  return [...list].sort((a, b) => {
    const [x, y] = [v(a), v(b)];
    return Number(b.ready) - Number(a.ready) || (x < y ? -1 : x > y ? 1 : a.name.localeCompare(b.name));
  });
}

function Ability({ on, icon: Glyph, name }: { on: boolean | null; icon: typeof Eye; name: string }) {
  if (!on) return null;
  return <Glyph size={14} role="img" aria-label={name} data-tip={name} />;
}

function Row({ m, kind, chosen, onChoose, onOpen }: { m: Model; kind: string; chosen: boolean; onChoose: () => void; onOpen: () => void }) {
  const tone: Tone = m.ready ? "good" : m.costs || m.suspended ? "bad" : m.later ? "warn" : "plain";
  const good = reliability(m);
  const opinion = m.marks?.[kind];
  return (
    <tr className={cx("lazy border-b border-line last:border-0 hover:bg-sunken/60", !m.ready && "text-soft")}>
      <td className="w-9 py-2 pl-3">
        <input type="checkbox" className="accent-accent" checked={chosen} disabled={!m.ready} onChange={onChoose} aria-label={`Compare ${m.name} at ${m.provider}`} />
      </td>
      <td className="py-2 pr-3">
        <button type="button" onClick={onOpen} className="block max-w-88 text-left">
          <span className="flex items-center gap-2">
            <Dot tone={tone} label={m.ready ? "ready" : (m.reasons[0] ?? "not ready")} />
            <span className="truncate text-sm font-medium text-text hover:underline">{m.name}</span>
            {m.simulated && <Badge tone="warn">practice</Badge>}
            {m.costs && <Badge tone="bad">costs money</Badge>}
            {m.promotion_ends_at && <Badge tone="warn" tip={`Free until ${day(m.promotion_ends_at)}`}>until {day(m.promotion_ends_at)}</Badge>}
          </span>
          <span className="block truncate pl-4 text-[0.8rem] text-faint">
            {m.provider}
            {!m.ready && ` · ${m.at ? `back ${until(m.at)}` : (m.reasons[0] ?? "not ready")}`}
          </span>
        </button>
      </td>
      <td className="px-3 py-2">
        {opinion && (
          <span className="flex items-center gap-2 text-[0.8rem] text-faint tabular-nums" data-tip={`${Math.round(opinion.mark * 100)} of 100. ${origin(opinion)[1]}`}>
            <span className="h-1.5 w-14 overflow-hidden rounded-full bg-sunken">
              <span className={cx("block h-full rounded-full", opinion.measured >= 0.5 ? "bg-accent" : "bg-strong")} style={{ width: percent(opinion.mark) }} />
            </span>
            {Math.round(opinion.mark * 100)}
          </span>
        )}
      </td>
      <td className="px-3 py-2">
        <span className="flex gap-1.5 text-faint">
          <Ability on={m.caps.input.includes("image")} icon={Eye} name="Sees pictures" />
          <Ability on={m.caps.tools} icon={Wrench} name="Uses tools" />
          <Ability on={m.caps.reasoning} icon={Brain} name="Thinks before it answers" />
          <Ability on={m.caps.structured_output} icon={Braces} name="Answers in a fixed format" />
        </span>
      </td>
      <td className="px-3 py-2 text-right text-[0.8375rem] tabular-nums">{m.caps.context_window ? compact(m.caps.context_window) : "?"}</td>
      <td className="px-3 py-2 text-right text-[0.8375rem] tabular-nums">{m.record?.tokens_per_second ? number(Math.round(m.record.tokens_per_second)) : "–"}</td>
      <td className="px-3 py-2 text-right text-[0.8375rem] tabular-nums">{good === null ? "–" : percent(good)}</td>
      <td className="w-32 px-3 py-2">
        {m.left !== null && !m.costs && (
          <span className="flex items-center gap-2 text-[0.8rem] tabular-nums">
            <Meter left={m.left} label={`${percent(m.left)} left`} className="flex-1" />
            {percent(m.left)}
          </span>
        )}
      </td>
      <td className="py-2 pr-3">
        <Switch hideLabel label={`Use ${m.name} at ${m.provider}`} on={m.enabled && !m.costs} disabled={m.costs} onChange={(enabled) => attempt(() => patch("/models", { id: m.id, enabled }))} />
      </td>
    </tr>
  );
}

const Block = ({ title, children }: { title: string; children: ReactNode }) => (
  <section>
    <h3 className="mb-1.5 text-[0.8125rem] text-soft">{title}</h3>
    {children}
  </section>
);

type Known = "tools" | "structured_output" | "json_mode" | "reasoning";
const ABILITIES: [Known, string][] = [["tools", "Uses tools"], ["reasoning", "Thinks before it answers"], ["structured_output", "Answers in a fixed format"], ["json_mode", "Answers in JSON"]];

export function ModelDialog({ m, state, onClose }: { m: Model; state: State; onClose: () => void }) {
  const [caps, setCaps] = useState<Capabilities>(m.caps);
  const mine = state.settings.routing.ratings[m.family] ?? {};
  const act = (what: Record<string, unknown>, done: string) => attempt(() => patch("/models", { id: m.id, ...what }), done);
  const changed = JSON.stringify(caps) !== JSON.stringify(m.caps);
  return (
    <Dialog
      title={m.name}
      width="46rem"
      onClose={onClose}
      footer={
        <>
          <Button icon={SlidersHorizontal} disabled={!m.ready} onClick={() => go(`/playground?models=${encodeURIComponent(m.id)}`)}>
            Playground
          </Button>
          <Button kind="main" icon={MessageSquare} disabled={!m.ready} onClick={() => go(`/chat?model=${encodeURIComponent(m.id)}`)}>
            Use in a chat
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-5">
        <div className="flex flex-wrap items-center gap-2 text-sm">
          <span className="text-soft">{m.provider}</span>
          <code className="text-[0.8rem] text-faint">{m.upstream_id}</code>
          <Badge tone={m.free ? "good" : m.costs ? "bad" : "plain"}>{m.class_label}</Badge>
          <PrivacyBadge privacy={m.privacy} />
        </div>
        {!m.ready && (
          <Notice
            tone={m.costs || m.suspended ? "bad" : "warn"}
            action={
              m.suspended ? (
                <Button small onClick={() => act({ clear_suspension: true }, "It may be used again.")}>
                  I have checked it
                </Button>
              ) : (
                m.later && (
                  <Button small onClick={() => act({ wake: true }, "It may try again.")}>
                    Try it now
                  </Button>
                )
              )
            }
          >
            {m.reasons.map((r) => (
              <div key={r}>{r}</div>
            ))}
            {m.at && <div className="text-soft">Back {until(m.at)}.</div>}
          </Notice>
        )}
        {m.note && <Notice>{m.note}</Notice>}
        <div className="grid gap-x-8 gap-y-5 sm:grid-cols-2">
          <Block title="Free allowance">
            <Levels levels={m.levels} home={atHome(m)} />
          </Block>
          <Block title="Price">
            <p className="text-sm">
              {atHome(m) ? "Nobody charges for it" : m.free ? "Free for you, proven by " : m.costs ? "Costs money: " : "Not proven to be free. "}
              {m.costs
                ? Object.entries(m.prices)
                    .filter(([, v]) => v > 0)
                    .map(([k, v]) => `${k} $${number(v)}`)
                    .join(", ") + " per million tokens"
                : !atHome(m) && m.price_url && <Outside href={m.price_url}>the provider's page</Outside>}
              {!atHome(m) && m.price_checked_at && <span className="text-faint">, read {when(m.price_checked_at)}</span>}
            </p>
            {m.scarce && <p className="mt-1 text-[0.8125rem] text-faint">A strong model with a small allowance. The last quarter of it is kept for hard tasks.</p>}
          </Block>
          <Block title="What it can do">
            <dl className="mb-2 grid grid-cols-2 gap-y-0.5 text-[0.8375rem] [&>dd]:text-right [&>dt]:text-soft">
              <dt>Reads up to</dt>
              <dd>{m.caps.context_window ? `${brief(m.caps.context_window)} tokens` : "not known"}</dd>
              <dt>Writes up to</dt>
              <dd>{m.caps.max_output ? `${brief(m.caps.max_output)} tokens` : "not known"}</dd>
              <dt>Takes</dt>
              <dd>{m.caps.input.join(", ") || "text"}</dd>
            </dl>
            <div className="flex flex-col gap-1.5">
              {ABILITIES.map(([k, name]) => (
                <Switch key={k} on={caps[k] === true} label={name} note={caps[k] === null ? "The provider does not say." : undefined} onChange={(on) => setCaps({ ...caps, [k]: on })} />
              ))}
            </div>
            {changed && (
              <div className="mt-2 flex gap-2">
                <Button small kind="main" onClick={() => act({ caps }, "Saved. The router goes by what you say.")}>
                  Save
                </Button>
                <Button small kind="quiet" onClick={() => setCaps(m.caps)}>
                  Undo
                </Button>
              </div>
            )}
            <button type="button" className="mt-2 text-[0.8125rem] text-faint hover:underline touch:py-2" onClick={() => act({ caps: null }, "Back to what the provider says.")}>
              Back to what the provider says
            </button>
          </Block>
          <Block title="Last two weeks here">
            {m.record ? (
              <dl className="grid grid-cols-2 gap-y-0.5 text-[0.8375rem] [&>dd]:text-right [&>dd]:tabular-nums [&>dt]:text-soft">
                <dt>Requests</dt>
                <dd>{number(m.record.requests)}</dd>
                <dt>Worked</dt>
                <dd>{percent(m.record.succeeded / Math.max(1, m.record.requests))}</dd>
                <dt>First word after</dt>
                <dd>{m.record.first_token_ms ? took(m.record.first_token_ms) : "–"}</dd>
                <dt>Speed</dt>
                <dd>{m.record.tokens_per_second ? `${number(Math.round(m.record.tokens_per_second))} tokens/s` : "–"}</dd>
              </dl>
            ) : (
              <p className="text-[0.8375rem] text-faint">Not used yet.</p>
            )}
            {m.last_error?.message && (
              <p className="mt-2 text-[0.8125rem] text-soft">
                Last problem: {m.last_error.message}
                {m.last_error.at && <span className="text-faint"> ({when(m.last_error.at)})</span>}
              </p>
            )}
          </Block>
        </div>
        <Block title="How good it is at what, from 0 to 100">
          <p className="mb-2 text-[0.8125rem] text-faint">
            The router goes by these marks. They start as a guess and give way to what the <Link to="/benchmarks">benchmarks</Link> measure on your computer. Move one if you know better: it then holds for {m.family} at every provider.
          </p>
          <div className="grid gap-x-8 gap-y-1.5 sm:grid-cols-2">
            {KINDS.map(([kind, name]) => (
              <Rating key={kind} name={name} mark={m.marks?.[kind]} mine={mine[kind]} onChange={(v) => attempt(() => change({ routing: { ratings: { [m.family]: v === null && Object.keys(mine).length <= 1 ? null : { [kind]: v } } } } as never))} />
            ))}
          </div>
        </Block>
      </div>
    </Dialog>
  );
}

/** Where a mark comes from: one word for the row, and the whole story. */
const SOURCES: Record<string, [string, string]> = {
  "measured here": ["measured", "Measured on this computer"],
  "measured at another provider": ["elsewhere", "The same model was measured at another provider"],
  "your rating": ["yours", "Your own rating"],
  "starting guess": ["guess", "A careful guess until it is tested"],
};
const origin = (mark: Mark | undefined) => {
  const [word, story] = SOURCES[mark?.source ?? ""] ?? SOURCES["starting guess"];
  return [word, mark?.tests ? `${story}: ${plural(mark.tests, "test")}, ${percent(mark.measured)} of the mark` : story] as const;
};

function Rating({ name, mark, mine, onChange }: { name: string; mark: Mark | undefined; mine: number | undefined; onChange: (v: number | null) => void }) {
  const [held, setHeld] = useState<number | null>(null);
  const value = held ?? Math.round((mine ?? mark?.mark ?? 0) * 100);
  const done = () => {
    if (held !== null) onChange(held / 100);
    setHeld(null);
  };
  return (
    <label className="grid grid-cols-[9.5rem_1fr_1.8rem_auto] items-center gap-2 text-[0.8375rem]">
      <span className="truncate">{name}</span>
      <input type="range" min={0} max={100} className="min-w-0 accent-accent touch:h-8" value={value} onChange={(e) => setHeld(Number(e.target.value))} onPointerUp={done} onKeyUp={done} onBlur={done} />
      <span className="text-right tabular-nums">{value}</span>
      {mine !== undefined ? (
        <button type="button" className="w-14 text-left text-[0.75rem] text-accent hover:underline" onClick={() => onChange(null)} data-tip="Back to the app's own mark">
          yours ✕
        </button>
      ) : (
        <span className="w-14 text-[0.75rem] text-faint" data-tip={origin(mark)[1]}>
          {origin(mark)[0]}
        </span>
      )}
    </label>
  );
}

export default function Models({ state }: { state: State }) {
  const place = usePlace();
  const [paid, setPaid] = useState(false);
  const { data, error, reload } = useData<Model[]>(paid ? "/models?all=true" : "/models", "models", "providers", "usage", "settings");
  const [text, setText] = useState("");
  const provider = place.query.get("provider") ?? "";
  const [kind, setKind] = useState("chat");
  const [sort, setSort] = useState<Sort>("fit");
  const [need, setNeed] = useState<string[]>([]);
  const [only, setOnly] = useState(false);
  const [shown, setShown] = useState<string | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  const all = data ?? [];
  const providers = useMemo(() => [...new Map(all.map((m) => [m.provider_id, m.provider]))] as [string, string][], [data]);
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const list = useMemo(() => {
    const has: Record<string, (m: Model) => boolean | null> = {
      vision: (m) => m.caps.input.includes("image"),
      tools: (m) => m.caps.tools,
      reasoning: (m) => m.caps.reasoning,
      format: (m) => m.caps.structured_output,
      long: (m) => (m.caps.context_window ?? 0) >= 200_000,
    };
    const found = all.filter(
      (m) => (!provider || m.provider_id === provider) && (!only || m.ready) && need.every((n) => has[n](m)) && words.every((w) => `${m.name} ${m.upstream_id} ${m.family} ${m.provider}`.toLowerCase().includes(w)),
    );
    return sorted(found, sort, kind);
  }, [data, provider, only, need, text, sort, kind]);
  const open = all.find((m) => m.id === shown);
  const ready = all.filter((m) => m.ready).length;
  const toggle = (what: string) => setNeed((n) => (n.includes(what) ? n.filter((x) => x !== what) : [...n, what]));
  return (
    <Page
      wide
      title="Models"
      about={data ? `${ready} of ${plural(all.filter((m) => !m.costs).length, "free model")} can answer now. The same model at two providers is listed twice, because each has its own allowance.` : undefined}
      actions={
        <Button
          icon={Scale}
          disabled={chosen.length < 2}
          tip={chosen.length < 2 ? "Tick two to four models first" : undefined}
          onClick={() => go(`/playground?models=${chosen.map(encodeURIComponent).join(",")}`)}
        >
          Compare{chosen.length > 0 && ` (${chosen.length})`}
        </Button>
      }
    >
      <div className="flex flex-wrap items-center gap-2">
        <Search value={text} onChange={setText} placeholder="Search models" className="w-60" />
        <Select aria-label="Provider" className="w-auto" value={provider} options={[["", "All providers"], ...providers]} onPick={(p) => go(p ? `/models?provider=${p}` : "/models", true)} />
        <Select aria-label="Task" className="w-auto" value={kind} options={KINDS.map(([k, n]) => [k, `For: ${n.toLowerCase()}`])} onPick={setKind} />
        <div className="flex flex-wrap gap-1.5" role="group" aria-label="Abilities">
          {[["vision", "Pictures"], ["tools", "Tools"], ["reasoning", "Reasoning"], ["format", "Fixed format"], ["long", "Long text"]].map(([k, n]) => (
            <button
              key={k}
              type="button"
              aria-pressed={need.includes(k)}
              onClick={() => toggle(k)}
              className={cx("h-7 rounded-full border px-3 text-[0.8125rem] transition-colors", need.includes(k) ? "border-accent bg-tint text-accent" : "border-strong text-soft hover:bg-sunken")}
            >
              {n}
            </button>
          ))}
        </div>
        <span className="ml-auto flex items-center gap-4">
          <Switch on={only} onChange={setOnly} label="Ready now" />
          <Switch on={paid} onChange={setPaid} label="Show paid ones" />
        </span>
      </div>
      {error && <Trouble error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && (
        <Card className="overflow-x-auto">
          <table className="w-full text-left">
            <thead>
              <tr className="border-b border-line text-[0.78rem] text-faint [&>th]:py-2 [&>th]:font-medium">
                <th className="pl-3">
                  <span className="sr-only">Compare</span>
                </th>
                <Head on={sort === "name"} onClick={() => setSort(sort === "name" ? "provider" : "name")}>
                  Model
                </Head>
                <Head on={sort === "fit"} onClick={() => setSort("fit")} className="px-3">
                  {KINDS.find((k) => k[0] === kind)?.[1]}
                </Head>
                <th className="px-3">Can</th>
                <Head right on={sort === "window"} onClick={() => setSort("window")} className="px-3" tip="Tokens it can read at once">
                  Reads
                </Head>
                <Head right on={sort === "speed"} onClick={() => setSort("speed")} className="px-3" tip="Tokens a second, measured here in the last two weeks">
                  Speed
                </Head>
                <th className="px-3 text-right" data-tip="Requests that worked in the last two weeks">
                  Worked
                </th>
                <Head on={sort === "left"} onClick={() => setSort("left")} className="px-3" tip="Of the free allowance that runs out first">
                  Left
                </Head>
                <th className="pr-3">Use</th>
              </tr>
            </thead>
            <tbody>
              {list.map((m) => (
                <Row
                  key={m.id}
                  m={m}
                  kind={kind}
                  chosen={chosen.includes(m.id)}
                  onOpen={() => setShown(m.id)}
                  onChoose={() => {
                    if (chosen.includes(m.id)) setChosen(chosen.filter((c) => c !== m.id));
                    else if (chosen.length >= 4) toast("Four models at a time are enough to compare.", "bad");
                    else setChosen([...chosen, m.id]);
                  }}
                />
              ))}
            </tbody>
          </table>
          {!list.length && (
            <Empty title={all.length ? "No model fits these filters" : "No model yet"} action={!all.length && <Link to="/providers">Connect a provider</Link>}>
              {!all.length && "Models appear here as soon as an account is connected."}
            </Empty>
          )}
        </Card>
      )}
      {open && <ModelDialog key={open.id} m={open} state={state} onClose={() => setShown(null)} />}
    </Page>
  );
}

function Head({ children, on, right, onClick, className, tip }: { children: ReactNode; on: boolean; right?: boolean; onClick: () => void; className?: string; tip?: string }) {
  return (
    <th className={cx(right && "text-right", className)} aria-sort={on ? "descending" : undefined}>
      <button type="button" onClick={onClick} data-tip={tip} className={cx("inline-flex items-center gap-1 font-medium hover:text-text touch:py-2", on && "text-text")}>
        {children}
        {on && <ArrowDownUp size={11} aria-hidden />}
      </button>
    </th>
  );
}
