// The finished video: where it goes, what it is called, and how good it is.

import { useState } from "react";
import { begin, clockOf } from "../../lib/film";
import type { FilmView, State } from "../../lib/types";
import { Button, Dialog, Field, Fold, Input, Segments, Select, attempt } from "../../ui";
import { FolderField } from "../../ui/folder";

const LINES: [string, string][] = [["720", "720p"], ["1080", "1080p"], ["1440", "1440p"], ["2160", "4K"]];
const SPEEDS: [string, string][] = [["veryfast", "Very fast, larger file"], ["fast", "Fast"], ["medium", "Usual"], ["slow", "Slow, smaller file"], ["slower", "Slower, still smaller"]];

export function Finish({ v, state, onClose }: { v: FilmView; state: State; onClose: () => void }) {
  const last = state.settings.films.quality;
  const [name, setName] = useState(v.film.title);
  const [folder, setFolder] = useState(v.folder);
  const [lines, setLines] = useState(String(last.lines));
  const [crf, setCrf] = useState(last.crf);
  const [preset, setPreset] = useState(last.preset);
  const [busy, setBusy] = useState(false);
  const short = Math.min(v.cut.width, v.cut.height);
  const at = (n: number) => Math.round((n * Number(lines)) / short / 2) * 2;
  const start = async () => {
    setBusy(true);
    const begun = await attempt(() => begin(v.film.id, { do: "export", folder: folder.trim(), name: name.trim() || v.film.title, quality: { lines: Number(lines), crf, preset } }).then(() => true));
    setBusy(false);
    if (begun) onClose();
  };
  return (
    <Dialog
      title="Make the video"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} disabled={!folder.trim()} onClick={start}>
            Make it
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label="Name">{(id) => <Input id={id} value={name} onChange={(e) => setName(e.target.value)} />}</Field>
        <Field label="Folder">{(id) => <FolderField id={id} value={folder} onChange={setFolder} />}</Field>
        <div className="flex flex-col gap-1.5">
          <span className="text-[0.8125rem] font-medium">Size</span>
          <Segments label="Size" value={lines} options={LINES} onPick={setLines} />
          <p className="text-[0.8125rem] text-faint">
            {at(v.cut.width)} × {at(v.cut.height)}, {v.cut.fps} pictures a second, {clockOf(v.long, 0)} long. An MP4 file that plays everywhere.
          </p>
        </div>
        <Fold title="More values">
          <div className="grid gap-3 pt-1 sm:grid-cols-2">
            <Field label={`Quality: ${crf}`} note="Smaller is better and makes a larger file. 20 is usual.">
              {(id) => <input id={id} type="range" min={12} max={32} value={crf} className="h-7 w-full accent-accent" onChange={(e) => setCrf(Number(e.target.value))} />}
            </Field>
            <Field label="Speed" note="More time gives a smaller file that looks the same.">{(id) => <Select id={id} value={preset} options={SPEEDS} onPick={setPreset} />}</Field>
          </div>
        </Fold>
        <p className="text-[0.8125rem] text-faint">It is made from your own files, not from the small copies that you see here. No other file is written over.</p>
      </div>
    </Dialog>
  );
}
