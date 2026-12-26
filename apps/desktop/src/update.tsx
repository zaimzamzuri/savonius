// New versions of the app. The engine looks for them, checks who signed them and puts them in place. Here people read what
// changed and say when.

import { type ReactNode, useState } from "react";
import { post, remove } from "./lib/api";
import { useData } from "./lib/data";
import { dayOf, percent, size, when } from "./lib/format";
import { Markdown, Outside } from "./lib/markdown";
import { oneLine } from "./lib/system";
import type { State, UpdateView, VersionChange } from "./lib/types";
import { Button, CopyButton, Dialog, attempt, cx } from "./ui";

export const useUpdate = () => useData<UpdateView>("/update", "update", "runs", "benchmarks");

const install = () => attempt(() => post("/update"));
const stop = () => attempt(() => remove("/update"));
/** The user knows about it and does not want to be told again. */
const seen = () => attempt(() => post("/update/seen"));

const WAITS: Record<string, string> = { runs: "a job", tests: "a benchmark", local: "the work on the page My PCs", media: "the work on the page Media", helping: "an answer for your main PC", requests: "an answer" };
const waits = (what: string[]) => `${what.map((w) => WAITS[w] ?? w).join(" and ") || "everything"} ${what.length > 1 ? "are" : "is"} done`;

function Changes({ title, changes, onClose, footer }: { title: string; changes: VersionChange[]; onClose: () => void; footer: ReactNode }) {
  return (
    <Dialog title={title} width="42rem" onClose={onClose} footer={footer}>
      <div className="flex flex-col gap-5">
        {changes.map((c) => (
          <section key={c.version}>
            {changes.length > 1 && (
              <h3 className="mb-1 text-sm">
                Version {c.version} <span className="font-normal text-faint">{dayOf(c.date)}</span>
              </h3>
            )}
            <Markdown text={c.text} />
          </section>
        ))}
        {!changes.length && <p className="text-sm text-soft">There is nothing written about it.</p>}
      </div>
    </Dialog>
  );
}

/** For a copy that cannot replace itself. */
function ByHand({ state, why, onClose }: { state: State; why: string; onClose: () => void }) {
  const { where, line } = oneLine(state.brand.website, state.system);
  return (
    <Dialog
      title="Get the new version"
      onClose={onClose}
      footer={
        <Button kind="main" onClick={onClose}>
          Done
        </Button>
      }
    >
      <div className="flex flex-col gap-3 text-sm">
        <p>{why}</p>
        <p>Open {where} and run this line. Your chats, keys and settings stay.</p>
        <div className="flex items-center gap-2 rounded-lg bg-sunken py-1 pr-1 pl-3">
          <code className="min-w-0 flex-1 break-all select-all">{line}</code>
          <CopyButton text={line} label="Copy the line" />
        </div>
        <p className="text-soft">
          Or take the installer from <Outside href={`${state.brand.source}/releases/latest`}>the page of the newest version</Outside>.
        </p>
      </div>
    </Dialog>
  );
}

const TINTS = { accent: "bg-tint", good: "bg-good-tint", bad: "bg-bad-tint" };
function Line({ tone = "accent", children, actions }: { tone?: keyof typeof TINTS; children: ReactNode; actions: ReactNode }) {
  return (
    <div role="status" className={cx("flex flex-wrap items-center justify-center gap-x-3 gap-y-1.5 px-4 py-1.5 text-sm", TINTS[tone])}>
      <span>{children}</span>
      <span className="flex gap-1.5">{actions}</span>
    </div>
  );
}

/** Exported for the tests. */
export function Told({ u, state }: { u: UpdateView; state: State }) {
  const [open, setOpen] = useState<"news" | "changed" | "hand" | null>(null);
  const close = () => setOpen(null);
  const { news, updated } = u;
  const get = u.cannot ? () => setOpen("hand") : () => (close(), void install());
  const getIt = (
    <Button small kind="main" onClick={get}>
      {u.cannot ? "How to get it" : "Install and restart"}
    </Button>
  );
  const later = () => (close(), void seen());
  let line: ReactNode = null;
  if (u.step === "loading")
    line = (
      <Line actions={<Button small onClick={stop}>Stop</Button>}>
        Version {news?.version} is on its way{u.waits ? `. ${u.waits} The app keeps trying.` : news?.size ? `: ${percent(u.done / news.size)} of ${size(news.size)}` : "."}
      </Line>
    );
  else if (u.step === "waiting")
    line = (
      <Line actions={<Button small onClick={stop}>Not now</Button>}>
        Version {news?.version} is ready. It is installed as soon as {waits(u.waits_for)}.
      </Line>
    );
  else if (u.problem)
    line = (
      <Line
        tone="bad"
        actions={
          <>
            {news && (
              <Button small onClick={get}>
                {u.cannot ? "How to get it" : "Try again"}
              </Button>
            )}
            <Button small kind="quiet" onClick={later}>
              Close
            </Button>
          </>
        }
      >
        {u.problem}
      </Line>
    );
  else if (updated)
    line = (
      <Line
        tone="good"
        actions={
          <>
            {updated.changes.length > 0 && (
              <Button small onClick={() => setOpen("changed")}>
                What changed
              </Button>
            )}
            <Button small kind="quiet" onClick={later}>
              OK
            </Button>
          </>
        }
      >
        This is version {u.version} now.
      </Line>
    );
  else if (news && !news.hidden)
    line = (
      <Line
        actions={
          <>
            <Button small onClick={() => setOpen("news")}>
              What is new
            </Button>
            {getIt}
            <Button small kind="quiet" onClick={later}>
              Later
            </Button>
          </>
        }
      >
        Version {news.version} is here.
      </Line>
    );
  return (
    <>
      {line}
      {open === "news" && news && <Changes title={`What is new in version ${news.version}`} changes={news.changes} onClose={close} footer={getIt} />}
      {open === "changed" && updated && (
        <Changes
          title="What changed"
          changes={updated.changes}
          onClose={close}
          footer={
            <Button kind="main" onClick={later}>
              OK
            </Button>
          }
        />
      )}
      {open === "hand" && u.cannot && <ByHand state={state} why={u.cannot} onClose={close} />}
    </>
  );
}

/** A line above the page, whenever there is something to say about a new version. */
export function UpdateBar({ state }: { state: State }) {
  const u = useUpdate().data;
  return u ? <Told u={u} state={state} /> : null;
}

/** In the settings: how it stands, also after the user has said "later". */
export function Versions({ state }: { state: State }) {
  const u = useUpdate().data;
  const [open, setOpen] = useState<"news" | "hand" | null>(null);
  if (!u?.possible) return null;
  const { news } = u;
  const close = () => setOpen(null);
  const busy = u.step !== "none";
  const get = u.cannot ? () => setOpen("hand") : () => (close(), void install());
  const getIt = (
    <Button small kind="main" disabled={busy} onClick={get}>
      {u.cannot ? "How to get it" : "Install and restart"}
    </Button>
  );
  return (
    <div className="flex flex-wrap items-center gap-3 rounded-xl border border-line px-4 py-3">
      <div className="min-w-56 flex-1">
        <div className="font-medium">{news ? `Version ${news.version} is here` : u.looked_at ? "This is the newest version" : "New versions"}</div>
        <div className="text-[0.8125rem] text-faint">
          {u.in_vain ?? (u.looked_at ? `Looked ${when(u.looked_at)}.` : "The app has not looked for one yet.")} Whether it looks by itself is under General.
        </div>
      </div>
      {news && (
        <>
          <Button small onClick={() => setOpen("news")}>
            What is new
          </Button>
          {getIt}
        </>
      )}
      <Button small busy={u.step === "looking"} disabled={busy} onClick={() => attempt(() => post("/update/look"))}>
        Look now
      </Button>
      {open === "news" && news && <Changes title={`What is new in version ${news.version}`} changes={news.changes} onClose={close} footer={getIt} />}
      {open === "hand" && u.cannot && <ByHand state={state} why={u.cannot} onClose={close} />}
    </div>
  );
}
