// What agents did with tools, one line each, with everything behind it when it is opened.

import { Ban, Check, ChevronRight, CircleHelp, ShieldQuestion, Undo2, X } from "lucide-react";
import { type ReactNode, useMemo, useState } from "react";
import { post } from "../../lib/api";
import { useData } from "../../lib/data";
import { took } from "../../lib/format";
import { Code } from "../../lib/highlight";
import { useTools } from "../../lib/state";
import type { ExecutionStatus, RunDetail } from "../../lib/types";
import { executionWord, gist } from "../../lib/words";
import { Button, CopyButton, attempt, cx } from "../../ui";
import { Rotor } from "../../ui/rotor";

export function StepIcon({ status }: { status: ExecutionStatus | null }) {
  const [word] = status ? executionWord(status) : [""];
  const icon = (() => {
    switch (status) {
      case "REQUESTED":
      case "APPROVED":
      case "RUNNING":
        return <Rotor size={14} turning />;
      case "APPROVAL_PENDING":
        return <ShieldQuestion size={14} className="text-warn" />;
      case "FAILED":
        return <X size={14} className="text-bad" />;
      case "DENIED":
      case "CANCELLED":
        return <Ban size={13} className="text-faint" />;
      case "OUTCOME_UNKNOWN":
        return <CircleHelp size={14} className="text-warn" />;
      default:
        return <Check size={14} className="text-faint" />;
    }
  })();
  return (
    <span role="img" aria-label={word} className="grid size-4 shrink-0 place-items-center">
      {icon}
    </span>
  );
}

export function useToolTitles() {
  const { data } = useTools();
  return useMemo(() => new Map(Object.entries(data?.titles ?? {})), [data]);
}

const looksLikeDiff = (text: string) => /^@@ /m.test(text) && /^[+-]/m.test(text);

/** The result as a person wants to read it: a change in colours, everything else as it is. */
export function Result({ text }: { text: string }) {
  return (
    <div className="group/result relative">
      <Code text={text} lang={looksLikeDiff(text) ? "diff" : ""} className="max-h-80 overflow-y-auto rounded-lg bg-sunken px-3.5 py-2 text-[0.8rem] whitespace-pre-wrap wrap-anywhere" />
      <div className="absolute top-1 right-1 opacity-0 group-focus-within/result:opacity-100 group-hover/result:opacity-100 touch:opacity-100">
        <CopyButton text={text} />
      </div>
    </div>
  );
}

export interface StepProps {
  name: string;
  args: Record<string, unknown> | null;
  /** The text of the arguments, when it is not valid JSON or not complete. */
  raw?: string;
  status: ExecutionStatus | null;
  summary?: string | null;
  error?: string | null;
  ms?: number | null;
  result?: string | null;
  execution?: string | null;
  run?: string | null;
  changed?: boolean;
  undone?: boolean;
}
export function StepLine(s: StepProps) {
  const [open, setOpen] = useState(false);
  const titles = useToolTitles();
  const about = gist(s.args) || s.summary || "";
  const word = s.status && s.status !== "SUCCEEDED" && s.status !== "RUNNING" ? executionWord(s.status)[0] : "";
  return (
    <div className="rounded-lg">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="group flex w-full items-center gap-2 rounded-lg px-2 py-1 text-left text-[0.8375rem] hover:bg-sunken">
        <StepIcon status={s.status} />
        <span className="shrink-0">{titles.get(s.name) ?? s.name}</span>
        <span className="min-w-0 flex-1 truncate font-mono text-[0.78rem] text-faint">{about}</span>
        {s.undone && <span className="text-faint">taken back</span>}
        {word && <span className={cx(s.status === "FAILED" ? "text-bad" : "text-faint")}>{word}</span>}
        {!!s.ms && s.ms >= 100 && <span className="shrink-0 text-[0.75rem] text-faint">{took(s.ms)}</span>}
        <ChevronRight size={13} aria-hidden className={cx("text-faint transition-transform", open && "rotate-90")} />
      </button>
      {open && <StepDetails {...s} />}
    </div>
  );
}

function StepDetails(s: StepProps) {
  const [busy, setBusy] = useState(false);
  // The list of messages carries only what is needed for the line. The rest is read when somebody opens it.
  const need = !s.result && s.run && s.execution;
  const { data } = useData<RunDetail>(need ? `/runs/${s.run}` : null, `run:${s.run}`);
  const full = data?.tools.find((t) => t.id === s.execution);
  const args = s.args ?? full?.arguments ?? null;
  const text = s.result || full?.result?.text || s.error || full?.error || "";
  const many = args && (Object.keys(args).length > 1 || Object.values(args).some((v) => typeof v !== "string" || v.length > 90));
  const undo = async () => {
    setBusy(true);
    await attempt(() => post(`/executions/${s.execution}/undo`), "The files are as they were before.");
    setBusy(false);
  };
  return (
    <div className="flex flex-col gap-2 py-1.5 pr-2 pl-8">
      {(many || (!args && s.raw)) && (
        <Labelled label="Asked for">
          <Code text={args ? JSON.stringify(args, null, 2).replaceAll("\\n", "\n") : (s.raw ?? "")} lang="json" className="max-h-56 overflow-y-auto rounded-lg bg-sunken px-3.5 py-2 text-[0.8rem] whitespace-pre-wrap wrap-anywhere" />
        </Labelled>
      )}
      {text ? (
        <Labelled label={s.status === "FAILED" || s.status === "DENIED" ? "Why not" : "Came back"}>
          <Result text={text} />
        </Labelled>
      ) : (
        <p className="text-[0.8125rem] text-faint">{s.status === "RUNNING" ? "Still running." : "Nothing came back."}</p>
      )}
      {s.changed && !s.undone && s.execution && (
        <div>
          <Button small icon={Undo2} busy={busy} onClick={undo}>
            Take this change back
          </Button>
        </div>
      )}
    </div>
  );
}
const Labelled = ({ label, children }: { label: string; children: ReactNode }) => (
  <div>
    <div className="mb-1 text-[0.75rem] text-faint">{label}</div>
    {children}
  </div>
);
