// The plan of the model that is at work, above the message box, so that it is in sight however long the job is.

import { Check, ChevronDown, ListChecks } from "lucide-react";
import { useState } from "react";
import { type PlanStep, current, finished } from "../../lib/plan";
import { cx } from "../../ui";
import { Rotor } from "../../ui/rotor";

const SAYS = { done: "done", doing: "at work on it", todo: "open" };

export function PlanList({ steps, busy }: { steps: PlanStep[]; busy?: boolean }) {
  return (
    <ol className="flex flex-col gap-1 text-[0.8375rem]">
      {steps.map((s, i) => (
        <li key={i} className="flex items-start gap-2">
          <span role="img" aria-label={SAYS[s.state]} className="mt-0.5 grid size-4 shrink-0 place-items-center">
            {s.state === "done" ? <Check size={14} className="text-good" /> : s.state === "doing" ? <Rotor size={14} turning={busy} /> : <span className="size-1.5 rounded-full bg-strong" />}
          </span>
          <span className={cx("min-w-0 wrap-anywhere", s.state === "done" && "text-soft")}>{s.text}</span>
        </li>
      ))}
    </ol>
  );
}

export function PlanBar({ steps, busy }: { steps: PlanStep[]; busy: boolean }) {
  const [open, setOpen] = useState(false);
  const now = current(steps);
  return (
    <section aria-label="Plan" className="rounded-xl border border-line bg-panel shadow-card">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[0.8375rem]">
        <ListChecks size={15} aria-hidden className="shrink-0 text-faint" />
        <span className="shrink-0">
          {finished(steps)} of {steps.length} done
        </span>
        {!open && <span className="min-w-0 flex-1 truncate text-soft">{now ? now.text : "Everything on the plan is done."}</span>}
        <ChevronDown size={14} aria-hidden className={cx("ml-auto shrink-0 text-faint transition-transform", !open && "rotate-180")} />
      </button>
      {open && (
        <div className="max-h-[30vh] overflow-y-auto border-t border-line px-3 py-2.5">
          <PlanList steps={steps} busy={busy} />
        </div>
      )}
    </section>
  );
}
