import { CircleStop, Eye, FlaskConical, MoreHorizontal, RotateCcw, Trash2, Wrench } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useState } from "react";
import { asProblem, post, query, remove } from "../lib/api";
import { useData } from "../lib/data";
import { brief, day, number, percent, plural, took, when } from "../lib/format";
import { go, tabOf, usePlace } from "../lib/route";
import { change, useModels } from "../lib/state";
import type { Model, RunStatus, State } from "../lib/types";
import { runWord } from "../lib/words";
import { Badge, Button, Card, Dialog, Empty, Fold, IconButton, Link, Loading, Menu, Notice, Page, Pop, Search, Segments, Select, Switch, Tabs, Trouble, ask, attempt, cx } from "../ui";
import { Rotor } from "../ui/rotor";
import { KINDS } from "./models";

interface Wish {
  profile: string;
  tests?: string[];
  routes: string[];
  again: boolean;
}
interface LeftOut {
  route_id: string;
  model: string;
  provider: string;
  why: string;
  tests: number;
}
interface Test {
  id: string;
  version: number;
  name: string;
  group: string;
  kind: string;
  requests: number;
  picture: boolean;
  tools: boolean;
}
interface Result {
  route_id: string;
  canonical_id: string;
  test: string;
  version: number;
  times: number;
  average: number;
  score: number;
  at: number;
  old: boolean;
}
interface Work {
  route_id: string;
  tests: number;
  right: number;
  requests: number | null;
  input_tokens: number | null;
  output_tokens: number | null;
  retries: number | null;
  shape_faults: number | null;
  call_faults: number | null;
  calls: number | null;
  marks: Record<string, number | null>;
}
interface Service {
  route_id: string;
  requests: number;
  succeeded: number;
  outages: number;
  limits: number;
  broken_calls: number;
  empty: number;
  first_token_ms: number | null;
  latency_ms: number | null;
  tokens_per_second: number | null;
  cost_usd: number | null;
}
interface TestRun {
  id: string;
  profile: string;
  status: RunStatus;
  report: {
    planned: number;
    done: number;
    skipped: number;
    right: number;
    requests: number;
    left_out: LeftOut[];
    now: Record<string, { route_id: string; model: string; provider: string; test: string; waits: boolean }>;
  };
  created_at: number;
  completed_at: number | null;
}
interface Board {
  groups: { id: string; name: string; kind: string }[];
  profiles: { id: string; name: string; about: string; tests: string[] }[];
  tests: Test[];
  results: Result[];
  work: Work[];
  service: Service[];
  runs: TestRun[];
  at_work: boolean;
  accounts: { account_id: string; label: string; used: number; most: number }[];
}
interface Plan {
  tests: number;
  requests: number;
  today: number;
  input_tokens: number;
  accounts: { account_id: string; provider: string; tests: number; requests: number; today: number }[];
  left_out: LeftOut[];
}

/** One line of a table: a model at a provider, also one that is no longer in the list. */
interface Line {
  id: string;
  name: string;
  provider: string;
  gone: boolean;
}
type Lines = (id: string, canonical?: string) => Line;

const mean = (list: number[]) => (list.length ? list.reduce((a, b) => a + b, 0) / list.length : null);
const hundred = (mark: number) => Math.round(mark * 100);
const heat = (mark: number) => ({ background: `color-mix(in oklab, var(--heat) ${hundred(mark)}%, transparent)` });

interface Cell {
  mark: number;
  tests: number;
  right: number;
}
/** Two right answers say less than twenty: with few tests a mark counts as closer to the middle. */
const rank = (cell: Cell | undefined) => (cell ? (cell.mark * cell.tests + 1) / (cell.tests + 2) : -1);

const Name = ({ line }: { line: Line }) => (
  <>
    <span className="block truncate text-sm font-medium">{line.name}</span>
    <span className="block truncate text-[0.8rem] text-faint">{line.gone ? "no longer in the list" : line.provider}</span>
  </>
);

function Table({ first, columns, children }: { first: string; columns: [string, string?][]; children: ReactNode }) {
  return (
    <Card className="overflow-x-auto">
      <table className="w-full text-left text-[0.8375rem]">
        <thead>
          <tr className="border-b border-line text-[0.78rem] text-faint [&>th]:px-2 [&>th]:py-2 [&>th]:align-bottom [&>th]:font-medium">
            <th className="pl-4!">{first}</th>
            {columns.map(([name, tip]) => (
              <th key={name} className="text-center" data-tip={tip}>
                {name}
              </th>
            ))}
            <th />
          </tr>
        </thead>
        <tbody>{children}</tbody>
      </table>
    </Card>
  );
}

// The results ------------------------------------------------------------------------------------

function Results({ board, lines, onAgain }: { board: Board; lines: Lines; onAgain: (wish: Partial<Wish>) => void }) {
  const place = usePlace();
  const [text, setText] = useState("");
  const [sort, setSort] = useState("");
  const [open, setOpen] = useState<{ route: string; kind: string } | null>(null);
  const wanted = place.query.get("model");
  const kindOf = useMemo(() => new Map(board.tests.map((t) => [t.id, t.kind])), [board.tests]);
  const rows = useMemo(() => {
    const by = new Map<string, Result[]>();
    for (const r of board.results) if (!r.old) by.set(r.route_id, [...(by.get(r.route_id) ?? []), r]);
    return [...by].map(([id, list]) => {
      const cells: Record<string, Cell> = {};
      for (const kind of ["", ...KINDS.map((k) => k[0])]) {
        const some = list.filter((r) => !kind || kindOf.get(r.test) === kind);
        const mark = mean(some.map((r) => r.average));
        if (mark !== null) cells[kind] = { mark, tests: some.length, right: some.filter((r) => r.score > 0.999).length };
      }
      return { line: lines(id, list[0].canonical_id), cells, last: Math.max(...list.map((r) => r.at)) };
    });
  }, [board.results, kindOf, lines]);
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const shown = rows
    .filter((r) => (!wanted || r.line.id === wanted) && words.every((w) => `${r.line.name} ${r.line.provider}`.toLowerCase().includes(w)))
    .sort((a, b) => rank(b.cells[sort]) - rank(a.cells[sort]) || a.line.name.localeCompare(b.line.name));
  if (!rows.length)
    return (
      <Card>
        <Empty icon={FlaskConical} title="Nothing measured yet" action={<Button kind="main" onClick={() => onAgain({})}>Test models</Button>}>
          Until then the app picks models by a careful guess about each of them. A first look takes about ten requests for each model.
        </Empty>
      </Card>
    );
  const forget = async (line: Line) => {
    if (await ask({ title: `Forget what ${line.name} did?`, text: "The app goes back to its guess about this model at this provider.", yes: "Forget", bad: true })) attempt(() => remove(`/benchmarks/results${query({ route_id: line.id })}`), "Forgotten.");
  };
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-3">
        {rows.length > 6 && <Search value={text} onChange={setText} placeholder="Search models" className="w-60" />}
        {wanted && (
          <Button small kind="quiet" onClick={() => go("/benchmarks", true)}>
            Show all models
          </Button>
        )}
        <p className="text-[0.8125rem] text-faint">Marks from 0 to 100. The stronger the colour, the better. Press one to see the questions and answers.</p>
      </div>
      <Card className="overflow-x-auto">
        <table className="w-full text-left text-[0.8375rem]">
          <thead>
            <tr className="border-b border-line text-[0.78rem] text-faint [&>th]:px-1 [&>th]:py-2 [&>th]:align-bottom [&>th]:font-medium">
              <th className="pl-4!">Model</th>
              <th className="text-center" data-tip="How many different tests it was asked">
                Tests
              </th>
              {[["", "All"], ...KINDS].map(([kind, name]) => (
                <th key={kind} className="w-20 text-center" aria-sort={sort === kind ? "descending" : undefined}>
                  <button type="button" onClick={() => setSort(kind)} data-tip={`Best first: ${name.toLowerCase()}`} className={cx("leading-tight font-medium hover:text-text touch:px-1.5 touch:py-2", sort === kind && "text-text underline decoration-accent decoration-2 underline-offset-4")}>
                    {name}
                  </button>
                </th>
              ))}
              <th />
            </tr>
          </thead>
          <tbody>
            {shown.map(({ line, cells, last }) => (
              <tr key={line.id} className="lazy border-b border-line last:border-0">
                <td className="max-w-64 py-1.5 pr-2 pl-4" data-tip={`Last test ${when(last)}`}>
                  <Name line={line} />
                </td>
                <td className="text-center text-soft tabular-nums">{cells[""].tests}</td>
                {["", ...KINDS.map((k) => k[0])].map((kind) => {
                  const cell = cells[kind];
                  const name = kind ? KINDS.find((k) => k[0] === kind)![1] : "All tests";
                  return (
                    <td key={kind} className="p-0.5 text-center">
                      {cell ? (
                        <button
                          type="button"
                          onClick={() => setOpen({ route: line.id, kind })}
                          style={heat(cell.mark)}
                          data-tip={`${name}: ${cell.right} of ${plural(cell.tests, "test")} right`}
                          aria-label={`${line.name}, ${name}: ${hundred(cell.mark)} of 100, ${cell.right} of ${cell.tests} right`}
                          className={cx("h-9 w-full rounded-md tabular-nums hover:outline-2 hover:outline-accent", !kind && "font-semibold")}
                        >
                          {hundred(cell.mark)}
                        </button>
                      ) : (
                        <span className="text-faint" aria-label={`${name}: not tested`}>
                          –
                        </span>
                      )}
                    </td>
                  );
                })}
                <td className="w-10 pr-2 text-right">
                  <Pop role="menu" align="end" label={`More for ${line.name}`} trigger={(p) => <IconButton small icon={MoreHorizontal} label={`More for ${line.name}`} {...p} />}>
                    {(close) => (
                      <Menu
                        close={close}
                        items={[
                          !line.gone && { label: "Test it again", icon: RotateCcw, pick: () => onAgain({ routes: [line.id], again: true, profile: "all" }) },
                          { label: "Forget its results", icon: Trash2, bad: true, pick: () => forget(line) },
                        ]}
                      />
                    )}
                  </Pop>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {!shown.length && <Empty title="No tested model fits" />}
      </Card>
      {open && <Answers key={open.route + open.kind} board={board} line={lines(open.route)} kind={open.kind} onClose={() => setOpen(null)} />}
    </div>
  );
}

interface Question {
  id: string;
  name: string;
  ask: string;
  system: string | null;
  tools: string[];
  picture: string | null;
}
interface Seen {
  question: Question | null;
  results: {
    id: string;
    version: number;
    score: number;
    at: number;
    metrics: {
      answer: string;
      faults: string[];
      acts: { turn: number; name: string; args: string; reply: string; right: boolean }[];
      requests: number;
      input_tokens: number | null;
      output_tokens: number | null;
      first_token_ms: number | null;
      latency_ms: number;
      upstream_model: string | null;
      app: string;
    };
  }[];
}

const Asked = ({ q }: { q: Question }) => (
  <div className="flex flex-col gap-3">
    {q.picture && <img src={q.picture} alt="The picture that goes with the question" className="max-h-64 self-start rounded-lg border border-line" />}
    <pre className="overflow-x-auto rounded-lg bg-sunken p-3 font-sans text-[0.8375rem] whitespace-pre-wrap">{q.ask}</pre>
    {q.tools.length > 0 && <p className="text-[0.8125rem] text-faint">Tools it could use: {q.tools.join(", ")}. None of them is real.</p>}
  </div>
);

function Answers({ board, line, kind, onClose }: { board: Board; line: Line; kind: string; onClose: () => void }) {
  const mine = useMemo(() => new Map(board.results.filter((r) => r.route_id === line.id).map((r) => [r.test, r])), [board.results, line.id]);
  const tests = board.tests.filter((t) => (!kind || t.kind === kind) && mine.has(t.id));
  const [test, setTest] = useState(() => [...tests].sort((a, b) => mine.get(a.id)!.score - mine.get(b.id)!.score)[0]?.id ?? "");
  const [nth, setNth] = useState("0");
  const { data, error } = useData<Seen>(test ? `/benchmarks/results${query({ route_id: line.id, test })}` : null, "benchmarks");
  const pick = (id: string) => {
    setTest(id);
    setNth("0");
  };
  const result = data?.results[Number(nth)] ?? data?.results[0];
  const m = result?.metrics;
  return (
    <Dialog
      width="60rem"
      title={`${line.name} · ${kind ? KINDS.find((k) => k[0] === kind)![1] : "All tests"}`}
      onClose={onClose}
      footer={
        <Button icon={RotateCcw} disabled={board.at_work || line.gone || !test} onClick={() => attempt(() => post("/benchmarks/run", { tests: [test], routes: [line.id], again: true }), "Asked again.")}>
          Ask this again
        </Button>
      }
    >
      <div className="grid gap-6 sm:grid-cols-[15rem_1fr]">
        <ul className="flex flex-col gap-0.5 self-start">
          {tests.map((t) => {
            const r = mine.get(t.id)!;
            return (
              <li key={t.id}>
                <button type="button" aria-current={t.id === test} onClick={() => pick(t.id)} className={cx("flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-sm", t.id === test ? "bg-tint" : "hover:bg-sunken")}>
                  <span className="w-8 shrink-0 rounded text-center text-[0.8rem] tabular-nums" style={heat(r.score)}>
                    {hundred(r.score)}
                  </span>
                  <span className={cx("min-w-0 flex-1", r.old && "text-faint")}>{t.name}</span>
                </button>
              </li>
            );
          })}
        </ul>
        <div className="flex min-w-0 flex-col gap-4 text-sm">
          {error && <Trouble error={error} />}
          {!data && !error && <Loading />}
          {data && data.results.length > 1 && (
            <Select aria-label="Which time" className="w-auto! self-start" value={nth} options={data.results.map((r, i) => [String(i), `${when(r.at)}: ${hundred(r.score)}`])} onPick={setNth} />
          )}
          {m && result && (
            <>
              {m.faults.length > 0 ? (
                <Notice tone={result.score > 0.5 ? "warn" : "bad"}>
                  {m.faults.map((f) => (
                    <div key={f} className="break-words">
                      {f}
                    </div>
                  ))}
                </Notice>
              ) : (
                <Notice tone="good">Right in every way.</Notice>
              )}
              {m.acts.length > 0 && (
                <section>
                  <h3 className="mb-1 text-[0.8125rem] text-soft">What it did</h3>
                  <ol className="flex flex-col gap-1.5">
                    {m.acts.map((a, i) => (
                      <li key={i} className={cx("rounded-lg bg-sunken px-3 py-2 text-[0.8125rem]", i > 0 && m.acts[i - 1].turn === a.turn && "-mt-1")}>
                        <code className="break-all">
                          {a.name} {a.args}
                        </code>
                        <div className={cx("mt-0.5 break-words", a.right ? "text-soft" : "text-bad")}>{a.reply}</div>
                      </li>
                    ))}
                  </ol>
                </section>
              )}
              <section>
                <h3 className="mb-1 text-[0.8125rem] text-soft">What it answered</h3>
                <pre className="max-h-80 overflow-auto rounded-lg bg-sunken p-3 text-[0.8125rem] whitespace-pre-wrap">{m.answer || "(nothing)"}</pre>
              </section>
              <p className="text-[0.8125rem] text-faint">
                {day(result.at)}, {plural(m.requests, "request")}, {m.output_tokens === null ? "tokens not reported" : `${brief(m.input_tokens ?? 0)} tokens read and ${brief(m.output_tokens)} written`}, {took(m.latency_ms)}
                {m.first_token_ms !== null && ` (first word after ${took(m.first_token_ms)})`}, version {result.version} of the test
                {m.upstream_model && `. The provider says that ${m.upstream_model} answered`}.
              </p>
            </>
          )}
          {data?.question && (
            <section>
              <h3 className="mb-1 text-[0.8125rem] text-soft">The question</h3>
              <Asked q={data.question} />
            </section>
          )}
        </div>
      </div>
    </Dialog>
  );
}

// Tools and use ----------------------------------------------------------------------------------

const SKILLS: [string, string, number, string][] = [
  ["selection", "Right tool", 25, "It picks the tools that help, and no others"],
  ["arguments", "Right details", 25, "It fills them in correctly at the first try"],
  ["completion", "Gets there", 20, "It does every step and ends with an answer"],
  ["results", "Uses what it gets", 15, "The answer says what the tools said"],
  ["parallel", "Several at once", 10, "It asks at the same time what does not depend on each other"],
  ["recovery", "After an error", 5, "It reads the error and does it right"],
];

function Skills({ board, lines }: { board: Board; lines: Lines }) {
  const rows = board.work.filter((w) => w.marks.selection !== null).map((w) => ({ line: lines(w.route_id), marks: w.marks }));
  const total = (marks: Work["marks"]) => {
    const known = SKILLS.filter(([id]) => marks[id] !== null);
    return known.reduce((n, [id, , weight]) => n + marks[id]! * weight, 0) / Math.max(1, known.reduce((n, s) => n + s[2], 0));
  };
  rows.sort((a, b) => total(b.marks) - total(a.marks));
  if (!rows.length)
    return (
      <Card>
        <Empty icon={Wrench} title="No model was tested with tools yet">
          The set “Working with tools” looks at six things: whether a model takes the right tool, fills it in correctly, gets to the end, uses the results, does several things at once and goes on after an error.
        </Empty>
      </Card>
    );
  return (
    <Table first="Model" columns={[["All", "By the weights in the other columns"], ...SKILLS.map(([, name, weight, tip]) => [`${name} (${weight}%)`, tip] as [string, string])]}>
      {rows.map(({ line, marks }) => (
        <tr key={line.id} className="border-b border-line last:border-0">
          <td className="max-w-64 py-1.5 pr-2 pl-4">
            <Name line={line} />
          </td>
          {[total(marks), ...SKILLS.map(([id]) => marks[id])].map((mark, i) => (
            <td key={i} className="p-0.5 text-center tabular-nums">
              {mark === null ? (
                <span className="text-faint" data-tip={i === 6 ? "It made no mistake it had to get over" : "Not tested"}>
                  –
                </span>
              ) : (
                <span style={heat(mark)} className={cx("flex h-9 items-center justify-center rounded-md", i === 0 && "font-semibold")}>
                  {hundred(mark)}
                </span>
              )}
            </td>
          ))}
          <td />
        </tr>
      ))}
    </Table>
  );
}

function InUse({ board, lines }: { board: Board; lines: Lines }) {
  if (!board.service.length)
    return (
      <Card>
        <Empty title="No request in the last 30 days" />
      </Card>
    );
  const work = new Map(board.work.map((w) => [w.route_id, w]));
  const Cell = ({ children, bad, tip }: { children: ReactNode; bad?: boolean; tip?: string }) => (
    <td className={cx("px-2 py-1.5 text-center tabular-nums", bad && "text-bad")} data-tip={tip}>
      {children}
    </td>
  );
  const some = (n: number, all: number) => (n ? percent(n / all) : <span className="text-faint">0%</span>);
  return (
    <div className="flex flex-col gap-3">
      <p className="text-[0.8125rem] text-faint">All requests of the last 30 days, not only tests. The same model can be quick at one provider and slow at another.</p>
      <Table
        first="Model"
        columns={[
          ["Requests"],
          ["Worked"],
          ["Provider down", "No answer, or it broke off"],
          ["Limit reached", "Too many at once, or the allowance was used up"],
          ["Bad tool calls", "Calls that could not be read"],
          ["First word"],
          ["Whole answer"],
          ["Tokens a second"],
          ["Requests for a right answer", "In the tests of the last three months"],
          ["Tokens for a right answer", "Read and written, in the tests of the last three months"],
          ["Charged", "What providers said they charged"],
        ]}
      >
        {[...board.service]
          .sort((a, b) => b.requests - a.requests)
          .map((s) => {
            const w = work.get(s.route_id);
            const right = w?.right || null;
            return (
              <tr key={s.route_id} className="lazy border-b border-line last:border-0">
                <td className="max-w-64 py-1.5 pr-2 pl-4">
                  <Name line={lines(s.route_id)} />
                </td>
                <Cell>{number(s.requests)}</Cell>
                <Cell>{percent(s.succeeded / s.requests)}</Cell>
                <Cell>{some(s.outages, s.requests)}</Cell>
                <Cell>{some(s.limits, s.requests)}</Cell>
                <Cell>{some(s.broken_calls, s.requests)}</Cell>
                <Cell>{s.first_token_ms === null ? "–" : took(s.first_token_ms)}</Cell>
                <Cell>{s.latency_ms === null ? "–" : took(s.latency_ms)}</Cell>
                <Cell>{s.tokens_per_second === null ? "–" : number(Math.round(s.tokens_per_second))}</Cell>
                <Cell tip={w && `${plural(w.retries ?? 0, "repeat")}, ${plural(w.shape_faults ?? 0, "answer")} in the wrong form, ${number(w.call_faults ?? 0)} of ${plural(w.calls ?? 0, "tool call")} filled in wrong`}>
                  {right && w!.requests !== null ? number(Math.round((w!.requests / right) * 10) / 10) : "–"}
                </Cell>
                <Cell>{right && w!.input_tokens !== null && w!.output_tokens !== null ? brief(Math.round((w!.input_tokens + w!.output_tokens) / right)) : "–"}</Cell>
                <Cell bad={!!s.cost_usd}>{s.cost_usd ? `$${s.cost_usd.toFixed(4)}` : "$0"}</Cell>
                <td />
              </tr>
            );
          })}
      </Table>
    </div>
  );
}

function Tests({ board }: { board: Board }) {
  const [open, setOpen] = useState<Test | null>(null);
  const { data } = useData<Seen>(open ? `/benchmarks/results${query({ route_id: "", test: open.id })}` : null, "words");
  return (
    <div className="flex flex-col gap-3">
      <p className="text-[0.8375rem] text-soft">
        Every answer is checked by fixed rules, never by another model. Code is really run. Change the tests or add your own in the <Link to="/settings/texts">settings under “Texts and roles”</Link>.
      </p>
      <Card className="grid gap-x-8 gap-y-5 p-5 sm:grid-cols-2 lg:grid-cols-3">
        {board.groups
          .map((g) => ({ g, tests: board.tests.filter((t) => t.group === g.id) }))
          .filter((x) => x.tests.length)
          .map(({ g, tests }) => (
            <section key={g.id}>
              <h3 className="mb-1 text-[0.8125rem] text-soft">{g.name}</h3>
              <ul>
                {tests.map((t) => (
                  <li key={t.id}>
                    <button type="button" onClick={() => setOpen(t)} className="flex w-full items-center gap-2 rounded-md px-1.5 py-1 text-left text-sm hover:bg-sunken">
                      <span className="min-w-0 flex-1">{t.name}</span>
                      {t.picture && <Eye size={13} className="text-faint" role="img" aria-label="with a picture" />}
                      {t.tools && <Wrench size={13} className="text-faint" role="img" aria-label="with tools" />}
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          ))}
      </Card>
      {open && (
        <Dialog title={open.name} width="44rem" onClose={() => setOpen(null)}>
          {data?.question ? <Asked q={data.question} /> : <Loading />}
        </Dialog>
      )}
    </div>
  );
}

// Starting ---------------------------------------------------------------------------------------

/** "It cannot see pictures: Llama 3.3 70B at Groq (3)" */
function LeftOutList({ list }: { list: LeftOut[] }) {
  const reasons = [...new Set(list.map((l) => l.why))];
  return (
    <ul className="flex flex-col gap-1.5 text-[0.8375rem]">
      {reasons.map((why) => (
        <li key={why}>
          <span className="font-medium">{why}</span>{" "}
          <span className="text-soft">
            {list
              .filter((l) => l.why === why)
              .map((l) => `${l.model} at ${l.provider} (${l.tests})`)
              .join(", ")}
          </span>
        </li>
      ))}
    </ul>
  );
}
const leftOut = (list: LeftOut[]) => list.reduce((n, l) => n + l.tests, 0);

function Setup({ board, models, first, onClose }: { board: Board; models: Model[]; first: Partial<Wish>; onClose: () => void }) {
  const [profile, setProfile] = useState(first.profile ?? "quick");
  const [some, setSome] = useState(first.routes?.length ? "some" : "all");
  const [routes, setRoutes] = useState<string[]>(first.routes ?? []);
  const [again, setAgain] = useState(first.again ?? false);
  const [text, setText] = useState("");
  const [plan, setPlan] = useState<Plan | null>(null);
  const [problem, setProblem] = useState("");
  const able = models.filter((m) => !m.simulated && (m.ready || m.later));
  const wish = JSON.stringify({ profile, routes: some === "some" ? routes : [], again } satisfies Wish);
  const none = some === "some" && !routes.length;
  useEffect(() => {
    if (none) return setPlan(null);
    let late = false;
    const wait = setTimeout(() => {
      post<Plan>("/benchmarks/plan", JSON.parse(wish)).then(
        (p) => !late && (setPlan(p), setProblem("")),
        (e) => !late && (setPlan(null), setProblem(asProblem(e).message)),
      );
    }, 120);
    return () => {
      late = true;
      clearTimeout(wait);
    };
  }, [wish, none]);
  const start = async () => {
    if (await attempt(() => post<{ id: string }>("/benchmarks/run", JSON.parse(wish)))) {
      go("/benchmarks", true);
      onClose();
    }
  };
  const found = able.filter((m) => `${m.name} ${m.provider}`.toLowerCase().includes(text.toLowerCase()));
  const chosen = board.profiles.find((p) => p.id === profile);
  return (
    <Dialog
      title="Test models"
      width="42rem"
      onClose={onClose}
      footer={
        <Button kind="main" data-first icon={FlaskConical} disabled={!plan?.today} onClick={start}>
          {plan?.today ? `Start with ${plural(plan.today, "request")}` : "Start"}
        </Button>
      }
    >
      <div className="flex flex-col gap-5">
        <div className="grid gap-1.5">
          <Select aria-label="Which tests" value={profile} options={board.profiles.map((p) => [p.id, `${p.name} (${plural(p.tests.length, "test")})`])} onPick={setProfile} />
          {chosen && <p className="text-[0.8125rem] text-soft">{chosen.about}</p>}
        </div>
        <div className="flex flex-col gap-2">
          <Segments label="Which models" value={some} onPick={setSome} options={[["all", `All free models (${able.length})`], ["some", "Choose"]]} />
          {some === "some" && (
            <>
              {able.length > 10 && <Search value={text} onChange={setText} placeholder="Search models" />}
              <ul className="grid max-h-52 gap-x-4 overflow-y-auto rounded-lg border border-line p-2 sm:grid-cols-2">
                {found.map((m) => (
                  <li key={m.id}>
                    <label className="flex items-center gap-2 rounded-md px-1.5 py-1 text-sm hover:bg-sunken">
                      <input type="checkbox" className="accent-accent" checked={routes.includes(m.id)} onChange={() => setRoutes((r) => (r.includes(m.id) ? r.filter((x) => x !== m.id) : [...r, m.id]))} />
                      <span className="min-w-0 truncate">
                        {m.name} <span className="text-faint">{m.provider}</span>
                      </span>
                    </label>
                  </li>
                ))}
              </ul>
            </>
          )}
        </div>
        <Switch on={again} onChange={setAgain} label="Ask again what was tested in the last 30 days" />
        <div className="min-h-32 border-t border-line pt-4 text-sm">
          {problem && <Notice tone="bad">{problem}</Notice>}
          {none && <p className="text-faint">Choose at least one model.</p>}
          {plan && plan.tests === 0 && <p>There is nothing to ask.</p>}
          {plan && plan.tests > 0 && (
            <div className="flex flex-col gap-3">
              <p>
                {plural(plan.tests, "test")} with about {plural(plan.requests, "request")}.{" "}
                {plan.today === 0
                  ? "Today's budget for tests is used up."
                  : plan.today < plan.requests
                    ? `${number(plan.today)} of them fit into today's budget. Start again tomorrow for the rest. What is done is not asked twice.`
                    : "All of it fits into today's budget."}
              </p>
              <table className="w-full text-[0.8375rem]">
                <thead>
                  <tr className="text-left text-[0.78rem] text-faint [&>th]:pb-1 [&>th]:font-medium [&>th:not(:first-child)]:text-right">
                    <th>Provider</th>
                    <th>Tests</th>
                    <th>Requests</th>
                    <th>Today</th>
                  </tr>
                </thead>
                <tbody className="[&_td]:py-0.5 [&_td:not(:first-child)]:text-right [&_td:not(:first-child)]:tabular-nums">
                  {plan.accounts.map((a) => (
                    <tr key={a.account_id}>
                      <td>{a.provider}</td>
                      <td>{number(a.tests)}</td>
                      <td>{number(a.requests)}</td>
                      <td>{number(a.today)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {plan && plan.left_out.length > 0 && (
            <div className="mt-3">
              <Fold title={`${plural(leftOut(plan.left_out), "test")} left out`}>
                <LeftOutList list={plan.left_out} />
              </Fold>
            </div>
          )}
          <p className="mt-3 text-[0.8125rem] text-faint">
            Tests stand back while you are working, and leave a part of every allowance to you. How much is up to you: <Link to="/settings/benchmarks">settings</Link>.
          </p>
        </div>
      </div>
    </Dialog>
  );
}

function AtWork({ run, name }: { run: TestRun; name: string }) {
  const r = run.report;
  const over = r.done + r.skipped;
  return (
    <Card className="flex flex-col gap-3 p-5">
      <div className="flex items-center gap-3">
        <Rotor size={22} turning />
        <div className="min-w-0 flex-1">
          <div className="font-medium">{name}</div>
          <div className="text-[0.8375rem] text-soft">
            {number(over)} of {plural(r.planned, "test")}, {number(r.right)} right
          </div>
        </div>
        <Button icon={CircleStop} onClick={() => attempt(() => post("/benchmarks/stop"))}>
          Stop
        </Button>
      </div>
      <div role="progressbar" aria-label="Tests done" aria-valuemin={0} aria-valuemax={r.planned} aria-valuenow={over} className="h-1.5 overflow-hidden rounded-full bg-sunken">
        <div className="h-full rounded-full bg-accent transition-[width]" style={{ width: percent(over / Math.max(1, r.planned)) }} />
      </div>
      <ul className="text-[0.8375rem] text-soft">
        {Object.entries(r.now).map(([account, n]) => (
          <li key={account}>
            {n.model} at {n.provider}: {n.waits ? "stands back while you are working" : n.test}
          </li>
        ))}
      </ul>
    </Card>
  );
}

function LastRun({ run, name }: { run: TestRun; name: string }) {
  const [word, tone] = runWord(run.status);
  const left = leftOut(run.report.left_out);
  return (
    <Fold
      title={
        <span className="font-normal text-soft">
          Last time: {name}, {when(run.created_at)}
        </span>
      }
      note={
        <Badge tone={tone}>
          {word}: {run.report.done} tests
        </Badge>
      }
    >
      <p className="mb-2 text-[0.8375rem]">
        {plural(run.report.done, "test")} with {plural(run.report.requests, "request")}, {number(run.report.right)} right.{left > 0 && ` ${plural(left, "test")} left out:`}
      </p>
      <LeftOutList list={run.report.left_out} />
    </Fold>
  );
}

type Tab = "" | "tools" | "use" | "tests";
const TABS: [Tab, string][] = [["", "Results"], ["tools", "Using tools"], ["use", "In use"], ["tests", "The tests"]];

export default function Benchmarks({ state }: { state: State }) {
  const tab = tabOf(usePlace().parts[1], TABS);
  const { data: board, error, reload } = useData<Board>("/benchmarks", "benchmarks", "words");
  const { data: models } = useModels();
  const [wish, setWish] = useState<Partial<Wish> | null>(null);
  const lines = useMemo<Lines>(() => {
    const known = new Map((models ?? []).map((m) => [m.id, m]));
    const names = new Map((board?.results ?? []).map((r) => [r.route_id, r.canonical_id]));
    return (id, canonical) => {
      const m = known.get(id);
      return { id, name: m?.name ?? canonical ?? names.get(id) ?? id.split(":").slice(1).join(":"), provider: m?.provider ?? "", gone: !!models && !m };
    };
  }, [models, board?.results]);
  const setName = (run: TestRun) => board?.profiles.find((p) => p.id === run.profile)?.name ?? "Single tests";
  const last = board?.runs[0];
  const able = state.accounts > 0;
  return (
    <Page
      wide
      title="Benchmarks"
      about="What the free models can really do, measured from this computer. The app picks models by these results."
      actions={
        able && (
          <Button kind="main" icon={FlaskConical} disabled={!board || !models || board.at_work} tip={board?.at_work ? "Tests are running" : undefined} onClick={() => setWish({})}>
            Test models
          </Button>
        )
      }
    >
      {error && <Trouble error={error} retry={reload} />}
      {!board && !error && <Loading />}
      {board && last && board.at_work && <AtWork run={last} name={setName(last)} />}
      {board && (
        <>
          <Tabs<Tab> value={tab} onPick={(t) => go(`/benchmarks${t ? `/${t}` : ""}`)} options={TABS} />
          {!able && tab !== "tests" ? (
            <Card>
              <Empty icon={FlaskConical} title="Nothing to test yet" action={<Link to="/providers">Connect a provider</Link>}>
                Practice answers are made up, so there is nothing to measure. As soon as a free account is connected, its models can be tested here.
              </Empty>
            </Card>
          ) : (
            <>
              {tab === "" && <Results board={board} lines={lines} onAgain={setWish} />}
              {tab === "tools" && <Skills board={board} lines={lines} />}
              {tab === "use" && <InUse board={board} lines={lines} />}
              {tab === "tests" && <Tests board={board} />}
            </>
          )}
          {tab === "" && last && !board.at_work && <LastRun run={last} name={setName(last)} />}
          {tab === "" && able && (
            <Switch
              on={state.settings.bench.automatic}
              onChange={(automatic) => attempt(() => change({ bench: { automatic } }))}
              label="Test new models by itself"
              note="Takes a first look at free models that were never tested, while nothing else is going on."
            />
          )}
        </>
      )}
      {wish && board && models && <Setup board={board} models={models} first={wish} onClose={() => setWish(null)} />}
    </Page>
  );
}
