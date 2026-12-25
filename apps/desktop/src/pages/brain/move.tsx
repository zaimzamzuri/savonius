// Taking what the app has learned to another PC: one file goes out, and one comes in.

import { FileUp } from "lucide-react";
import { useRef, useState } from "react";
import { post, query, save, send } from "../../lib/api";
import { broughtText, sumOf } from "../../lib/brain";
import { dayOf, plural } from "../../lib/format";
import { useProjects } from "../../lib/state";
import type { BrainFile, BroughtIn, NotesOf, Project, State } from "../../lib/types";
import { Button, Dialog, Field, Notice, Select, Switch, attempt, cx, toast } from "../../ui";

const ALL = "all";
export function Export({ counts, brand, onClose }: { counts: NotesOf[]; brand: State["brand"]; onClose: () => void }) {
  const projects = useProjects().data ?? [];
  const [what, setWhat] = useState(ALL);
  const [secret, setSecret] = useState(false);
  const chosen = counts.filter((c) => what === ALL || (c.project_id ?? "") === what);
  const some = sumOf(chosen, "private");
  const n = sumOf(chosen, "notes") - (secret ? 0 : some);
  const name = (c: NotesOf) => (c.project_id === null ? "What holds everywhere" : (projects.find((p) => p.id === c.project_id)?.name ?? "A project"));
  const out = async () => {
    const path = `/brain/export${query({ project_id: what === ALL ? null : what, private: secret || null })}`;
    if (await attempt(() => save(path, `${brand.slug}-brain-${new Date().toLocaleDateString("sv")}.json`).then(() => true))) onClose();
  };
  return (
    <Dialog
      title="Export"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" disabled={!n} onClick={out}>
            Save the file
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4 text-sm">
        <p className="text-soft">One file with your notes. On your other PC, choose Import on this page. What is there already is not doubled.</p>
        <Field label="Which notes">
          {(id) => <Select id={id} value={what} options={[[ALL, `All of them (${sumOf(counts, "notes")})`], ...counts.map((c): [string, string] => [c.project_id ?? "", `${name(c)} (${c.notes})`])]} onPick={setWhat} />}
        </Field>
        {some > 0 && <Switch on={secret} onChange={setSecret} label={`Also my private notes (${some})`} note="Anybody who gets the file can read them." />}
        <p className="text-soft">
          {plural(n, "note")} will be in it. Keys and passwords that the app knows are never part of a note.
        </p>
      </div>
    </Dialog>
  );
}

const WHO: [mine: boolean, title: string, note: string][] = [
  [true, "I did, on another PC of mine", "The notes are used at once."],
  [false, "Somebody else", "Every note waits for your OK first. It could tell models to do something that you do not want."],
];
const OUT = "leave out";

interface Found {
  view: BrainFile;
  projects: Project[];
  mine: boolean | null;
  onMine: (mine: boolean) => void;
  places: Record<string, string>;
  onPlaces: (places: Record<string, string>) => void;
}
/** What is in the file, and what the user has to say before anything comes in. */
export function Found({ view, projects, mine, onMine, places, onPlaces }: Found) {
  const unknown = view.projects.filter((p) => !p.here);
  const known = view.projects.filter((p) => p.here);
  return (
    <>
      <p>
        <span className="font-medium">{plural(view.notes, "note")}</span>
        {dayOf(view.made_at) && <> from {dayOf(view.made_at)}</>}
        {view.private > 0 && <>, {view.private} of them private</>}.
      </p>
      <div role="radiogroup" aria-label="Who made this file?" className="flex flex-col gap-2">
        <div className="font-medium">Who made this file?</div>
        {WHO.map(([is, title, note]) => (
          <label key={title} className={cx("flex cursor-pointer items-start gap-3 rounded-lg border px-3.5 py-2.5", mine === is ? "border-accent bg-tint" : "border-line hover:border-strong")}>
            <input type="radio" name="who" className="mt-1 accent-accent" checked={mine === is} onChange={() => onMine(is)} />
            <span>
              {title}
              <span className="block text-[0.8125rem] text-soft">{note}</span>
            </span>
          </label>
        ))}
      </div>
      {known.length > 0 && <p className="text-soft">The notes of {known.map((p) => p.name).join(", ")} go to the project of the same name here.</p>}
      {unknown.length > 0 && (
        <div className="flex flex-col gap-2">
          <Notice>{unknown.length === 1 ? "One project in the file is" : `${unknown.length} projects in the file are`} not known here. Say where the notes go.</Notice>
          {unknown.map((p) => (
            <div key={p.id} className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <span className="min-w-40 flex-1">
                {p.name} <span className="text-faint">{plural(p.notes, "note")}</span>
              </span>
              <Select
                aria-label={`Notes of ${p.name}`}
                className="w-56!"
                value={places[p.id] ?? OUT}
                options={[[OUT, "Leave them out"], ["", "Everywhere"], ...projects.filter((x) => !x.archived).map((x): [string, string] => [x.id, x.name])]}
                onPick={(to) => onPlaces({ ...places, [p.id]: to })}
              />
            </div>
          ))}
        </div>
      )}
    </>
  );
}

export function Import({ onClose }: { onClose: () => void }) {
  const projects = useProjects().data ?? [];
  const picker = useRef<HTMLInputElement>(null);
  const [file, setFile] = useState<{ name: string; content: unknown; view: BrainFile } | null>(null);
  const [mine, setMine] = useState<boolean | null>(null);
  const [places, setPlaces] = useState<Record<string, string>>({});
  const read = async (chosen: File) => {
    const text = await chosen.text();
    const view = await attempt(async () => (await (await send("POST", "/brain/read", new Blob([text]))).json()) as BrainFile);
    if (view) setFile({ name: chosen.name, content: JSON.parse(text), view });
  };
  const bring = async () => {
    const to = Object.fromEntries(Object.entries(places).filter(([, place]) => place !== OUT));
    const sum = await attempt(() => post<BroughtIn>("/brain/import", { file: file!.content, mine, places: to }));
    if (!sum) return;
    toast(broughtText(sum), "good", mine ? "" : "They wait for your OK at the top of this page.", 8_000);
    onClose();
  };
  return (
    <Dialog
      title="Import"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" disabled={!file || mine === null} onClick={bring}>
            Bring them in
          </Button>
        </>
      }
    >
      <input
        ref={picker}
        type="file"
        accept=".json,application/json"
        hidden
        onChange={(e) => {
          const chosen = e.target.files?.[0];
          if (chosen) void read(chosen);
          e.target.value = "";
        }}
      />
      <div className="flex flex-col gap-4 text-sm">
        {!file ? (
          <>
            <p className="text-soft">Choose the file that was made with Export on this page. You see what is in it before anything comes in.</p>
            <Button kind="main" icon={FileUp} data-first="" className="self-start" onClick={() => picker.current?.click()}>
              Choose the file
            </Button>
          </>
        ) : (
          <Found view={file.view} projects={projects} mine={mine} onMine={setMine} places={places} onPlaces={setPlaces} />
        )}
      </div>
    </Dialog>
  );
}
