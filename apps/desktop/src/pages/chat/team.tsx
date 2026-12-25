// The work of several agents in one answer: a plan with its tasks, or several opinions.

import { ChevronRight } from "lucide-react";
import { useState } from "react";
import { useData } from "../../lib/data";
import { type LiveRun, type LiveTask } from "../../lib/live";
import { Markdown } from "../../lib/markdown";
import type { Run, RunDetail, Task } from "../../lib/types";
import { taskActive, taskWord } from "../../lib/words";
import { Badge, Dot, Link, cx } from "../../ui";
import { StepLine } from "./steps";

/** Names of the jobs the engine gives itself. */
export function taskTitle(t: { key: string; title: string }): string {
  if (t.key === "~plan") return "Plan";
  if (t.key.startsWith("~check")) return "Check";
  if (t.key.startsWith("~judge")) return "Comparison";
  return t.title || t.key;
}

function TaskLine({ task, live, detail }: { task: Task; live: LiveTask | undefined; detail: RunDetail }) {
  const [open, setOpen] = useState(false);
  const status = live && taskActive(task.status) ? live.status : task.status;
  const [word, tone] = taskWord(status);
  const route = task.output?.route || live?.route?.model || detail.requests.findLast((r) => r.task_id === task.id)?.model;
  const tools = detail.tools.filter((t) => t.task_id === task.id);
  const text = task.output?.report || live?.text || "";
  return (
    <li>
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex w-full items-center gap-2.5 rounded-lg px-2 py-1.5 text-left text-sm hover:bg-sunken">
        <Dot tone={tone} pulse={taskActive(status)} label={word} />
        <span className="min-w-0 flex-1 truncate">{taskTitle(task)}</span>
        <span className="hidden truncate text-[0.8rem] text-faint sm:block">{route}</span>
        <span className={cx("text-[0.8rem]", tone === "bad" ? "text-bad" : "text-faint")}>{word}</span>
        <ChevronRight size={13} aria-hidden className={cx("text-faint transition-transform", open && "rotate-90")} />
      </button>
      {open && (
        <div className="flex flex-col gap-2 py-1 pr-2 pl-6.5">
          {task.objective && !task.key.startsWith("~") && <p className="text-[0.8125rem] whitespace-pre-wrap text-soft">{task.objective}</p>}
          {tools.length > 0 && (
            <div>
              {tools.map((t) => (
                <StepLine key={t.id} name={t.tool} args={t.arguments} status={t.status} summary={t.result?.summary} error={t.error} ms={t.duration_ms} result={t.result?.text} execution={t.id} run={task.run_id} />
              ))}
            </div>
          )}
          {text && <Markdown text={text} live={taskActive(status)} className="border-l-2 border-line pl-3.5 text-[0.9rem]" />}
          {task.error && <p className="text-[0.8125rem] text-bad">{task.error}</p>}
          {task.output?.limited && <p className="text-[0.8125rem] text-warn">{task.output.limited}</p>}
          {!text && !tools.length && !task.error && <p className="text-[0.8125rem] text-faint">Nothing to show yet.</p>}
        </div>
      )}
    </li>
  );
}

export function Team({ run, live }: { run: Run; live: LiveRun | undefined }) {
  const { data } = useData<RunDetail>(`/runs/${run.id}`, `run:${run.id}`);
  if (!data?.tasks.length) return null;
  const consensus = run.mode === "consensus";
  const real = data.tasks.filter((t) => (consensus ? t.key.startsWith("~voice") : !t.key.startsWith("~")));
  const done = real.filter((t) => t.status === "COMPLETED").length;
  return (
    <section className="rounded-xl border border-line bg-panel p-1.5">
      <header className="flex items-center gap-2 px-2 pt-1 pb-1.5 text-[0.8125rem] text-soft">
        <span className="font-medium text-text">{consensus ? "Opinions" : "Team"}</span>
        <span>
          {done} of {real.length || "?"} {consensus ? "are in" : "tasks done"}
        </span>
        {data.has_copy && <Badge tip="The agents work in a copy of your project. Your files change only when you say yes at the end.">in a copy</Badge>}
        <Link to={`/runs/${run.id}`} className="ml-auto text-[0.8125rem] no-underline hover:underline touch:py-2">
          Everything about this run
        </Link>
      </header>
      <ul>
        {data.tasks.map((t) => (
          <TaskLine key={t.id} task={t} live={live?.tasks.find((l) => l.id === t.id)} detail={data} />
        ))}
      </ul>
    </section>
  );
}
