import { Gauge } from "lucide-react";
import { Fragment, type ReactNode, useEffect, useMemo, useState } from "react";
import { get } from "../lib/api";
import { useData } from "../lib/data";
import { brief, compact, number, percent, plural, took, until, when } from "../lib/format";
import { go, tabOf, usePlace } from "../lib/route";
import { modeName } from "../lib/state";
import type { Level, Mode, Provider, RunStatus, State, Sums } from "../lib/types";
import { errorWord, levelText, purposeWord, runWord, sourceWord } from "../lib/words";
import { Badge, Button, Card, Empty, Fold, Link, Loading, Meter, Notice, Page, Segments, Tabs, Trouble, cx } from "../ui";
import { Columns, Legend, type Series } from "../ui/columns";

interface Overview {
  since: number;
  days: number;
  total: Sums;
  providers: Sums[];
  models: Sums[];
  purposes: Sums[];
  by_day: { day: number; provider_id: string; requests: number; succeeded: number; tokens: number }[];
  errors: { provider_id: string; kind: string; times: number; last_at: number; message: string | null }[];
  runs: { mode: Mode; status: RunStatus; times: number }[];
  tools: { tool: string; times: number; succeeded: number }[];
  running: number;
  held: number;
}
const DAY = 86_400_000;
const PERIODS: [string, string][] = [["1", "Today"], ["7", "7 days"], ["30", "30 days"], ["90", "90 days"]];
// The engine counts a day as the user's own day and sends it as if it were UTC.
const dayText = new Intl.DateTimeFormat(navigator.language, { day: "numeric", month: "short", timeZone: "UTC" });
const dayLong = new Intl.DateTimeFormat(navigator.language, { weekday: "long", day: "numeric", month: "long", timeZone: "UTC" });
const dayName = (d: number, long = false) => (long ? dayLong : dayText).format(d);

function Tile({ label, value, note, tone }: { label: string; value: string; note?: ReactNode; tone?: "bad" }) {
  return (
    <div className="px-5 py-4">
      <div className="text-[0.8125rem] text-soft">{label}</div>
      <div className={cx("mt-0.5 text-2xl font-semibold", tone === "bad" && "text-bad")}>{value}</div>
      {note && <div className="mt-0.5 text-[0.8rem] text-faint">{note}</div>}
    </div>
  );
}

const Num = ({ children }: { children: ReactNode }) => <td className="px-3 py-1.5 text-right tabular-nums">{children}</td>;

function Table({ rows, first, name, link }: { rows: Sums[]; first: string; name: (s: Sums) => ReactNode; link?: (s: Sums) => string }) {
  const money = rows.some((r) => r.cost_usd > 0);
  const units = rows.some((r) => r.request_units !== r.requests && r.request_units > 0);
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-[0.8375rem]">
        <thead>
          <tr className="border-b border-line text-[0.78rem] text-faint [&>th]:px-3 [&>th]:py-2 [&>th]:text-right [&>th]:font-medium [&>th:first-child]:text-left">
            <th>{first}</th>
            <th>Requests</th>
            {units && <th data-tip="Some providers count a request as more or less than one">Counted as</th>}
            <th>Worked</th>
            <th data-tip="Tokens in what was sent">Read</th>
            <th data-tip="Tokens in the answers">Written</th>
            <th data-tip="Part of “Read” that the provider still remembered">From cache</th>
            <th data-tip="Part of “Written” that was thinking">Thinking</th>
            <th>First word</th>
            <th data-tip="Tokens a second">Speed</th>
            <th data-tip="Requests for which the provider sent no complete numbers">No numbers</th>
            {money && <th>Charged</th>}
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.id} className="border-b border-line last:border-0">
              <td className="max-w-72 truncate px-3 py-1.5">{link ? <Link to={link(r)}>{name(r)}</Link> : name(r)}</td>
              <Num>{number(r.requests)}</Num>
              {units && <Num>{number(r.request_units)}</Num>}
              <Num>{percent(r.succeeded / Math.max(1, r.requests))}</Num>
              <Num>{brief(r.input_tokens)}</Num>
              <Num>{brief(r.output_tokens)}</Num>
              <Num>{r.cached_tokens ? brief(r.cached_tokens) : "–"}</Num>
              <Num>{r.reasoning_tokens ? brief(r.reasoning_tokens) : "–"}</Num>
              <Num>{r.first_token_ms ? took(r.first_token_ms) : "–"}</Num>
              <Num>{r.tokens_per_second ? number(Math.round(r.tokens_per_second)) : "–"}</Num>
              <Num>{r.unreported ? number(r.unreported) : "–"}</Num>
              {money && <Num>{r.cost_usd > 0 ? <b className="text-bad">${r.cost_usd.toFixed(4)}</b> : "–"}</Num>}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Look({ data, names, order }: { data: Overview; names: Map<string, string>; order: string[] }) {
  const [by, setBy] = useState<"providers" | "models" | "purposes">("models");
  const t = data.total;
  // A provider keeps its colour whatever the period. From the ninth on they share one.
  const series = useMemo<Series[]>(() => {
    const used = order.filter((id) => data.by_day.some((d) => d.provider_id === id));
    const out = used.filter((id) => order.indexOf(id) < 8).map((id) => ({ id, name: names.get(id) ?? id, color: `var(--c${order.indexOf(id) + 1})` }));
    return used.length > out.length ? [...out, { id: "", name: "Others", color: "var(--faint)" }] : out;
  }, [data, names, order]);
  const days = useMemo(() => {
    const last = Math.floor((Date.now() - new Date().getTimezoneOffset() * 60_000) / DAY) * DAY;
    return Array.from({ length: data.days }, (_, i) => last - (data.days - 1 - i) * DAY);
  }, [data.days]);
  const sums = useMemo(() => {
    const out = new Map<string, { requests: number; tokens: number }>();
    for (const d of data.by_day) {
      const key = `${d.day}/${series.some((s) => s.id === d.provider_id) ? d.provider_id : ""}`;
      const now = out.get(key) ?? { requests: 0, tokens: 0 };
      out.set(key, { requests: now.requests + d.requests, tokens: now.tokens + d.tokens });
    }
    return out;
  }, [data, series]);
  const at = (what: "requests" | "tokens") => (d: number, s: string) => sums.get(`${d}/${s}`)?.[what] ?? 0;
  const done = data.runs.reduce((n, r) => n + (r.status === "COMPLETED" ? r.times : 0), 0);
  const runs = data.runs.reduce((n, r) => n + r.times, 0);
  const rows = data[by];
  return (
    <>
      <Card className="grid grid-cols-2 divide-line max-lg:divide-y lg:grid-cols-5 lg:divide-x">
        <Tile label="Requests" value={compact(t.requests)} note={t.requests ? `${percent(t.succeeded / t.requests)} worked` : undefined} />
        <Tile label="Tokens read" value={compact(t.input_tokens)} note={t.cached_tokens ? `${compact(t.cached_tokens)} of them from a cache` : undefined} />
        <Tile label="Tokens written" value={compact(t.output_tokens)} note={t.reasoning_tokens ? `${compact(t.reasoning_tokens)} of them thinking` : undefined} />
        <Tile label="Jobs finished" value={runs ? `${number(done)} of ${number(runs)}` : "0"} />
        <Tile label="Charged" value={t.cost_usd > 0 ? `$${t.cost_usd.toFixed(4)}` : "$0"} tone={t.cost_usd > 0 ? "bad" : undefined} note={t.cost_reported ? `as reported for ${plural(t.cost_reported, "request")}` : "no provider reported a charge"} />
      </Card>
      {t.cost_usd > 0 && <Notice tone="bad">A provider reported a charge. The model was switched off at once. Look at the table below and at your account there.</Notice>}
      {(data.running > 0 || data.held > 0) && <p className="text-[0.8375rem] text-soft">At this moment {plural(data.running, "request")} under way. Allowance is held for {data.held}.</p>}
      {t.unreported > 0 && <p className="text-[0.8375rem] text-soft">For {plural(t.unreported, "request")} the provider sent no complete numbers, so the real token counts are a little higher.</p>}
      {data.days > 1 && data.by_day.length > 0 && (
        <Card className="p-5">
          <div className="grid gap-x-8 gap-y-6 lg:grid-cols-2">
            <Columns title="Requests by day" days={days} series={series} value={at("requests")} format={compact} dayName={dayName} />
            <Columns title="Tokens by day" days={days} series={series} value={at("tokens")} format={compact} dayName={dayName} />
          </div>
          <div className="mt-4 flex flex-col gap-2">
            <Legend series={series} />
            <Fold title={<span className="font-normal text-soft">The same as a table</span>}>
              <table className="text-[0.8375rem]">
                <thead>
                  <tr className="text-[0.78rem] text-faint [&>th]:pr-6 [&>th]:text-left [&>th]:font-medium">
                    <th>Day</th>
                    <th>Provider</th>
                    <th>Requests</th>
                    <th>Tokens</th>
                  </tr>
                </thead>
                <tbody className="[&_td]:pr-6 [&_td]:tabular-nums">
                  {[...data.by_day].reverse().map((d) => (
                    <tr key={d.day + d.provider_id}>
                      <td>{dayName(d.day)}</td>
                      <td>{names.get(d.provider_id) ?? d.provider_id}</td>
                      <td>{number(d.requests)}</td>
                      <td>{number(d.tokens)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </Fold>
          </div>
        </Card>
      )}
      <Card>
        <div className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b border-line px-3 py-2.5">
          <h2 className="grow text-[0.95rem]">What was used for what</h2>
          <Segments label="Group by" value={by} onPick={setBy} options={[["models", "Models"], ["providers", "Providers"], ["purposes", "Purpose"]]} />
        </div>
        {rows.length ? (
          <Table
            rows={rows}
            first={{ providers: "Provider", models: "Model", purposes: "Purpose" }[by]}
            name={(r) => (by === "purposes" ? (purposeWord[r.id] ?? r.id) : r.name || names.get(r.id) || r.id)}
            link={by === "models" ? (r) => `/usage/requests?route=${encodeURIComponent(r.id)}` : undefined}
          />
        ) : (
          <Empty title="Nothing in this time" />
        )}
      </Card>
      <div className="grid gap-5 lg:grid-cols-2">
        <Card className="p-4">
          <h2 className="mb-2 text-[0.95rem]">Troubles</h2>
          {data.errors.length ? (
            <ul className="flex flex-col gap-2.5 text-[0.8375rem]">
              {data.errors.map((e) => (
                <li key={e.provider_id + e.kind}>
                  <div className="flex justify-between gap-3">
                    <span className="font-medium">
                      {errorWord(e.kind)} <span className="font-normal text-soft">· {names.get(e.provider_id) ?? e.provider_id}</span>
                    </span>
                    <span className="shrink-0 text-faint">
                      {number(e.times)}×, last {when(e.last_at)}
                    </span>
                  </div>
                  {e.message && <p className="line-clamp-2 text-soft">{e.message}</p>}
                </li>
              ))}
            </ul>
          ) : (
            <p className="text-[0.8375rem] text-faint">None in this time.</p>
          )}
        </Card>
        <Card className="p-4">
          <h2 className="mb-2 text-[0.95rem]">Jobs and tools</h2>
          {data.runs.length === 0 && <p className="text-[0.8375rem] text-faint">None in this time.</p>}
          <ul className="flex flex-col gap-1.5 text-[0.8375rem]">
            {[...new Set(data.runs.map((r) => r.mode))].map((m) => (
              <li key={m} className="flex justify-between gap-3">
                <span>{modeName(m)}</span>
                <span className="text-soft">
                  {data.runs
                    .filter((r) => r.mode === m)
                    .map((r) => `${number(r.times)} ${runWord(r.status)[0].toLowerCase()}`)
                    .join(", ")}
                </span>
              </li>
            ))}
          </ul>
          {data.tools.length > 0 && (
            <ul className="mt-3 flex flex-wrap gap-1.5 border-t border-line pt-3">
              {data.tools.map((x) => (
                <li key={x.tool}>
                  <Badge tip={`${plural(x.succeeded, "time")} of ${x.times} it worked`}>
                    {x.tool} {number(x.times)}
                  </Badge>
                </li>
              ))}
            </ul>
          )}
        </Card>
      </div>
    </>
  );
}

/** What is for the whole account first, then each model with its own limits, the most used one first. */
function groups(levels: Level[]): [string, Level[]][] {
  const out = Map.groupBy(levels, (l) => l.model ?? "");
  const used = (all: Level[]) => Math.max(...all.map((l) => (l.limit ? (l.used + l.held) / l.limit : 0)));
  return [...out].sort(([a, x], [b, y]) => +!!a - +!!b || used(y) - used(x) || a.localeCompare(b));
}

const idle = (levels: Level[]) => groups(levels).filter(([model, of]) => model && !inUse(of)).length;
const inUse = (levels: Level[]) => levels.some((l) => l.used + l.held > 0);

function Allowances() {
  const [all, setAll] = useState<ReadonlySet<string>>(new Set());
  const { data, error, reload } = useData<{ account_id: string; label: string; provider: string; levels: Level[] }[]>("/quotas", "usage", "providers", "models");
  if (error) return <Trouble error={error} retry={reload} />;
  if (!data) return <Loading />;
  if (!data.length) return <Empty icon={Gauge} title="No account with an allowance yet" action={<Link to="/providers">Connect a provider</Link>} />;
  return (
    <>
      <p className="text-sm text-soft">
        The app keeps its own books: it sets the allowance aside before a request and settles it afterwards. When a provider reports its own numbers, they win. Requests, tokens and credits are never added together.
      </p>
      {data.map((a) => (
        <Card key={a.account_id} className="overflow-x-auto">
          <h2 className="border-b border-line px-4 py-2.5 text-[0.95rem]">
            {a.provider}
            {a.label !== a.provider && <span className="font-normal text-soft"> {a.label}</span>}
          </h2>
          {a.levels.length ? (
            <table className="w-full text-[0.8375rem]">
              <thead className="sr-only">
                <tr>
                  <th>Limit</th>
                  <th>Left</th>
                  <th>Used</th>
                  <th>Back</th>
                  <th>Source</th>
                </tr>
              </thead>
              {groups(a.levels)
                .filter(([model, levels]) => all.has(a.account_id) || !model || inUse(levels))
                .map(([model, levels]) => (
                  <tbody key={model} className="border-b border-line last:border-0">
                    {model && (
                      <tr>
                        <th scope="colgroup" colSpan={5} className="px-4 pt-2 text-left font-medium">
                          {model}
                        </th>
                      </tr>
                    )}
                    {levels.map((l) => (
                      <tr key={l.bucket_id} className="[&>td]:px-4 [&>td]:py-1.5">
                        <td className="w-1/3">{levelText(l)}</td>
                        <td className="w-40">{l.limit !== null && <Meter left={Math.max(0, l.remaining ?? 0) / Math.max(1, l.limit)} label={model ? `${model}: ${levelText(l)}` : levelText(l)} />}</td>
                        <td className="whitespace-nowrap text-soft tabular-nums">
                          {l.window === "in_flight" ? `${brief(l.held)} running` : `${brief(l.used)} used${l.held > 0 ? `, ${brief(l.held)} held` : ""}`}
                        </td>
                        <td className="whitespace-nowrap text-soft">{l.resets_at && l.used > 0 ? `back ${until(l.resets_at)}` : ""}</td>
                        <td className="text-faint">{sourceWord[l.source] ?? l.source}</td>
                      </tr>
                    ))}
                  </tbody>
                ))}
            </table>
          ) : (
            <p className="px-4 py-3 text-[0.8375rem] text-faint">Nothing was used yet, so nothing is counted yet.</p>
          )}
          {!all.has(a.account_id) && idle(a.levels) > 0 && (
            <Button kind="quiet" small className="mx-2 my-1.5" onClick={() => setAll(new Set([...all, a.account_id]))}>
              Show {plural(idle(a.levels), "model")} not in use now
            </Button>
          )}
        </Card>
      ))}
    </>
  );
}

interface Asked {
  id: string;
  run_id: string | null;
  route_id: string;
  model: string;
  provider_id: string;
  purpose: string;
  status: string;
  simulated: boolean;
  input_tokens: number | null;
  output_tokens: number | null;
  usage_status: string;
  first_token_ms: number | null;
  latency_ms: number | null;
  error_kind: string | null;
  error: string | null;
  created_at: number;
}
function Requests({ route, names }: { route: string | null; names: Map<string, string> }) {
  const base = `/requests?limit=100${route ? `&route_id=${encodeURIComponent(route)}` : ""}`;
  const { data, error, reload } = useData<Asked[]>(base, "usage");
  const [older, setOlder] = useState<Asked[]>([]);
  const [more, setMore] = useState(true);
  useEffect(() => {
    setOlder([]);
    setMore(true);
  }, [base]);
  if (error) return <Trouble error={error} retry={reload} />;
  if (!data) return <Loading />;
  const known = new Set(data.map((r) => r.id));
  const all = [...data, ...older.filter((r) => !known.has(r.id))];
  if (!all.length) return <Empty icon={Gauge} title="No request yet" />;
  return (
    <>
      {route && (
        <Notice
          action={
            <Button small onClick={() => go("/usage/requests")}>
              Show all
            </Button>
          }
        >
          Only requests to {all[0].model}.
        </Notice>
      )}
      <Card className="overflow-x-auto">
        <table className="w-full text-[0.8375rem]">
          <thead>
            <tr className="border-b border-line text-left text-[0.78rem] text-faint [&>th]:px-3 [&>th]:py-2 [&>th]:font-medium">
              <th>When</th>
              <th>Model</th>
              <th>For</th>
              <th className="text-right">Read</th>
              <th className="text-right">Written</th>
              <th className="text-right">First word</th>
              <th className="text-right">Took</th>
              <th>Outcome</th>
            </tr>
          </thead>
          <tbody>
            {all.map((r) => (
              <tr key={r.id} className="lazy border-b border-line align-top last:border-0 [&>td]:px-3 [&>td]:py-1.5">
                <td className="whitespace-nowrap text-soft">{when(r.created_at)}</td>
                <td className="min-w-40">
                  {r.model} <span className="text-faint">{names.get(r.provider_id) ?? r.provider_id}</span>
                </td>
                <td className="whitespace-nowrap">{r.run_id ? <Link to={`/runs/${r.run_id}`}>{purposeWord[r.purpose] ?? r.purpose}</Link> : (purposeWord[r.purpose] ?? r.purpose)}</td>
                <td className="text-right tabular-nums">{r.input_tokens === null ? "?" : number(r.input_tokens)}</td>
                <td className="text-right tabular-nums">{r.output_tokens === null ? "?" : number(r.output_tokens)}</td>
                <td className="text-right tabular-nums">{r.first_token_ms ? took(r.first_token_ms) : "–"}</td>
                <td className="text-right tabular-nums">{r.latency_ms ? took(r.latency_ms) : "–"}</td>
                <td className="max-w-80">
                  {r.error_kind ? (
                    <Fragment>
                      <span className="text-bad">{errorWord(r.error_kind)}</span>
                      {r.error && <span className="line-clamp-2 text-faint">{r.error}</span>}
                    </Fragment>
                  ) : (
                    <span className="text-soft">{{ succeeded: "Worked", running: "Under way", cancelled: "Stopped", partial: "Cut off" }[r.status] ?? r.status}</span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </Card>
      {more && all.length >= 100 && (
        <Button
          className="self-center"
          onClick={async () => {
            const next = await get<Asked[]>(`${base}&before=${all[all.length - 1].created_at}`);
            setOlder([...older, ...next]);
            setMore(next.length >= 100);
          }}
        >
          Show older ones
        </Button>
      )}
    </>
  );
}

type Tab = "look" | "allowances" | "requests";
const TABS: [Tab, string][] = [["look", "Overview"], ["allowances", "Allowances"], ["requests", "Every request"]];

export default function Usage({ state }: { state: State }) {
  const place = usePlace();
  const tab = tabOf(place.parts[1], TABS);
  const [days, setDays] = useState("7");
  // Practice answers are counted apart, so that nobody takes them for real ones.
  const [practice, setPractice] = useState(state.practice && state.accounts === 0);
  const path = `/usage?days=${days}&offset=${-new Date().getTimezoneOffset()}&practice=${practice}`;
  const { data, error, reload } = useData<Overview>(tab === "look" ? path : null, "usage");
  const [last, setLast] = useState<Overview | null>(null);
  useEffect(() => {
    if (data) setLast(data);
  }, [data]);
  const shown = data ?? last;
  const providers = useData<Provider[]>("/providers", "providers").data;
  const names = useMemo(() => new Map((providers ?? []).map((p) => [p.id, p.name])), [providers]);
  const order = useMemo(() => {
    const mine = (providers ?? []).filter((p) => p.accounts.length).map((p) => p.id);
    return [...mine, ...(shown?.providers ?? []).map((p) => p.id).filter((id) => !mine.includes(id)).sort()];
  }, [providers, shown]);
  return (
    <Page
      wide
      title="Usage"
      about="What was asked, what it used, and what is left. Counted on your computer from every single request."
      actions={
        tab === "look" && (
          <>
            {state.practice && <Segments label="Which requests" value={practice ? "practice" : "real"} onPick={(v) => setPractice(v === "practice")} options={[["real", "Real"], ["practice", "Practice"]]} />}
            <Segments label="Time" value={days} onPick={setDays} options={PERIODS} />
          </>
        )
      }
    >
      <Tabs value={tab} onPick={(t) => go(t === "look" ? "/usage" : `/usage/${t}`)} options={TABS} />
      {error && <Trouble error={error} retry={reload} />}
      {tab === "look" && !shown && !error && <Loading />}
      {tab === "look" && shown && (
        <div className={cx("flex flex-col gap-5 transition-opacity", !data && "opacity-60")}>
          {shown.total.requests === 0 && shown.runs.length === 0 ? (
            <Empty icon={Gauge} title="Nothing yet" action={<Link to="/chat">Ask something</Link>}>
              As soon as a model answers, you see here what it used.
            </Empty>
          ) : (
            <Look data={shown} names={names} order={order} />
          )}
        </div>
      )}
      {tab === "allowances" && <Allowances />}
      {tab === "requests" && <Requests route={place.query.get("route")} names={names} />}
    </Page>
  );
}
