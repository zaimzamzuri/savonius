// Questions from agents. One that belongs to the open conversation is shown there. All others wait here, in the corner.

import { ChevronRight, ShieldAlert, ShieldQuestion } from "lucide-react";
import { type ComponentProps, useState } from "react";
import { far, post } from "./lib/api";
import { plural } from "./lib/format";
import { Code } from "./lib/highlight";
import { go, usePlace } from "./lib/route";
import type { Approval, State } from "./lib/types";
import { hostOf } from "./lib/words";
import { Badge, Button, Input, Select, attempt, cx } from "./ui";

type Remember = "once" | "conversation" | "project" | "everywhere";

/** Long lines go on below instead of running out of sight: all of it has to be seen before a yes. */
const Shown = ({ className, ...p }: ComponentProps<typeof Code>) => <Code {...p} className={cx("whitespace-pre-wrap wrap-anywhere", className)} />;

function Details({ a }: { a: Approval }) {
  const d = a.details ?? {};
  const text = (key: string) => (typeof d[key] === "string" ? (d[key] as string) : "");
  const files = Array.isArray(d.files) ? (d.files as { path?: string; diff?: string; kind?: string; plus?: number; minus?: number; binary?: boolean }[]) : [];
  // What would be done on a web page, step by step.
  const clicks = Array.isArray(d.steps) ? (d.steps as string[]) : [];
  const steps = Array.isArray(d.tasks) ? (d.tasks as { key: string; title: string; role: string; objective: string }[]) : [];
  // What a tool of a server is given: all of it, because that server gets it.
  const given = d.arguments && typeof d.arguments === "object" && Object.keys(d.arguments).length ? Object.entries(d.arguments) : null;
  const conflicts = Array.isArray(d.conflicts) ? (d.conflicts as string[]) : [];
  // Files of the project that would run with administrator rights. An agent may have written them.
  const runs = Array.isArray(d.runs) ? (d.runs as { path: string; text: string | null; lines: number; cut: boolean }[]) : [];
  return (
    <>
      {given && (
        <dl className="flex max-h-72 flex-col gap-1.5 overflow-y-auto rounded-lg bg-sunken px-3 py-2 text-[0.85rem]">
          {given.map(([name, value]) => (
            <div key={name}>
              <dt className="text-[0.8rem] text-faint">{name}</dt>
              <dd className="font-mono text-[0.82rem] wrap-anywhere whitespace-pre-wrap">{typeof value === "string" ? value : JSON.stringify(value, null, 1)}</dd>
            </div>
          ))}
        </dl>
      )}
      {text("line") && <Shown text={text("line")} lang="sh" className="max-h-72 overflow-y-auto rounded-lg bg-sunken px-3 py-2 text-[0.85rem]" />}
      {d.admin === true && <p className="font-mono text-[0.8rem] wrap-anywhere text-faint">{text("program")}</p>}
      {runs.map((r) => (
        <div key={r.path}>
          <p className="mb-1 text-sm">
            It runs <code className="wrap-anywhere">{r.path}</code>, a file of your project
            {r.text === null ? ". It is not a text, so what it does cannot be shown." : ` (${plural(r.lines, "line")}):`}
          </p>
          {r.text !== null && <Shown text={r.text} lang={r.path.split(".").pop()} className="max-h-72 overflow-y-auto rounded-lg bg-sunken px-3 py-2 text-[0.8rem]" />}
          {r.cut && <p className="mt-1 text-sm font-medium text-warn">It is long, so only its beginning and its end are shown. Open the file to read all of it.</p>}
        </div>
      ))}
      {((text("folder") && text("folder") !== ".") || d.background === true) && (
        <p className="text-sm">
          {text("folder") && text("folder") !== "." && (
            <>
              In the folder <code className="wrap-anywhere">{text("folder")}</code>.{" "}
            </>
          )}
          {d.background === true && "It keeps running after this job, until you stop it under Tools, stop the job, or close the app."}
        </p>
      )}
      {text("sql") && <Shown text={text("sql")} lang="sql" className="rounded-lg bg-sunken px-3 py-2 text-[0.85rem]" />}
      {text("url") && (
        // Whom it leads to stands alone. A long address could hide that, or look like another one at its beginning.
        <div>
          {hostOf(text("url")) && <p className="font-semibold wrap-anywhere">{hostOf(text("url"))}</p>}
          <p className="max-h-24 overflow-y-auto font-mono text-[0.85rem] break-all text-soft">{text("url")}</p>
        </div>
      )}
      {clicks.length > 0 && (
        <ol className="flex max-h-72 list-decimal flex-col gap-0.5 overflow-y-auto pl-5 text-sm">
          {clicks.map((s, i) => (
            <li key={i} className="wrap-anywhere whitespace-pre-wrap first-letter:uppercase">
              {s}
            </li>
          ))}
        </ol>
      )}
      {d.agree === true && <p className="text-sm">If the page asks something in a box, the answer is OK.</p>}
      {text("diff") && <Shown text={text("diff")} lang="diff" className="max-h-72 overflow-y-auto rounded-lg bg-sunken px-3.5 py-2 text-[0.8rem]" />}
      {conflicts.length > 0 && <p className="text-sm text-warn">You changed these files yourself in the meantime: {conflicts.join(", ")}</p>}
      {files.length > 0 && (
        <div className="max-h-80 overflow-y-auto rounded-lg border border-line">
          {files.map((f, i) => (
            <details key={i} open={files.length === 1} className="group/file border-b border-line last:border-0">
              <summary className="flex items-center gap-2 px-3 py-1.5 font-mono text-[0.82rem] hover:bg-sunken">
                <ChevronRight size={13} aria-hidden className="shrink-0 text-faint transition-transform group-open/file:rotate-90" />
                <span className="min-w-0 flex-1 wrap-anywhere">{f.path ?? String(f)}</span>
                {f.kind && f.kind !== "changed" && <Badge>{f.kind}</Badge>}
                {!!f.plus && <span className="text-good">+{f.plus}</span>}
                {!!f.minus && <span className="text-bad">−{f.minus}</span>}
              </summary>
              {f.diff ? <Shown text={f.diff} lang="diff" className="bg-sunken px-3.5 py-2 text-[0.8rem]" /> : <p className="bg-sunken px-3.5 py-2 text-[0.8125rem] text-faint">{f.binary ? "Not a text file." : "No lines to show."}</p>}
            </details>
          ))}
        </div>
      )}
      {steps.length > 0 && (
        <ol className="flex max-h-80 list-decimal flex-col gap-1.5 overflow-y-auto pl-5 text-sm">
          {steps.map((s) => (
            <li key={s.key}>
              <span className="font-medium">{s.title || s.key}</span> <span className="text-faint">({s.role})</span>
              <div className="text-[0.8125rem] text-soft">{s.objective}</div>
            </li>
          ))}
        </ol>
      )}
    </>
  );
}

export function ApprovalCard({ a, className }: { a: Approval; className?: string }) {
  const [remember, setRemember] = useState<Remember>("once");
  const [note, setNote] = useState("");
  const [refusing, setRefusing] = useState(false);
  const [busy, setBusy] = useState(false);
  // The question about a server's tool names the server below anyway.
  const given = !!a.details?.arguments;
  // Steps on a web page are listed one by one, and an address stands below anyway.
  const url = a.details?.url;
  const admin = a.details?.admin === true;
  const Glyph = admin ? ShieldAlert : ShieldQuestion;
  const listed = Array.isArray(a.details?.steps) || (typeof url === "string" && a.summary.includes(url.slice(0, 100)));
  const answer = async (yes: boolean) => {
    setBusy(true);
    await attempt(() => post(`/approvals/${a.id}/resolve`, { yes, remember: yes ? remember : "once", note }));
    setBusy(false);
  };
  const options: [Remember, string][] = [["once", "Only this time"]];
  if (a.conversation_id) options.push(["conversation", "In this conversation"]);
  if (a.project_id) options.push(["project", "Always in this project"]);
  options.push(["everywhere", "Always and everywhere"]);
  return (
    <section aria-label="Question" className={cx("flex flex-col gap-2.5 rounded-xl border border-warn/50 bg-panel p-3.5 shadow-card", className)}>
      {/* Where there is little room, only this scrolls. The answers stay in sight. */}
      <div className="-m-1 flex min-h-0 flex-col gap-2.5 overflow-y-auto p-1 *:shrink-0">
        <header className="flex items-start gap-2.5">
          <Glyph size={18} aria-hidden className="mt-0.5 shrink-0 text-warn" />
          <div className="min-w-0 flex-1">
            <h3 className="text-[0.95rem] wrap-anywhere">{a.title}</h3>
            {a.summary && !listed && !(given ? a.summary.startsWith(a.title) : a.summary === a.title) && <p className="text-sm wrap-anywhere whitespace-pre-wrap text-soft">{a.summary}</p>}
          </div>
        </header>
        <Details a={a} />
        {a.why && <p className={admin ? "text-sm font-medium" : "text-[0.8125rem] text-faint"}>{a.why}</p>}
      </div>
      {refusing && <Input autoFocus placeholder="What should it do instead? (You can leave this empty)" value={note} onChange={(e) => setNote(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void answer(false)} />}
      <div className="flex flex-wrap items-center gap-2">
        {refusing ? (
          <>
            <Button kind="bad" small busy={busy} onClick={() => answer(false)}>
              Do not allow
            </Button>
            <Button kind="quiet" small onClick={() => setRefusing(false)}>
              Back
            </Button>
          </>
        ) : (
          <>
            <Button kind="main" small busy={busy} onClick={() => answer(true)}>
              {a.tool === "plan" ? "Start" : a.details?.windows_asks === true ? (far ? "Allow, then Windows asks on the PC" : "Allow, then Windows asks") : "Allow"}
            </Button>
            <Button small onClick={() => setRefusing(true)}>
              No
            </Button>
            {a.can_remember && (
              <Select aria-label="How long does the yes hold?" value={remember} options={options} onPick={setRemember} className="ml-auto h-7 w-auto py-0 text-[0.8125rem]" />
            )}
          </>
        )}
      </div>
      {remember !== "once" && a.subject && !refusing && (
        <p className="text-[0.8125rem] text-faint">
          Holds for exactly this: <code className="wrap-anywhere">{a.subject}</code>. Under Tools you can take it back, or allow more at once.
        </p>
      )}
    </section>
  );
}

/** The questions that the open page does not show itself. */
function useElsewhere(state: State) {
  const { page, parts } = usePlace();
  return state.approvals.filter((a) => !((page === "chat" && a.conversation_id && parts[1] === a.conversation_id) || (page === "runs" && a.run_id && parts[1] === a.run_id)));
}
const whereOf = (a: Approval) => (a.conversation_id ? `/chat/${a.conversation_id}` : a.run_id ? `/runs/${a.run_id}` : null);

/** On a phone a question would cover the page it is on. There it is one line below the page, which leads to where it stands in full. */
export function Asked({ state }: { state: State }) {
  const elsewhere = useElsewhere(state).filter(whereOf);
  if (!elsewhere.length) return null;
  const a = elsewhere[0];
  return (
    <button type="button" aria-label={`Question: ${a.title}`} className="hidden shrink-0 items-center gap-2.5 border-t border-line bg-warn-tint px-4 py-2 text-left text-sm tight:flex" onClick={() => go(whereOf(a)!)}>
      <ShieldQuestion size={17} aria-hidden className="shrink-0 text-warn" />
      <span className="min-w-0 flex-1 gap-2 sm:flex sm:items-baseline">
        <span className="block truncate font-medium">{a.title}</span>
        <span className="block truncate text-[0.8125rem] text-soft">{elsewhere.length > 1 ? `${elsewhere.length} questions wait for your answer` : "An agent waits for your answer"}</span>
      </span>
      <ChevronRight size={16} aria-hidden className="shrink-0 text-faint" />
    </button>
  );
}

export function Approvals({ state }: { state: State }) {
  const elsewhere = useElsewhere(state);
  if (!elsewhere.length) return null;
  const a = elsewhere[0];
  return (
    <div className={cx("fixed right-4 bottom-4 z-20 w-105 max-w-[90vw]", elsewhere.some(whereOf) && "tight:hidden")}>
      <ApprovalCard key={a.id} a={a} className="max-h-[calc(100dvh-8rem)] shadow-pop" />
      <div className="mt-1.5 flex justify-end gap-3 text-[0.8125rem]">
        {elsewhere.length > 1 && <span className="rounded-md bg-raised px-2 py-0.5 text-soft">{elsewhere.length - 1} more</span>}
        {a.conversation_id && (
          <button type="button" className="rounded-md bg-raised px-2 py-0.5 text-accent hover:underline" onClick={() => go(`/chat/${a.conversation_id}`)}>
            Show the conversation
          </button>
        )}
      </div>
    </div>
  );
}
