// Going back to the time before a step or a question: first what it would do, then the click.

import { Undo2 } from "lucide-react";
import { useEffect, useState } from "react";
import { type Problem, asProblem, get, post, query } from "../../lib/api";
import { plural, when } from "../../lib/format";
import type { Step, WayBack } from "../../lib/types";
import { Button, Dialog, Loading, Notice, Switch, Trouble, attempt, toast } from "../../ui";

type File = WayBack["files"][number];
const BECOMES: Record<File["kind"], string> = { changed: "as it was then", new: "comes back", gone: "is taken away" };

const Paths = ({ files }: { files: File[] }) => (
  <ul className="max-h-44 overflow-y-auto rounded-lg bg-sunken px-3 py-2 text-[0.8125rem]">
    {files.map((f) => (
      <li key={f.path} className="flex justify-between gap-4 py-0.5">
        <span className="min-w-0 truncate font-mono text-[0.78rem]" title={f.path}>
          {f.path}
        </span>
        <span className="shrink-0 text-faint">{f.lost ? "cannot be put back" : BECOMES[f.kind]}</span>
      </li>
    ))}
  </ul>
);

interface Wish {
  files: boolean;
  others: boolean;
  chat: boolean;
}
/** What it says, and nothing that would move. Exported for the tests. */
export function Preview({ back, wish, onWish }: { back: WayBack; wish: Wish; onWish: (w: Wish) => void }) {
  const own = back.files.filter((f) => !f.others && !f.lost);
  const others = back.files.filter((f) => f.others && !f.lost);
  const lost = back.files.filter((f) => f.lost);
  return (
    <div className="flex flex-col gap-4 text-sm">
      {back.files.length > 0 && (
        <div className="flex flex-col gap-2">
          <Switch on={wish.files} onChange={(files) => onWish({ ...wish, files })} disabled={!own.length && !others.length} label={`Files, ${plural(back.files.length, "file")}`} note="They become what they were then. What is in them now is kept, so you can bring it back." />
          {own.length > 0 && <Paths files={own} />}
          {others.length > 0 && (
            <>
              <Switch on={wish.files && wish.others} disabled={!wish.files} onChange={(o) => onWish({ ...wish, others: o })} label={`Also ${plural(others.length, "file")} that somebody else has changed`} note="You or another program has changed them since. That is taken back, too." />
              <Paths files={others} />
            </>
          )}
          {lost.length > 0 && (
            <>
              <p className="text-[0.8125rem] text-faint">Nobody has kept what was in these before, so they stay as they are:</p>
              <Paths files={lost} />
            </>
          )}
        </div>
      )}
      <Switch on={wish.chat} onChange={(chat) => onWish({ ...wish, chat })} label={`The chat, ${plural(back.messages, "message")}`} note="It goes on from there, as if nothing had been said after it. The whole chat as it is now goes to the archive." />
      {back.stays.length > 0 && (
        <Notice tone="warn">
          This stays done, because it cannot be taken back:
          <ul className="mt-1 flex list-disc flex-col gap-0.5 pl-4.5 marker:text-faint">
            {back.stays.slice(0, 12).map((s, i) => (
              <li key={i} className="wrap-anywhere">
                {s.what}
                {s.unseen && <span className="text-faint"> (it may also have changed files, and nobody has seen which)</span>}
              </li>
            ))}
            {back.stays.length > 12 && <li>and {back.stays.length - 12} more</li>}
          </ul>
        </Notice>
      )}
    </div>
  );
}

export function GoBack({ conversation, n, what, onClose }: { conversation: string; n: number; what: "step" | "question"; onClose: () => void }) {
  const [back, setBack] = useState<WayBack | null>(null);
  const [error, setError] = useState<Problem | null>(null);
  const [wish, setWish] = useState<Wish>({ files: true, others: false, chat: true });
  const [busy, setBusy] = useState(false);
  const path = `/conversations/${conversation}/back`;
  useEffect(() => {
    // Looked at anew each time, because the files can change without the app.
    get<WayBack>(`${path}${query({ n })}`).then(setBack, (e) => setError(asProblem(e)));
  }, [path, n]);
  const files = !!back?.files.some((f) => !f.lost && (!f.others || wish.others)) && wish.files;
  const go = async () => {
    setBusy(true);
    const went = await attempt(() => post<{ execution: string | null; kept: string | null }>(path, { n, ...wish, files }));
    setBusy(false);
    if (!went) return;
    toast(went.execution ? "The files are as they were then." : "The chat goes on from there.", "good", went.kept ? "The whole chat as it was is in the archive." : "", 6_000);
    onClose();
  };
  return (
    <Dialog
      title={`Go back to before this ${what}`}
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" icon={Undo2} busy={busy} data-first="" disabled={!back || (!files && !wish.chat)} onClick={go}>
            Go back
          </Button>
        </>
      }
    >
      {error && <Trouble error={error} />}
      {!back && !error && <Loading />}
      {back && <Preview back={back} wish={wish} onWish={setWish} />}
    </Dialog>
  );
}

/** Where somebody went back: a thin line, with the way forth again. */
export function WentBack({ s }: { s: Step }) {
  const [busy, setBusy] = useState(false);
  const turn = async (what: "undo" | "redo") => {
    setBusy(true);
    await attempt(() => post(`/executions/${s.id}/${what}`), what === "undo" ? "The newer files are back." : "The files are as they were then.");
    setBusy(false);
  };
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg bg-sunken px-3 py-1.5 text-[0.8375rem] text-soft">
      <Undo2 size={14} aria-hidden className="shrink-0 text-faint" />
      <span className="min-w-0 flex-1 truncate">
        {s.status === "FAILED" ? (s.error ?? "Going back did not work.") : s.undone ? `${s.summary}, then you brought the newer ones back` : `You went back: ${(s.summary ?? "").replace(/^P/, "p")}`}
      </span>
      <span className="text-faint">{when(s.created_at)}</span>
      {s.status === "SUCCEEDED" && !s.undone && s.changed_files && (
        <Button small busy={busy} onClick={() => turn("undo")}>
          Bring the newer files back
        </Button>
      )}
      {s.undone && s.redo && (
        <Button small busy={busy} onClick={() => turn("redo")}>
          Go back again
        </Button>
      )}
    </div>
  );
}
