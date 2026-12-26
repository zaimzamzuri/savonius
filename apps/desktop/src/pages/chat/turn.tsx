import { ArrowUpFromLine, Cable, CalendarClock, ChevronRight, ClipboardPaste, FileText, GitBranch, History, ListRestart, PanelRight, Pencil, Play, RotateCcw } from "lucide-react";
import { memo, useEffect, useState } from "react";
import { ApprovalCard } from "../../approvals";
import { get, post, query, save } from "../../lib/api";
import { begunWith, isByHand, useByHand } from "../../lib/by-hand";
import { brief, time, until, when } from "../../lib/format";
import { unstored, useRun } from "../../lib/live";
import { Markdown } from "../../lib/markdown";
import { isOpen } from "../../lib/media";
import { POINTED } from "../../lib/pane";
import { CALLED } from "../../lib/skills";
import { whyText } from "../../lib/planned";
import { go } from "../../lib/route";
import type { Approval, Artifact, Conversation, Errand, Note, OpenConversation, Part, Piece, PlannedBy, Run, RunOptions, Step, Stored, WayBack, WebChat } from "../../lib/types";
import { canResume, isActive, parseArgs } from "../../lib/words";
import { Badge, Button, CopyButton, IconButton, Link, Menu, Notice, Pop, Switch, TextArea, attempt, cx } from "../../ui";
import { Rotor } from "../../ui/rotor";
import { Made } from "../media/piece";
import { GoBack, WentBack } from "./back";
import { Called, Picture, PointedAt } from "./composer";
import { ErrandCard, NewChat } from "./errand";
import { Learned } from "./learned";
import { StepLine } from "./steps";
import { Team } from "./team";
import { ReadAloud } from "./voice";

export interface TurnData {
  key: string;
  user: Stored | null;
  replies: Stored[];
  run: Run | undefined;
  results: Map<string, Stored>;
  pictures: Artifact[];
  /** What models have made here, or are still making. */
  made: Piece[];
  /** What was written down for later chats. */
  learned: Note[];
  /** Where the user went back after it, and before the question if nothing older is left. */
  backs: Step[];
  before: Step[];
}

/** A question and everything that came of it. */
export function turnsOf(open: OpenConversation): TurnData[] {
  const runs = new Map(open.runs.map((r) => [r.id, r]));
  const out: TurnData[] = [];
  for (const m of open.messages) {
    if (m.role === "user" || !out.length) out.push({ key: m.id, user: m.role === "user" ? m : null, replies: [], run: runs.get(m.run_id ?? ""), results: new Map(), pictures: [], made: [], learned: [], backs: [], before: [] });
    if (m.role === "user") continue;
    const turn = out[out.length - 1];
    if (m.role === "tool" && m.tool_call_id) turn.results.set(m.tool_call_id, m);
    else if (m.role === "assistant") turn.replies.push(m);
    turn.run ??= runs.get(m.run_id ?? "");
  }
  for (const turn of out) {
    turn.pictures = open.pictures.filter((p) => p.run_id === turn.run?.id);
    turn.made = open.made.filter((p) => p.run_id === turn.run?.id);
  }
  const last = out.at(-1);
  if (!last) return out;
  // What came from a run whose question is gone, or from none, stands at the end.
  for (const n of open.learned) (out.find((t) => t.run && t.run.id === n.run_id) ?? last).learned.push(n);
  for (const s of open.steps) {
    if (s.tool !== WENT_BACK) continue;
    // A question that is asked again is newer than the step that has put back its files.
    const after = out.findLast((t) => (t.user ?? t.replies[0]).created_at < s.created_at);
    if (after) after.backs.push(s);
    else if (!open.more) out[0].before.push(s);
  }
  // Of several at one place the last one counts. An older one does again when all after it are taken back.
  const count = (all: Step[]) => all.filter((_, i) => all.slice(i + 1).every((later) => later.undone));
  for (const turn of out) [turn.backs, turn.before] = [count(turn.backs), count(turn.before)];
  return out;
}
/** How going back stands among the steps of a chat. */
const WENT_BACK = "go_back";

export const textOf = (parts: Part[]) => parts.flatMap((p) => (p.type === "text" ? [p.text] : [])).join("\n");
/** The answer to copy or to read aloud. A model that was asked to go on may have written two in a row. */
export function answerOf(replies: Stored[]): string {
  const end = replies.findLastIndex((r) => textOf(r.parts)) + 1;
  const start = replies.slice(0, Math.max(end - 1, 0)).findLastIndex((r) => r.tool_calls?.length) + 1;
  return replies.slice(start, end).map((r) => textOf(r.parts)).filter(Boolean).join("\n\n");
}
const KEPT = "artifact:";

export function Files({ parts }: { parts: Part[] }) {
  const files = parts.filter((p) => p.type !== "text");
  if (!files.length) return null;
  return (
    <div className="flex flex-wrap justify-end gap-2">
      {files.map((p, i) => {
        const id = p.data.startsWith(KEPT) ? p.data.slice(KEPT.length) : "";
        if (p.type === "image" && id) return <Picture key={i} id={id} alt="Picture you added" className="max-h-56 max-w-72 rounded-xl border border-line object-contain" />;
        const name = p.type === "file" ? p.name : p.type;
        if (p.mime === POINTED) return <PointedAt key={i} name={name} />;
        if (p.mime === CALLED) return <Called key={i} name={name} />;
        return (
          <button key={i} type="button" onClick={() => attempt(() => save(`/files/${id}`, name))} className="flex items-center gap-2 rounded-lg border border-line bg-panel px-2.5 py-1.5 text-[0.8125rem] hover:bg-sunken">
            <FileText size={15} aria-hidden className="text-faint" />
            {name}
          </button>
        );
      })}
    </div>
  );
}

/** What the app has told together with a question, such as which files had changed. The user has not written that. */
export const toldWith = (parts: Part[]) => parts.flatMap((p) => (p.type === "text" ? [p.text] : [])).slice(1).join("\n").trim();

interface Asked {
  m: Stored;
  /** The planned job that has asked it. */
  by?: PlannedBy;
  /** The program that has asked it. */
  from?: string;
  busy: boolean;
  onAgain: (n: number, text: string, options: RunOptions, putBack: boolean) => Promise<unknown>;
  onBack: () => void;
}
export function Question({ m, by, from, busy, onAgain, onBack }: Asked) {
  const [edit, setEdit] = useState<string | null>(null);
  // Files that were changed after this question. Asked again, the work would be done twice on top of them.
  const [files, setFiles] = useState(0);
  const [putBack, setPutBack] = useState(true);
  const told = toldWith(m.parts);
  const text = told ? textOf(m.parts.filter((p) => p.type === "text").slice(0, 1)) : textOf(m.parts);
  const editing = edit !== null;
  useEffect(() => {
    if (!editing) return;
    const path = `/conversations/${m.conversation_id}/back${query({ n: m.n })}`;
    get<WayBack>(path).then(({ files }) => setFiles(files.filter((f) => !f.others && !f.lost).length), () => {});
  }, [editing, m.conversation_id, m.n]);
  if (edit !== null)
    return (
      <div className="ml-auto flex w-full max-w-[85%] flex-col gap-2">
        <TextArea autoFocus aria-label="Your question" value={edit} onChange={(e) => setEdit(e.target.value)} onKeyDown={(e) => e.key === "Escape" && setEdit(null)} className="rounded-2xl! px-4! py-2.5! text-[0.9375rem]!" />
        {files > 0 && <Switch on={putBack} onChange={setPutBack} label={`Put ${files === 1 ? "the file" : `the ${files} files`} back as well`} note={`${files === 1 ? "It was" : "They were"} changed after this question. ${files === 1 ? "It becomes" : "They become"} what ${files === 1 ? "it was" : "they were"} before.`} />}
        <div className="flex items-center justify-end gap-2">
          <span className="mr-auto text-[0.8rem] text-faint">What came after this question is replaced.</span>
          <Button small kind="quiet" onClick={() => setEdit(null)}>
            Cancel
          </Button>
          <Button small kind="main" disabled={!edit.trim()} onClick={() => onAgain(m.n, edit, {}, files > 0 && putBack).then(() => setEdit(null))}>
            Ask again
          </Button>
        </div>
      </div>
    );
  return (
    <div className="group flex flex-col items-end gap-1.5">
      {by && (
        <Link to="/runs/planned" className="flex max-w-[85%] items-center gap-1.5 text-[0.8rem] text-faint no-underline hover:underline touch:py-1.5">
          <CalendarClock size={13} aria-hidden className="shrink-0" />
          Planned, and {whyText(by)}
        </Link>
      )}
      {from && (
        <Link to="/settings/api" className="flex max-w-[85%] items-center gap-1.5 text-[0.8rem] text-faint no-underline hover:underline touch:py-1.5">
          <Cable size={13} aria-hidden className="shrink-0" />
          Handed in by {from}
        </Link>
      )}
      <Files parts={m.parts} />
      {text && (
        <div className="max-w-[85%] rounded-2xl rounded-br-md bg-sunken px-4 py-2.5 wrap-anywhere">
          <div className="whitespace-pre-wrap">{text}</div>
          {told && (
            <details className="group/told mt-1.5 text-[0.8125rem] text-soft">
              <summary className="-ml-0.5 flex items-center gap-1 rounded-md hover:text-text touch:py-1.5">
                <ChevronRight size={13} aria-hidden className="shrink-0 transition-transform group-open/told:rotate-90" />
                What the app added
              </summary>
              <div className="mt-1 max-h-60 overflow-y-auto whitespace-pre-wrap">{told}</div>
            </details>
          )}
        </div>
      )}
      <div className="-mt-0.5 flex h-6 items-center gap-0.5 text-[0.78rem] text-faint opacity-0 transition-opacity group-focus-within:opacity-100 group-hover:opacity-100 touch:opacity-100">
        <span className="mr-1">{when(m.created_at)}</span>
        {text && <CopyButton text={text} />}
        {!busy && <IconButton small icon={Pencil} label="Change the question" onClick={() => setEdit(text)} />}
        {!busy && <IconButton small icon={History} label="Go back to before this question" onClick={onBack} />}
      </div>
    </div>
  );
}

/** Nobody has to wait for an allowance: the question can also go to a website, by hand. */
function ToWebsite({ run }: { run: Run }) {
  const sites = useByHand().data?.websites.filter((w) => !w.off);
  if (!sites?.length) return null;
  return (
    <Pop
      role="menu"
      side="top"
      label="Websites"
      trigger={(p) => (
        <Button small icon={ClipboardPaste} className="mt-2" {...p}>
          Take it to a website
        </Button>
      )}
    >
      {(close) => (
        <Menu close={close} className="w-72" items={sites.map((w) => ({ label: w.name, note: w.good_for, pick: () => attempt(() => post(`/runs/${run.id}/model`, { route_id: w.route_id })) }))} />
      )}
    </Pop>
  );
}

/** `untouched`: no model has begun with it yet, so it can still go somewhere else as a whole. */
function RunNote({ run, live, untouched, onAgain }: { run: Run; live: ReturnType<typeof useRun>; untouched: boolean; onAgain: () => void }) {
  const status = live && !live.done ? live.status : run.status;
  const error = live?.error ?? null;
  const act = (what: string) => attempt(() => post(`/runs/${run.id}/${what}`));
  const goOn = (
    <Button small icon={Play} onClick={() => act("resume")}>
      Go on
    </Button>
  );
  switch (status) {
    case "WAITING_FOR_QUOTA": {
      const at = live?.until ?? run.options.resume_at ?? null;
      return (
        <Notice
          tone="warn"
          action={
            <span className="flex gap-2">
              <Button small onClick={() => act("resume")}>
                Try now
              </Button>
              <Button small kind="quiet" onClick={() => act("cancel")}>
                Stop
              </Button>
            </span>
          }
        >
          {live?.note || run.error || "The free allowance is used up for the moment."}
          <div className="text-soft">{at ? `It goes on by itself ${until(at)}, as long as the app is open.` : "It goes on when there is something left again."} Pick another model below, and that one goes on now.</div>
          {untouched && !["deep-work", "consensus"].includes(run.mode) && <ToWebsite run={run} />}
        </Notice>
      );
    }
    case "INTERRUPTED":
      return (
        <Notice tone="warn" action={goOn}>
          The app was closed while it was working. Everything up to then is saved, and nothing runs twice.
        </Notice>
      );
    case "PAUSED":
      return <Notice action={goOn}>Paused.</Notice>;
    case "FAILED":
      return (
        <Notice
          tone="bad"
          action={
            <Button small icon={RotateCcw} onClick={onAgain}>
              Ask again
            </Button>
          }
        >
          {error?.message ?? run.error ?? "It did not work out."}
          {error?.advice && <div className="text-soft">{error.advice}</div>}
        </Notice>
      );
    case "PARTIALLY_COMPLETED":
      return (
        <Notice tone="warn" action={canResume(status) && goOn}>
          {run.error ?? "Not everything could be finished."}
        </Notice>
      );
    case "CANCELLED":
      return <p className="text-sm text-faint">You stopped this.</p>;
    default:
      return null;
  }
}

function Thinking({ chars, byHand }: { chars: number; byHand: boolean }) {
  return (
    <p className="flex items-center gap-2 text-sm text-faint">
      <Rotor size={16} turning /> {byHand ? "Writing the text for you to take there" : "Thinking"}
      {chars > 0 && `, ${brief(chars)} characters so far`}
    </p>
  );
}

interface Props {
  turn: TurnData;
  conversation: Conversation;
  steps: Step[];
  approvals: Approval[];
  /** The text of this question that waits to be taken to a website. */
  errand: Errand | null;
  webChats: WebChat[];
  last: boolean;
  marked: boolean;
  showThinking: boolean;
  inspected: boolean;
  onInspect: (run: string) => void;
  onAgain: (n: number, text?: string, options?: RunOptions, putBack?: boolean) => Promise<unknown>;
}
export const Turn = memo(function Turn({ turn, conversation, steps, approvals, errand, webChats, last, marked, showThinking, inspected, onInspect, onAgain }: Props) {
  const { user, replies, run, results, pictures, made, learned, backs, before } = turn;
  const [goBack, setGoBack] = useState<{ n: number; what: "step" | "question" } | null>(null);
  const lastCall = replies.findLastIndex((r) => r.tool_calls?.length);
  const live = useRun(run && (last || isActive(run.status)) ? run.id : null);
  const busy = !!run && (live ? !live.done && isActive(live.status) : isActive(run.status));
  const { writing, running } = unstored(run, live, replies);
  const byCall = new Map(steps.filter((s) => s.run_id === run?.id).map((s) => [s.call_id, s]));
  const answer = replies.findLast((r) => textOf(r.parts));
  const label = answer?.route_label ?? replies.at(-1)?.route_label;
  const practice = replies.some((r) => r.simulated);
  const used = replies.reduce((n, r) => n + (r.usage?.input_tokens ?? 0) + (r.usage?.output_tokens ?? 0), 0);
  const team = run && (run.mode === "deep-work" || run.mode === "consensus");
  const n = user?.n ?? replies[0]?.n ?? 0;
  // Files that this answer has changed. Without going back, another one would do its work on top of them.
  const changes = steps.filter((s) => run && s.run_id === run.id && s.changed_files && !s.undone).length > 0;
  const again = (options?: RunOptions) => void onAgain(n, undefined, options, changes);
  const pinned = conversation.route_id ? { route_id: conversation.route_id } : {};
  return (
    <article className={cx("lazy flex flex-col gap-1.5 rounded-xl", marked && "outline-2 outline-offset-8 outline-accent")} data-n={n}>
      {before.map((s) => (
        <WentBack key={s.id} s={s} />
      ))}
      {user && <Question m={user} by={run?.options.planned} from={run?.options.program?.name} busy={busy} onAgain={onAgain} onBack={() => setGoBack({ n: user.n, what: "question" })} />}
      <div className="group flex flex-col gap-3">
        {team && <Team run={run} live={live} />}
        {replies.map((r, i) => {
          const text = textOf(r.parts);
          const chat = begunWith(webChats, r.id);
          return (
            <div key={r.id} className="flex flex-col gap-2">
              {chat && <NewChat chat={chat} name={r.route_label?.split(/ \(|,/)[0] ?? ""} />}
              {text && <Markdown text={text} />}
              {r.tool_calls?.length ? (
                <div className="-mx-2">
                  {r.tool_calls.map((c) => {
                    const step = byCall.get(c.id);
                    const now = live?.steps.find((s) => s.call === c.id && !s.task);
                    return (
                      <StepLine
                        key={c.id}
                        name={c.name}
                        args={parseArgs(c.arguments)}
                        raw={c.arguments}
                        status={(busy && now?.status) || step?.status || null}
                        summary={step?.summary ?? now?.summary}
                        error={step?.error}
                        ms={step?.duration_ms}
                        result={textOf(results.get(c.id)?.parts ?? [])}
                        execution={step?.id}
                        run={run?.id}
                        changed={step?.changed_files}
                        undone={step?.undone}
                        redo={step?.redo}
                        onBack={busy ? undefined : () => setGoBack({ n: r.n, what: "step" })}
                      />
                    );
                  })}
                </div>
              ) : null}
              {i === lastCall && pictures.length > 0 && (
                <div className="flex flex-wrap gap-2">
                  {pictures.map((p) => (
                    <button key={p.id} type="button" onClick={() => attempt(() => save(`/files/${p.id}`, p.name))} data-tip="Save this picture">
                      <Picture id={p.id} alt={p.name} className="max-h-80 max-w-full rounded-xl border border-line object-contain" />
                    </button>
                  ))}
                </div>
              )}
              {r.status === "partial" && !busy && <p className="text-sm text-faint">{isByHand(r.route_id) ? "The answer broke off here." : "The answer ends here because it was interrupted."}</p>}
            </div>
          );
        })}
        {writing && <Markdown text={writing} live={busy} />}
        {running.length > 0 && (
          <div className="-mx-2">
            {running.map((s) => (
              <StepLine key={s.call} name={s.name} args={null} summary={s.summary} status={s.status} ms={s.ms} execution={s.execution} run={run?.id} />
            ))}
          </div>
        )}
        <Made pieces={made} />
        {approvals.map((a) => (
          <ApprovalCard key={a.id} a={a} />
        ))}
        {busy && !writing && !approvals.length && !running.some((s) => s.status === "RUNNING") && !made.some(isOpen) && (
          <Thinking chars={showThinking ? (live?.main.thinking ?? 0) : 0} byHand={isByHand(run.options.route_id)} />
        )}
        {busy && live?.note && <p className="text-sm text-soft">{live.note}{live.until ? ` It goes on ${until(live.until)}.` : ""}</p>}
        {live?.warnings.map((w, i) => (
          <Notice key={i} tone="warn">
            {w.message}
          </Notice>
        ))}
        {errand && !busy && <ErrandCard key={errand.id} e={errand} inChat />}
        {run && last && <RunNote run={run} live={live} untouched={!replies.length} onAgain={() => again(pinned)} />}
        {!busy && replies.length > 0 && (
          <footer className={cx("@container flex h-7 items-center gap-1 text-[0.8rem] text-faint transition-opacity", !last && "opacity-0 group-focus-within:opacity-100 group-hover:opacity-100 touch:opacity-100")}>
            {practice ? <Badge tone="warn" tip="A rule wrote this, not a language model.">practice</Badge> : null}
            <button type="button" onClick={() => run && onInspect(run.id)} className="truncate rounded-md px-1 hover:text-text touch:py-1.5" data-tip="Why this model?">
              {label ?? "Assistant"}
            </button>
            <span aria-hidden>·</span>
            <span className="whitespace-nowrap">{time(replies.at(-1)!.created_at)}</span>
            {used > 0 && (
              <>
                {/* Beside a video or a page the chat is narrow. Then the name of the model matters more. */}
                <span aria-hidden className="@max-md:hidden">
                  ·
                </span>
                <span className="whitespace-nowrap @max-md:hidden">{brief(used)} tokens</span>
              </>
            )}
            <span className="ml-auto flex items-center">
              {answer && <CopyButton text={answerOf(replies)} label="Copy the answer" />}
              {answer && <ReadAloud run={run?.id ?? answer.id} place={conversation.id} text={answerOf(replies)} />}
              <Pop role="menu" align="end" side="top" label="Again" trigger={(p) => <IconButton small icon={RotateCcw} label="Answer again" {...p} />}>
                {(close) => (
                  <Menu
                    close={close}
                    className="w-72"
                    items={[
                      { label: "Once more", note: changes ? "The files it has changed are put back first, here and below." : undefined, icon: RotateCcw, pick: () => again(pinned) },
                      { label: "With a stronger model", note: "Uses more of a rationed allowance.", icon: ArrowUpFromLine, pick: () => again({ harder: true, not_again: answer?.route_id ? [answer.route_id] : [] }) },
                      { label: "With another model", note: "Not the one that just answered.", icon: ListRestart, pick: () => again({ not_again: answer?.route_id ? [answer.route_id] : [] }) },
                    ]}
                  />
                )}
              </Pop>
              <IconButton
                small
                icon={GitBranch}
                label="Go on from here in a new conversation"
                onClick={async () => {
                  const made = await attempt(() => post<Conversation>(`/conversations/${conversation.id}/branch`, { upto: replies.at(-1)!.n }));
                  if (made) go(`/chat/${made.id}`);
                }}
              />
              {run && <IconButton small icon={PanelRight} label="How this answer was made" on={inspected} onClick={() => onInspect(run.id)} />}
            </span>
          </footer>
        )}
        {!busy && <Learned notes={learned} />}
        {backs.map((s) => (
          <WentBack key={s.id} s={s} />
        ))}
      </div>
      {goBack && <GoBack conversation={conversation.id} n={goBack.n} what={goBack.what} onClose={() => setGoBack(null)} />}
    </article>
  );
});
