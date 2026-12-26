// Copies of everything, and the way back. A part of the settings.

import { FileInput, FolderOpen, HardDriveDownload, RotateCcw, Trash2 } from "lucide-react";
import { useRef, useState } from "react";
import { far, post, put, query, remove } from "../lib/api";
import { useData } from "../lib/data";
import { moment, plural, size } from "../lib/format";
import { returning } from "../lib/live";
import type { Backup, State } from "../lib/types";
import { Badge, Button, Empty, IconButton, Loading, Notice, Trouble, ask, attempt } from "../ui";

/** In the middle of a sentence. */
const from = (b: Backup) => moment(b.made_at).replace(/^[TY]/, (c) => c.toLowerCase());
const WHY = { you: "", itself: "by the app", before: "before another one was brought back", update: "by an update" };

export function Backups({ state }: { state: State }) {
  const { data, error, reload } = useData<{ folder: string; items: Backup[] }>("/backups", "backups", "settings");
  const [busy, setBusy] = useState("");
  const [waits, setWaits] = useState<Backup | null>(null);
  const file = useRef<HTMLInputElement>(null);
  const work = async (what: string, job: () => Promise<unknown>, done?: string) => {
    setBusy(what);
    await attempt(job, done);
    setBusy("");
  };

  const bringBack = async (b: Backup) => {
    const after = "What is here now becomes a backup first, so you can change your mind." + (state.desktop ? " The app closes for a moment and starts again." : "");
    const files = b.files === null ? "" : ", your own texts and all attached files";
    const yes = await ask({
      title: b.ours ? `Bring back the backup from ${from(b)}?` : `Bring in the file from ${from(b)}?`,
      text: b.ours ? (
        `${plural(b.conversations, "chat")}, the settings${files} go back to how they were then. The files in your projects' folders are not touched. ${after}`
      ) : (
        <div className="flex flex-col gap-2">
          <p>
            It was not made on this computer. {plural(b.conversations, "chat")}
            {files} take the place of what is here now.
          </p>
          <p>What was allowed there is asked again here: accounts need their keys, projects wait until you choose their folder, and tool servers wait for your yes. Your rules about costs stay as they are.</p>
          <p>The texts in it tell models how to behave, so take only a file from somebody you trust.</p>
          <p>{after}</p>
        </div>
      ),
      yes: b.ours ? "Bring it back" : "Bring it in",
    });
    if (yes === null) return;
    await work(b.path, async () => {
      const { restarts } = await post<{ restarts: boolean }>("/backups/restore", { path: b.path });
      if (restarts) returning.set(true);
      else setWaits(b);
    });
  };
  const take = (picked: File | undefined) =>
    picked &&
    work("file", async () => {
      const b = await put<Backup>(`/backups/${encodeURIComponent(picked.name)}`, picked);
      await reload();
      setBusy("");
      await bringBack(b);
    });
  const drop = async (b: Backup) => {
    const yes = await ask({ title: "Delete this backup?", text: `The one from ${from(b)}. It cannot be brought back after that.`, yes: "Delete for good", bad: true });
    if (yes !== null) await attempt(() => remove(`/backups${query({ path: b.path })}`), "Deleted.");
  };

  return (
    <div className="flex flex-col gap-3 border-b border-line px-4 py-3">
      <div>
        <div className="text-sm">Backups</div>
        <div className="max-w-2xl text-[0.8125rem] text-faint">
          A copy of everything in one file: chats, settings, numbers, your own texts and attached files. Your API keys are never in it, they stay in your system's own safe for passwords. The file has no password, so keep it where only you can read it.
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <Button small kind="main" icon={HardDriveDownload} busy={busy === "make"} onClick={() => work("make", () => post("/backup"), "The backup is made.")}>
          Back up now
        </Button>
        <Button small icon={FileInput} busy={busy === "file"} onClick={() => file.current?.click()}>
          Use a backup file
        </Button>
        {!far && (
          <Button small kind="quiet" icon={FolderOpen} onClick={() => attempt(() => post("/system/open", { what: "backups" }))} disabled={!data?.items.length}>
            Open the folder
          </Button>
        )}
        <input
          ref={file}
          type="file"
          accept=".db"
          hidden
          aria-label="A backup file"
          onChange={(e) => {
            void take(e.target.files?.[0]);
            e.target.value = "";
          }}
        />
      </div>
      {waits && (
        <Notice tone="good">
          The backup from {from(waits)} comes back at the next start. Close {state.brand.name} where you started it (Ctrl+C), then start it again.
        </Notice>
      )}
      {error ? (
        <Trouble error={error} retry={reload} />
      ) : !data ? (
        <Loading />
      ) : !data.items.length ? (
        <Empty icon={HardDriveDownload} title="No backup yet">
          {state.settings.data.backup_every_days ? "The app makes one by itself as soon as there is something to keep." : "The app makes none by itself, because you switched that off."}
        </Empty>
      ) : (
        <ul className="overflow-hidden rounded-xl border border-line">
          {data.items.map((b) => (
            <li key={b.path} className="flex flex-wrap items-center gap-x-4 gap-y-1 border-b border-line px-3 py-1.5 text-[0.8375rem] last:border-0">
              <span className="min-w-40 flex-1" data-tip={b.path}>
                {b.made_at ? moment(b.made_at) : b.name} {b.ours && WHY[b.why] && <span className="text-faint">{WHY[b.why]}</span>}
              </span>
              {!b.ours && !b.problem && <Badge tip="The app did not make this file on this computer. Its chats come along, but nothing that was allowed there.">From elsewhere</Badge>}
              {b.problem ? (
                <Badge tone="warn" tip={b.problem}>
                  Cannot be used
                </Badge>
              ) : (
                <span className="text-soft tabular-nums">{plural(b.conversations, "chat")}</span>
              )}
              <span className="w-20 text-right text-soft tabular-nums">{size(b.size)}</span>
              <span className="flex items-center gap-1">
                <Button small kind="quiet" icon={RotateCcw} busy={busy === b.path} disabled={!!b.problem || (!!busy && busy !== b.path)} onClick={() => bringBack(b)}>
                  Bring back
                </Button>
                <IconButton small icon={Trash2} label="Delete this backup" onClick={() => drop(b)} />
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
