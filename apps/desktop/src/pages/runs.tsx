import { Bot, CircleStop, Download, FolderOpen, MessageSquare, Pause, Play, Plus, RotateCcw, Trash2 } from "lucide-react";
import { type ReactNode, useMemo, useState } from "react";
import { ApprovalCard } from "../approvals";
import { far, get, post, remove, save } from "../lib/api";
import { useData } from "../lib/data";
import { brief, plural, size, time, took, until, when } from "../lib/format";
import { type LiveRun, useRun } from "../lib/live";
import { Markdown } from "../lib/markdown";
import { go, tabOf, usePlace } from "../lib/route";
import { MODES, modeName, useAppState, useProjects } from "../lib/state";
import type { LiveEvent, Mode, OpenConversation, Run, RunDetail, RunRequest, Task } from "../lib/types";
import { canResume, isActive, isFinal, purposeWord, runWord, taskActive, taskWord } from "../lib/words";
import { Badge, Button, Card, Dialog, Dot, Empty, Field, Fold, IconButton, Input, Link, Loading, Notice, Page, Segments, Tabs, TextArea, Trouble, ask, attempt, cx } from "../ui";
import { Reason } from "./chat/inspector";
import { ProjectPicker } from "./chat/pickers";
import { StepLine, useToolTitles } from "./chat/steps";
import { taskTitle } from "./chat/team";
import { Plans } from "./planned";

// The list ---------------------------------------------------------------------------------------

const PAGE = 60;
/** Where the changes of a run are. `alone`: nobody could ask the user whether a team's changes may come into the project. */
export function whereNow(applied: boolean | null | undefined, alone?: boolean): string {
  if (applied === false) return alone ? "These changes need your yes, and nobody could ask you. So your project is as it was, and they are kept in the file changes.patch." : "You did not take these changes over, so your project is as it was.";
  return applied ? "These changes are in your project." : "Changed in the folder itself.";
}

/** `planned`: only what this planned job has started. */
export function RunList({ project = null, planned = null, open = false, chosen }: { project?: string | null; planned?: string | null; open?: boolean; chosen?: string }) {
  const base = `/runs?limit=${PAGE}${project ? `&project_id=${project}` : ""}${planned ? `&planned=${encodeURIComponent(planned)}` : ""}${open ? "&open=true" : ""}`;
  const { data, error, reload } = useData<Run[]>(base, "runs");
  const projects = useProjects().data ?? [];
  const [older, setOlder] = useState<Run[]>([]);
  const [more, setMore] = useState(true);
  if (error) return <Trouble error={error} retry={reload} />;
  if (!data) return <Loading />;
  const known = new Set(data.map((r) => r.id));
  const all = [...data, ...older.filter((r) => !known.has(r.id))];
  if (!all.length) return <Empty icon={Bot} title={open ? "Nothing is at work" : "No job yet"} />;
  return (
    <ul>
      {all.map((r) => {
        const [word, tone] = runWord(r.status);
        return (
          <li key={r.id} className="lazy border-b border-line last:border-0">
            <Link to={`/runs/${r.id}`} aria-current={chosen === r.id || undefined} className={cx("flex items-start gap-3 px-3.5 py-2.5 text-text no-underline", chosen === r.id ? "bg-tint" : "hover:bg-sunken")}>
              <span className="mt-1.5">
                <Dot tone={tone} pulse={isActive(r.status)} label={word} />
              </span>
              <span className="min-w-0 flex-1">
                <span className="line-clamp-2 text-sm">{r.objective}</span>
                <span className="block truncate text-[0.8rem] text-faint">
                  {modeName(r.mode)} · {word} · {when(r.created_at)}
                  {!project && r.project_id && ` · ${projects.find((p) => p.id === r.project_id)?.name ?? ""}`}
                  {!planned && r.options.planned && " · planned"}
                  {r.options.program && ` · from ${r.options.program.name}`}
                </span>
              </span>
            </Link>
          </li>
        );
      })}
      {more && all.length >= PAGE && (
        <li className="p-2 text-center">
          <Button
            small
            kind="quiet"
            onClick={async () => {
              const next = await get<Run[]>(`${base}&before=${all[all.length - 1].created_at}`);
              setOlder([...older, ...next]);
              setMore(next.length >= PAGE);
            }}
          >
            Show older ones
          </Button>
        </li>
      )}
    </ul>
  );
}

// The plan as a picture --------------------------------------------------------------------------

const W = 196;
const H = 62;
const GAP = 52;
const ROW = 12;

/** Column by column: a task stands to the right of everything it waits for. */
export function layout(tasks: { id: string; depends_on: [string, boolean][] }[]) {
  const by = new Map(tasks.map((t) => [t.id, t]));
  const columns = new Map<string, number>();
  const column = (id: string, seen: string[]): number => {
    const known = columns.get(id);
    if (known !== undefined) return known;
    const before = (by.get(id)?.depends_on ?? []).map(([d]) => d).filter((d) => by.has(d) && !seen.includes(d));
    const at = before.length ? Math.max(...before.map((d) => column(d, [...seen, id]))) + 1 : 0;
    columns.set(id, at);
    return at;
  };
  const filled: number[] = [];
  return tasks.map((t) => {
    const x = column(t.id, []);
    const y = filled[x] ?? 0;
    filled[x] = y + 1;
    return { id: t.id, x: x * (W + GAP), y: y * (H + ROW) };
  });
}

function Graph({ tasks, live, detail, chosen, onPick }: { tasks: Task[]; live: LiveRun | undefined; detail: RunDetail; chosen: string | null; onPick: (id: string) => void }) {
  const places = useMemo(() => new Map(layout(tasks).map((p) => [p.id, p])), [tasks]);
  const width = Math.max(...[...places.values()].map((p) => p.x)) + W;
  const height = Math.max(...[...places.values()].map((p) => p.y)) + H;
  return (
    <div className="overflow-x-auto p-4">
      <div className="relative" style={{ width, height }}>
        <svg width={width} height={height} className="absolute inset-0" aria-hidden>
          {tasks.flatMap((t) =>
            t.depends_on.map(([from]) => {
              const a = places.get(from);
              const b = places.get(t.id)!;
              if (!a) return null;
              const [x1, y1, x2, y2] = [a.x + W, a.y + H / 2, b.x, b.y + H / 2];
              return <path key={`${from}${t.id}`} d={`M${x1} ${y1}C${x1 + GAP * 0.6} ${y1} ${x2 - GAP * 0.6} ${y2} ${x2} ${y2}`} fill="none" stroke={chosen === t.id || chosen === from ? "var(--accent)" : "var(--strong)"} strokeWidth={1.5} />;
            }),
          )}
        </svg>
        {tasks.map((t) => {
          const p = places.get(t.id)!;
          const now = live?.tasks.find((l) => l.id === t.id);
          const status = now && taskActive(t.status) ? now.status : t.status;
          const [word, tone] = taskWord(status);
          const model = t.output?.route || now?.route?.model || detail.requests.findLast((r) => r.task_id === t.id)?.model;
          return (
            <button
              key={t.id}
              type="button"
              aria-pressed={chosen === t.id}
              data-tip={t.output?.route || undefined}
              onClick={() => onPick(t.id)}
              style={{ left: p.x, top: p.y, width: W, height: H }}
              className={cx("absolute flex flex-col justify-center rounded-xl border bg-raised px-3 text-left shadow-card transition-colors", chosen === t.id ? "border-accent outline-1 outline-accent" : "border-line hover:border-strong")}
            >
              <span className="flex items-center gap-2 text-[0.8375rem] font-medium">
                <Dot tone={tone} pulse={taskActive(status)} label={word} />
                <span className="truncate">{taskTitle(t)}</span>
              </span>
              {/* No room for the provider too: it is in the tooltip and in the details below. */}
              <span className="truncate pl-4 text-[0.75rem] text-faint">{model?.replace(/ at .*$/, "") ?? word}</span>
            </button>
          );
        })}
      </div>
    </div>
  );
}

function OneTask({ task: t, tasks, live, detail, idle }: { task: Task; tasks: Task[]; live: LiveRun | undefined; detail: RunDetail; idle: boolean }) {
  const now = live?.tasks.find((l) => l.id === t.id);
  const status = now && taskActive(t.status) ? now.status : t.status;
  const [word, tone] = taskWord(status);
  const tools = detail.tools.filter((x) => x.task_id === t.id);
  const requests = detail.requests.filter((r) => r.task_id === t.id);
  const text = t.output?.report || now?.text || "";
  const waits = t.depends_on.map(([d]) => tasks.find((x) => x.id === d)).filter((x) => !!x);
  return (
    <div className="flex flex-col gap-3 border-t border-line p-4">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="text-[0.95rem]">{taskTitle(t)}</h3>
        <Badge tone={tone}>{word}</Badge>
        {t.role && !t.key.startsWith("~") && <Badge>{t.role}</Badge>}
        <span className="text-[0.8125rem] text-faint">
          {t.started_at && (t.completed_at ? took(t.completed_at - t.started_at) : `since ${time(t.started_at)}`)}
          {t.attempts > 1 && ` · tried ${t.attempts} times`}
        </span>
        {idle && ["FAILED", "BLOCKED", "PARTIALLY_COMPLETED", "CANCELLED"].includes(t.status) && (
          <Button small icon={RotateCcw} className="ml-auto" onClick={() => attempt(() => post(`/tasks/${t.id}/retry`))}>
            Try again
          </Button>
        )}
      </div>
      {t.objective && !t.key.startsWith("~") && <p className="text-[0.8375rem] whitespace-pre-wrap text-soft">{t.objective}</p>}
      {(waits.length > 0 || t.spec.done_when?.length > 0 || t.spec.files?.length > 0 || t.output?.route) && (
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-[0.8375rem] [&>dt]:text-faint">
          {t.output?.route && (
            <>
              <dt>Model</dt>
              <dd>{t.output.route}</dd>
            </>
          )}
          {waits.length > 0 && (
            <>
              <dt>Needs</dt>
              <dd>{waits.map((w) => taskTitle(w)).join(", ")}</dd>
            </>
          )}
          {t.spec.done_when?.length > 0 && (
            <>
              <dt>Done when</dt>
              <dd>{t.spec.done_when.join("; ")}</dd>
            </>
          )}
          {t.spec.files?.length > 0 && (
            <>
              <dt>Files</dt>
              <dd className="font-mono text-[0.8rem]">{t.spec.files.join(", ")}</dd>
            </>
          )}
        </dl>
      )}
      {t.error && <Notice tone="bad">{t.error}</Notice>}
      {t.output?.limited && <Notice tone="warn">{t.output.limited}</Notice>}
      {text && <Markdown text={text} live={taskActive(status)} className="text-[0.9rem]" />}
      {tools.length > 0 && (
        <Fold title="Tools" note={String(tools.length)} open={!text}>
          {tools.map((x) => (
            <StepLine key={x.id} name={x.tool} args={x.arguments} status={x.status} summary={x.result?.summary} error={x.error} ms={x.duration_ms} result={x.result?.text} execution={x.id} run={t.run_id} changed={!!x.result?.changes?.length} undone={!!x.result?.undone} />
          ))}
        </Fold>
      )}
      {requests.length > 0 && (
        <Fold title="Models" note={String(requests.length)}>
          <Requests list={requests} />
        </Fold>
      )}
    </div>
  );
}

function Requests({ list }: { list: RunRequest[] }) {
  return (
    <ul className="flex flex-col">
      {list.map((r) => (
        <li key={r.id} className="border-b border-line py-1 last:border-0">
          <details>
            <summary className="flex items-center gap-3 rounded-md px-1.5 py-0.5 text-[0.8375rem] hover:bg-sunken">
              <Dot tone={r.status === "succeeded" ? "good" : r.status === "running" ? "accent" : r.status === "failed" ? "bad" : "plain"} label={r.status} />
              <span className="min-w-0 flex-1 truncate">
                {r.model} {r.simulated && <Badge tone="warn">practice</Badge>} <span className="text-faint">{purposeWord[r.purpose] ?? r.purpose}</span>
              </span>
              <span className="text-faint tabular-nums">{r.input_tokens !== null || r.output_tokens !== null ? `${brief(r.input_tokens ?? 0)} in, ${brief(r.output_tokens ?? 0)} out` : ""}</span>
              <span className="w-14 text-right text-faint tabular-nums">{r.latency_ms ? took(r.latency_ms) : ""}</span>
            </summary>
            <div className="max-w-xl py-1 pl-5">
              {r.error && <p className="text-[0.8125rem] text-bad">{r.error}</p>}
              {r.why && <Reason why={r.why} />}
            </div>
          </details>
        </li>
      ))}
    </ul>
  );
}

// What happened, line by line --------------------------------------------------------------------

function sentence(e: LiveEvent, titles: Map<string, string>): string | null {
  switch (e.type) {
    case "run_started":
      return "Started";
    case "plan_ready":
      return `The plan has ${plural(e.tasks, "task")}`;
    case "task_changed":
      return `${e.title}: ${taskWord(e.status)[0].toLowerCase()}`;
    case "route_selected":
      return `${e.model} at ${e.provider} was picked. ${e.why}`;
    case "route_failed":
      return `It did not work there: ${e.message}`;
    case "tool_execution_completed":
      return `${titles.get(e.name) ?? e.name}: ${e.summary}`;
    case "approval_requested":
      return `Asked you: ${e.summary}`;
    case "approval_resolved":
      return `You answered: ${{ APPROVED: "yes", DENIED: "no" }[e.state] ?? e.state.toLowerCase()}`;
    case "artifact_added":
      return `New file: ${e.name}`;
    case "waiting":
      return `Waiting: ${e.reason}`;
    case "loading":
      return e.reason || null;
    case "warning":
      return e.message;
    case "error":
      return `${e.message} ${e.advice}`;
    case "run_changed":
      return `${runWord(e.status)[0]}${e.note ? `: ${e.note}` : ""}`;
    case "run_completed":
      return runWord(e.status)[0];
    case "run_cancelled":
      return "Stopped";
    default:
      return null;
  }
}
function History({ events }: { events: LiveEvent[] }) {
  const titles = useToolTitles();
  const all = events.map((e) => ({ e, text: sentence(e, titles) })).filter((x) => x.text);
  return (
    <ol className="flex flex-col gap-0.5 text-[0.8375rem]">
      {all.map(({ e, text }) => (
        <li key={e.seq} className="flex gap-3">
          <time className="w-18 shrink-0 text-faint tabular-nums">{time(e.at)}</time>
          <span className={cx("min-w-0 wrap-anywhere", (e.type === "error" || e.type === "route_failed") && "text-bad", e.type === "warning" && "text-warn")}>{text}</span>
        </li>
      ))}
    </ol>
  );
}

// One run ----------------------------------------------------------------------------------------

interface Changed {
  path: string;
  kind?: string;
  plus?: number;
  minus?: number;
}
const Part = ({ title, children }: { title: string; children: ReactNode }) => (
  <Card className="p-4">
    <h2 className="mb-2 text-[0.95rem]">{title}</h2>
    {children}
  </Card>
);

function Detail({ id }: { id: string }) {
  const { data, error, reload } = useData<RunDetail>(`/runs/${id}`, `run:${id}`, "runs");
  const live = useRun(id);
  const { data: state } = useAppState();
  const projects = useProjects().data ?? [];
  const [picked, setPicked] = useState<string | null>(null);
  const talk = useData<OpenConversation>(data?.run.conversation_id ? `/conversations/${data.run.conversation_id}` : null, "conversations", `run:${id}`).data;
  if (error)
    return (
      <div className="p-6">
        <Trouble error={error} retry={reload} />
      </div>
    );
  if (!data) return <Loading />;
  const run = data.run;
  const status = live && !live.done ? live.status : run.status;
  const [word, tone] = runWord(status);
  const act = (what: string, done?: string) => attempt(() => post(`/runs/${id}/${what}`), done);
  const questions = state?.approvals.filter((a) => a.run_id === id) ?? [];
  const tasks = data.tasks.filter((t) => !t.parent_task_id);
  const drawn = tasks.filter((t) => !t.key.startsWith("~") || t.key.startsWith("~voice") || t.key.startsWith("~judge"));
  const chosen = data.tasks.find((t) => t.id === picked) ?? drawn.find((t) => taskActive(t.status)) ?? drawn.at(-1) ?? tasks[0];
  const answer = talk?.messages.findLast((m) => m.run_id === id && m.role === "assistant" && m.parts.some((p) => p.type === "text" && p.text));
  const text = answer?.parts.map((p) => (p.type === "text" ? p.text : "")).join("") || (status !== run.status || isActive(status) ? live?.main.text : "") || "";
  const result = (run.result ?? {}) as { changed?: Changed[]; applied?: boolean | null; tests?: boolean | null; faults?: string[]; note?: string | null };
  const loose = data.requests.filter((r) => !r.task_id);
  const alone = data.tools.filter((x) => !x.task_id);
  const sum = (f: "input_tokens" | "output_tokens") => data.requests.reduce((n, r) => n + (r[f] ?? 0), 0);
  const project = projects.find((p) => p.id === run.project_id);
  const plan = drawn.length > 0 && (
      <Card>
        <h2 className="px-4 pt-3 text-[0.95rem]">{run.mode === "consensus" ? "Opinions" : "Plan"}</h2>
        <Graph tasks={drawn} live={live} detail={data} chosen={chosen?.id ?? null} onPick={setPicked} />
        {tasks.length > drawn.length && (
          <div className="flex flex-wrap gap-1.5 px-4 pb-3">
            {tasks
              .filter((t) => !drawn.includes(t))
              .map((t) => (
                <Button key={t.id} small kind={chosen?.id === t.id ? "plain" : "quiet"} onClick={() => setPicked(t.id)}>
                  <Dot tone={taskWord(t.status)[1]} pulse={taskActive(t.status)} label={taskWord(t.status)[0]} /> {taskTitle(t)}
                </Button>
              ))}
          </div>
        )}
        {chosen && <OneTask key={chosen.id} task={chosen} tasks={data.tasks} live={live} detail={data} idle={!data.at_work} />}
      </Card>
    );
  return (
    <div className="flex flex-col gap-5 px-4 pt-5 pb-14 sm:px-6">
      <header>
        <div className="flex flex-wrap items-start gap-3">
          <h1 className="min-w-0 flex-1 text-lg wrap-anywhere whitespace-pre-wrap">{run.objective.length > 400 ? `${run.objective.slice(0, 400)}…` : run.objective}</h1>
          <div className="flex flex-wrap gap-2">
            {isActive(status) && run.mode === "deep-work" && (
              <Button icon={Pause} tip="Lets the tasks that are running finish, then waits" onClick={() => act("pause", "It pauses as soon as the running tasks are done.")}>
                Pause
              </Button>
            )}
            {isActive(status) && (
              <Button kind="bad" icon={CircleStop} onClick={() => act("cancel")}>
                Stop
              </Button>
            )}
            {canResume(status) && (
              <Button kind="main" icon={Play} onClick={() => act("resume")}>
                Go on
              </Button>
            )}
            {run.conversation_id && (
              <Button icon={MessageSquare} onClick={() => go(`/chat/${run.conversation_id}`)}>
                Chat
              </Button>
            )}
            {!isActive(status) && (
              <IconButton
                icon={Trash2}
                label="Delete this job"
                onClick={async () => {
                  const yes = await ask({ title: "Delete this job?", text: "What it did and the files it made here are deleted. The chat and your project stay.", yes: "Delete", bad: true });
                  if (yes !== null && (await attempt(() => remove(`/runs/${id}`).then(() => true)))) go("/runs", true);
                }}
              />
            )}
          </div>
        </div>
        <p className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[0.8375rem] text-soft">
          <Badge tone={tone}>{word}</Badge>
          <span>{modeName(run.mode)}</span>
          {project && <Link to={`/projects/${project.id}`}>{project.name}</Link>}
          {run.options.planned && <Link to="/runs/planned">Planned: {run.options.planned.name}</Link>}
          {run.options.program && <Link to="/settings/api">From {run.options.program.name}</Link>}
          <span>{when(run.created_at)}</span>
          {run.started_at && run.completed_at && <span>took {took(run.completed_at - run.started_at)}</span>}
          <span>
            {plural(data.requests.length, "request")}, {brief(sum("input_tokens"))} tokens read, {brief(sum("output_tokens"))} written
          </span>
        </p>
      </header>
      {status === "WAITING_FOR_QUOTA" && (
        <Notice tone="warn">
          Every fitting allowance is used up. {run.options.resume_at ? `It goes on ${until(run.options.resume_at)}` : "It goes on when one is back"}
          {state?.settings.agents.go_on ? " by itself." : ", when you press “Go on”."} Everything done so far is kept.
        </Notice>
      )}
      {status === "WAITING_FOR_ANSWER" && (
        <Notice tone="warn" action={<Link to={`/chat/${run.conversation_id}`}>Open the chat</Link>}>
          The text for this question is written. Take it to the website and bring the answer back.
        </Notice>
      )}
      {status === "INTERRUPTED" && <Notice tone="warn">The app was closed in the middle of this job. Finished tasks are kept, and nothing that changed something runs twice.</Notice>}
      {run.error && <Notice tone="bad">{run.error}</Notice>}
      {questions.map((a) => (
        <ApprovalCard key={a.id} a={a} />
      ))}
      {!isFinal(status) && plan}
      {text && (
        <Part title="Answer">
          <Markdown text={text} live={isActive(status)} />
        </Part>
      )}
      {(result.changed?.length ?? 0) > 0 && (
        <Part title="Changed files">
          <p className="mb-2 text-sm text-soft">
            {whereNow(result.applied, run.options.alone)}
            {result.tests === true && " The project's tests passed."}
            {result.tests === false && " The project's tests did not pass."}
          </p>
          <ul className="font-mono text-[0.82rem]">
            {result.changed!.map((f) => (
              <li key={f.path} className="flex items-baseline gap-3">
                {project && f.kind !== "gone" ? <Link to={`/projects/${project.id}/files?path=${encodeURIComponent(f.path)}`}>{f.path}</Link> : <span>{f.path}</span>}
                <span className="font-sans text-faint">{f.kind}</span>
                {!!f.plus && <span className="text-good">+{f.plus}</span>}
                {!!f.minus && <span className="text-bad">−{f.minus}</span>}
              </li>
            ))}
          </ul>
          {data.has_copy && !far && (
            <Button small className="mt-3" icon={FolderOpen} onClick={() => attempt(() => post("/system/open", { what: "copy", id }))}>
              Open the agents' copy
            </Button>
          )}
        </Part>
      )}
      {(result.faults?.length ?? 0) > 0 && (
        <Part title="Still wrong">
          <ul className="list-disc pl-5 text-sm">
            {result.faults!.map((f) => (
              <li key={f}>{f}</li>
            ))}
          </ul>
        </Part>
      )}
      {isFinal(status) && plan}
      {data.artifacts.length > 0 && (
        <Part title="Files">
          <ul className="flex flex-wrap gap-2">
            {data.artifacts.map((a) => (
              <li key={a.id}>
                <Button small icon={Download} onClick={() => attempt(() => save(`/files/${a.id}`, a.name))}>
                  {a.name} <span className="text-faint">{size(a.size)}</span>
                </Button>
              </li>
            ))}
          </ul>
        </Part>
      )}
      {alone.length > 0 && (
        <Part title="Tools">
          {alone.map((x) => (
            <StepLine key={x.id} name={x.tool} args={x.arguments} status={x.status} summary={x.result?.summary} error={x.error} ms={x.duration_ms} result={x.result?.text} execution={x.id} run={id} changed={!!x.result?.changes?.length} undone={!!x.result?.undone} />
          ))}
        </Part>
      )}
      {loose.length > 0 && (
        <Part title="Models">
          <Requests list={loose} />
        </Part>
      )}
      <Card className="p-3">
        <Fold title="Everything that happened" note={isFinal(status) ? undefined : "live"}>
          <History events={data.events} />
        </Fold>
      </Card>
    </div>
  );
}

// A new job --------------------------------------------------------------------------------------

function NewJob({ onClose }: { onClose: () => void }) {
  const [text, setText] = useState("");
  const [mode, setMode] = useState<Mode>("deep-work");
  const [project, setProject] = useState<string | null>(null);
  const [most, setMost] = useState("");
  const [busy, setBusy] = useState(false);
  const { data: state } = useAppState();
  const start = async () => {
    setBusy(true);
    const requests = Math.round(Number(most)) || undefined;
    const run = await attempt(() => post<Run>("/runs", { text, mode, project_id: project, options: requests ? { requests } : {} }));
    setBusy(false);
    if (run) go(`/runs/${run.id}`);
  };
  return (
    <Dialog
      title="New job"
      width="38rem"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} disabled={!text.trim()} onClick={start}>
            Start
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label="What should be done?" note="Say what the result has to look like. The more exact, the better the plan.">
          {(id) => <TextArea id={id} autoFocus value={text} style={{ minHeight: "8em" }} placeholder="For example: Read all files in the folder “feedback” and write a report with the ten most frequent wishes, each with two quotes." onChange={(e) => setText(e.target.value)} />}
        </Field>
        <div className="flex flex-wrap items-center gap-3">
          <Segments<Mode> label="Mode" value={mode} onPick={setMode} options={MODES.filter((m) => ["deep-work", "consensus", "coding"].includes(m.id)).map((m) => [m.id, m.name])} />
          <ProjectPicker project={project} onPick={setProject} />
        </div>
        <p className="text-[0.8125rem] text-faint">{MODES.find((m) => m.id === mode)?.about}</p>
        <Field label="Requests, at most" note="So that one job cannot use up all your free allowances.">
          {(id) => <Input id={id} className="w-28!" inputMode="numeric" value={most} placeholder={String(state?.settings.agents.run_requests || "no limit")} onChange={(e) => setMost(e.target.value)} />}
        </Field>
      </div>
    </Dialog>
  );
}

const TABS: [string, string][] = [["", "Runs"], ["planned", "Planned"]];
const ABOUT: Record<string, string> = {
  "": "Everything the app has worked on: what was planned, which models did it, and what came out. Bigger jobs are done by a team of agents.",
  planned: "Jobs that start by themselves: at a set time, when files of a project change, or when a free allowance is back.",
};

function All({ planned, making }: { planned: string | null; making: boolean }) {
  const [open, setOpen] = useState<"all" | "open">("all");
  return (
    <>
      <div className="flex flex-wrap items-center gap-3">
        <Segments label="Show" value={open} onPick={setOpen} options={[["all", "All"], ["open", "Open"]]} />
        {planned && (
          <span className="flex items-center gap-2 text-sm text-soft">
            Only what one planned job has done.
            <Button small kind="quiet" onClick={() => go("/runs")}>
              Show all
            </Button>
          </span>
        )}
      </div>
      <Card>
        <RunList key={`${open} ${planned}`} open={open === "open"} planned={planned} />
      </Card>
      {making && <NewJob onClose={() => go("/runs", true)} />}
    </>
  );
}

export default function Runs() {
  const place = usePlace();
  const id = place.parts[1];
  const tab = tabOf(id, TABS);
  if (!id || tab)
    return (
      <Page
        title="Agent runs"
        about={ABOUT[tab]}
        actions={
          <Button kind="main" icon={Plus} onClick={() => go(tab ? "/runs/planned?new" : "/runs?new")}>
            {tab ? "Plan a job" : "New job"}
          </Button>
        }
      >
        <Tabs value={tab} options={TABS} onPick={(to) => go(to ? `/runs/${to}` : "/runs")} />
        {tab ? <Plans /> : <All planned={place.query.get("planned")} making={place.query.has("new")} />}
      </Page>
    );
  return (
    <>
      <aside aria-label="Jobs" className="flex w-76 shrink-0 flex-col border-r border-line max-lg:hidden">
        <div className="flex h-12 shrink-0 items-center gap-2 border-b border-line px-3">
          <h2 className="flex-1 text-sm">
            <Link to="/runs" className="text-text no-underline hover:underline">
              Agent runs
            </Link>
          </h2>
          <IconButton small icon={Plus} label="New job" onClick={() => go("/runs?new")} />
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto">
          <RunList chosen={id} />
        </div>
      </aside>
      <main className="min-w-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-5xl">
          <Detail key={id} id={id} />
        </div>
      </main>
    </>
  );
}
