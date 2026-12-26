// A field for a folder of this computer, and a button for files to cut. The desktop window opens the system's own chooser, a
// browser gets this one.

import { CornerLeftUp, FileVideo, Folder, FolderOpen, House } from "lucide-react";
import { useEffect, useState } from "react";
import { Button, Dialog, type Icon, IconButton, Input, Select, Trouble, attempt } from ".";
import { far, post, query } from "../lib/api";
import { useData } from "../lib/data";
import { useAppState } from "../lib/state";

interface Places {
  path: string;
  parent: string | null;
  folders: string[];
  /** Videos, pictures and sounds, if they were asked for. */
  files: string[];
  home: string;
  drives: string[];
}
const under = (path: string, name: string) => (/[\\/]$/.test(path) ? path + name : `${path}${path.includes("\\") ? "\\" : "/"}${name}`);

/** For a browser, which cannot open the system's own chooser. `media`: a file is wanted, and not a folder. */
function Folders({ start, media = false, onPick, onClose }: { start: string; media?: boolean; onPick: (path: string) => void; onClose: () => void }) {
  const [path, setPath] = useState(start);
  const { data, error } = useData<Places>(`/system/folders${query({ path, media })}`);
  const [seen, setSeen] = useState<Places | null>(null);
  useEffect(() => {
    if (data) setSeen(data);
  }, [data]);
  return (
    <Dialog
      title={media ? "Choose a video, a picture or a sound" : "Choose a folder"}
      width="36rem"
      onClose={onClose}
      footer={
        <>
          <code className="mr-auto min-w-0 truncate text-[0.8rem] text-soft">{seen?.path}</code>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          {!media && (
            <Button kind="main" disabled={!seen} onClick={() => onPick(seen!.path)}>
              Take this folder
            </Button>
          )}
        </>
      }
    >
      <div className="mb-2 flex items-center gap-1.5">
        <IconButton small icon={CornerLeftUp} label="One level up" disabled={!seen?.parent} onClick={() => setPath(seen!.parent!)} />
        <IconButton small icon={House} label="Your own folder" onClick={() => setPath(seen?.home ?? "")} />
        {(seen?.drives.length ?? 0) > 1 && <Select aria-label="Drive" className="h-8 w-auto! py-0" value="" options={[["", "Drive"], ...seen!.drives.map((d) => [d, d] as [string, string])]} onPick={(d) => d && setPath(d)} />}
      </div>
      {error && <Trouble error={error} />}
      <ul className="h-72 overflow-y-auto rounded-xl border border-line p-1">
        {seen?.folders.map((f) => (
          <li key={f}>
            <button type="button" onClick={() => setPath(under(seen.path, f))} className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1 text-left text-sm hover:bg-sunken">
              <Folder size={15} aria-hidden className="text-faint" />
              <span className="truncate">{f}</span>
            </button>
          </li>
        ))}
        {seen?.files.map((f) => (
          <li key={f}>
            <button type="button" onClick={() => onPick(under(seen.path, f))} className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1 text-left text-sm hover:bg-sunken">
              <FileVideo size={15} aria-hidden className="text-accent" />
              <span className="truncate">{f}</span>
            </button>
          </li>
        ))}
        {seen && !seen.folders.length && !seen.files.length && <li className="px-3 py-6 text-center text-sm text-faint">{media ? "No videos, pictures or sounds in here." : "No folders in here."}</li>}
      </ul>
    </Dialog>
  );
}

/** The button that opens a chooser. */
export function Browse({ start, onPick, small }: { start: string; onPick: (path: string) => void; small?: boolean }) {
  const { data: state } = useAppState();
  const [choosing, setChoosing] = useState(false);
  const choose = async () => {
    if (!state?.desktop) return setChoosing(true);
    const found = await attempt(() => post<{ path: string | null }>("/system/folder"));
    if (found?.path) onPick(found.path);
  };
  return (
    <>
      <Button small={small} icon={FolderOpen} onClick={choose}>
        Browse
      </Button>
      {choosing && (
        <Folders
          start={start}
          onClose={() => setChoosing(false)}
          onPick={(p) => {
            onPick(p);
            setChoosing(false);
          }}
        />
      )}
    </>
  );
}

export function FolderField({ id, value, onChange }: { id: string; value: string; onChange: (path: string) => void }) {
  const { data: state } = useAppState();
  return (
    <div className="flex gap-2">
      <Input id={id} value={value} placeholder={state?.system === "windows" ? "C:\\…" : "/…"} onChange={(e) => onChange(e.target.value)} className="font-mono text-[0.85rem]" />
      <Browse start={value} onPick={onChange} />
    </div>
  );
}

/** Where somebody looked for a file last. The next one is usually beside it. */
let last = "";
/** Lets the user choose videos, pictures and sounds on the PC where the app runs. */
export function PickFiles({ label, icon, kind, small, busy, onPick }: { label: string; icon: Icon; kind?: "main" | "plain"; small?: boolean; busy?: boolean; onPick: (paths: string[]) => Promise<unknown> }) {
  const { data: state } = useAppState();
  const [choosing, setChoosing] = useState(false);
  const choose = async () => {
    if (!state?.desktop || far) return setChoosing(true);
    const found = await attempt(() => post<{ paths: string[] }>("/system/files"));
    if (found?.paths.length) await onPick(found.paths);
  };
  return (
    <>
      <Button kind={kind} small={small} icon={icon} busy={busy} onClick={choose}>
        {label}
      </Button>
      {choosing && (
        <Folders
          media
          start={last}
          onClose={() => setChoosing(false)}
          onPick={(p) => {
            last = p.replace(/[\\/][^\\/]*$/, "");
            setChoosing(false);
            void onPick([p]);
          }}
        />
      )}
    </>
  );
}
