// The user's own ComfyUI: whether it is there, and which of its workflows stand here beside the other models.

import { FileUp, Pencil, Plus, Trash2 } from "lucide-react";
import { useRef, useState } from "react";
import { call, post, remove } from "../../lib/api";
import { useData } from "../../lib/data";
import { plural, when } from "../../lib/format";
import { Outside } from "../../lib/markdown";
import { change } from "../../lib/state";
import type { ComfyRun, ComfyView, Dial, Flow, FlowFound, Maker, Makes, MediaView } from "../../lib/types";
import { Badge, Button, Card, Dialog, Empty, Field, Fold, IconButton, Input, Loading, Notice, Select, Trouble, ask, attempt } from "../../ui";

/** Speech is made by the voice models alone. */
const KINDS: [Makes, string][] = [
  ["picture", "A picture"],
  ["video", "A video"],
  ["music", "Music"],
  ["sound", "A sound"],
];

/** What the user has decided about a workflow, before it is kept. */
interface Draft {
  id: string | null;
  name: string;
  makes: Makes;
  words: string;
  first: string;
  /** By the place in the workflow: the name in the form, and whether it stands there at once. */
  values: Record<string, { name: string; first: boolean }>;
}

/** What is proposed for a workflow that is new here, or what the user has chosen for one before. Exported for the tests. */
export function propose(found: FlowFound, makes: Makes, old: Flow | null): Draft {
  const { reading } = found;
  const chosen = old ? old.dials : reading.values.filter((v) => v.likely).map((v) => v.dial);
  return {
    id: old?.id ?? null,
    name: old?.name ?? "",
    // Music and sounds are the same kind of file, so the page on which the user stands decides.
    makes: old?.makes ?? (reading.makes === "music" && makes === "sound" ? "sound" : reading.makes),
    words: old?.words ?? reading.words[0][0],
    first: old ? (old.first ?? "") : (reading.firsts[0]?.[0] ?? ""),
    values: Object.fromEntries(chosen.map((d) => [d.goes!, { name: d.name, first: d.first }])),
  };
}

/** What was known when it was taken over. ComfyUI may be closed now, and then nobody knows the limits and the choices. */
export function asBefore(found: FlowFound, old: Flow, here: boolean): FlowFound {
  const values = found.reading.values.map((v) => ({ ...v, dial: (!here && old.dials.find((d) => d.goes === v.dial.goes)) || v.dial }));
  // The ending was seen from what came out then. The nodes alone say less.
  return { ...found, reading: { ...found.reading, values, ending: old.ending } };
}

/** What goes to the engine. Exported for the tests. */
export function wishOf(found: FlowFound, draft: Draft) {
  const { reading, graph } = found;
  const dials: Dial[] = reading.values.flatMap(({ dial }) => {
    const value = draft.values[dial.goes!];
    return value && dial.goes !== draft.words ? [{ ...dial, name: value.name.trim() || dial.name, first: value.first }] : [];
  });
  return { id: draft.id, name: draft.name, makes: draft.makes, graph, words: draft.words, seeds: reading.seeds, first: draft.first || null, ending: reading.ending, dials };
}

/** Which of its values stand in the form. */
function Settle({ found, makes, old, onClose }: { found: FlowFound; makes: Makes; old: Flow | null; onClose: () => void }) {
  const [draft, setDraft] = useState(() => propose(found, makes, old));
  const [busy, setBusy] = useState(false);
  const set = (what: Partial<Draft>) => setDraft({ ...draft, ...what });
  const { reading } = found;
  const turn = (d: Dial, value: Draft["values"][string] | null) => {
    const { [d.goes!]: _, ...others } = draft.values;
    set({ values: value ? { ...others, [d.goes!]: value } : others });
  };
  const keep = async () => {
    setBusy(true);
    const kept = await attempt(() => post<{ id: string }>("/media/flows", wishOf(found, draft)), old ? "Saved." : "It is here now.");
    setBusy(false);
    if (!kept) return;
    if (!old) await attempt(() => change({ media: { models: { [draft.makes]: kept.id } } }));
    onClose();
  };
  const row = ({ dial: d }: FlowFound["reading"]["values"][number]) => {
    const value = draft.values[d.goes!];
    return (
      <li key={d.goes} className="flex flex-wrap items-center gap-x-3 gap-y-1.5 py-1.5">
        <label className="flex min-w-48 flex-1 items-center gap-2 text-sm">
          <input type="checkbox" className="accent-accent" checked={!!value} onChange={(e) => turn(d, e.target.checked ? { name: d.name, first: d.first } : null)} />
          <span className="min-w-0 truncate">{d.name}</span>
          <span className="min-w-0 truncate text-[0.8125rem] text-faint">{String(d.usual ?? "")}</span>
        </label>
        {value && (
          <span className="flex items-center gap-3">
            <Input className="w-52!" aria-label={`Name of ${d.name} in the form`} value={value.name} onChange={(e) => turn(d, { ...value, name: e.target.value })} />
            <label className="flex items-center gap-1.5 text-[0.8125rem]" data-tip="It stands in the form directly, and chats can set it. The others are under More.">
              <input type="checkbox" className="accent-accent" checked={value.first} onChange={(e) => turn(d, { ...value, first: e.target.checked })} />
              Show at once
            </label>
          </span>
        )}
      </li>
    );
  };
  const offered = reading.values.filter((v) => v.dial.goes !== draft.words);
  const [likely, others] = [offered.filter((v) => v.likely || draft.values[v.dial.goes!]), offered.filter((v) => !v.likely && !draft.values[v.dial.goes!])];
  return (
    <Dialog
      title={old ? "Change the workflow" : "Take over a workflow"}
      width="44rem"
      onClose={onClose}
      footer={
        <Button kind="main" busy={busy} disabled={!draft.name.trim()} onClick={keep}>
          {old ? "Save" : "Take it over"}
        </Button>
      }
    >
      <div className="flex flex-col gap-4">
        {found.lacks.length > 0 && <Notice tone="warn">ComfyUI does not know {plural(found.lacks.length, "node")} of it: {found.lacks.slice(0, 5).join(", ")}. Install what is missing there first.</Notice>}
        <div className="grid gap-3 sm:grid-cols-2">
          <Field label="Name">{(id) => <Input id={id} autoFocus maxLength={60} placeholder="Photos with my style" value={draft.name} onChange={(e) => set({ name: e.target.value })} />}</Field>
          <Field label="It makes">{(id) => <Select id={id} value={draft.makes} options={KINDS} onPick={(makes) => set({ makes })} />}</Field>
          {reading.words.length > 1 && (
            <Field label="Your words go to" wide>
              {(id) => <Select id={id} value={draft.words} options={reading.words} onPick={(words) => set({ words })} />}
            </Field>
          )}
          {reading.firsts.length > 0 && (
            <Field label="Your picture goes to" note="Then you can give it a picture to work with." wide>
              {(id) => <Select id={id} value={draft.first} options={[...reading.firsts, ["", "Always the one in the workflow"]]} onPick={(first) => set({ first })} />}
            </Field>
          )}
        </div>
        <section aria-label="Values in the form">
          <h3 className="text-sm font-medium">What you want to set here</h3>
          <p className="text-[0.8125rem] text-faint">Everything else stays as it is in the workflow.</p>
          <ul className="mt-1 divide-y divide-line">{likely.map(row)}</ul>
          {others.length > 0 && (
            <Fold title={`${others.length} more`}>
              <ul className="divide-y divide-line">{others.map(row)}</ul>
            </Fold>
          )}
        </section>
      </div>
    </Dialog>
  );
}

/** Where a workflow comes from: something that was made there, or a file. */
function Choose({ here, onFound, onClose }: { here: boolean; onFound: (found: FlowFound) => void; onClose: () => void }) {
  const file = useRef<HTMLInputElement>(null);
  const { data, error, reload } = useData<ComfyRun[]>(here ? "/media/comfy/runs" : null);
  const [busy, setBusy] = useState("");
  const read = async (what: string, from: () => Promise<object>) => {
    setBusy(what);
    const found = await attempt(async () => post<FlowFound>("/media/comfy/read", await from()));
    setBusy("");
    if (found) onFound(found);
  };
  const open = (f: File | undefined) =>
    f &&
    read("file", async () => {
      const text = await f.text();
      try {
        return { graph: JSON.parse(text) };
      } catch {
        throw new Error("This is not a workflow of ComfyUI.");
      }
    });
  return (
    <Dialog title="Take over a workflow" width="40rem" onClose={onClose}>
      <div className="flex flex-col gap-3">
        <p className="text-sm">Choose something that ComfyUI has made, and the workflow behind it comes here.</p>
        {error && <Trouble error={error} retry={reload} />}
        {here && !data && !error && <Loading />}
        {data && !data.length && (
          <Empty title="Nothing was made there yet" action={<Button onClick={reload}>Look again</Button>}>
            Run your workflow once in ComfyUI, then it stands here.
          </Empty>
        )}
        <ul className="flex flex-col gap-1.5">
          {data?.map((r) => (
            <li key={r.id}>
              <Button className="w-full justify-start! text-left" busy={busy === r.id} disabled={!!busy} onClick={() => read(r.id, async () => ({ run: r.id }))}>
                <span className="min-w-0 flex-1 truncate">{r.words || "Without words"}</span>
                <span className="shrink-0 text-[0.8125rem] text-faint">
                  {KINDS.find((k) => k[0] === r.makes)?.[1]}, {plural(r.nodes, "node")}
                  {r.at ? `, ${when(r.at)}` : ""}
                </span>
              </Button>
            </li>
          ))}
        </ul>
        <div className="flex flex-wrap items-center gap-2 border-t border-line pt-3">
          <Button small icon={FileUp} busy={busy === "file"} onClick={() => file.current?.click()}>
            Take a file
          </Button>
          <span className="text-[0.8125rem] text-faint">In ComfyUI: File &gt; Export Workflow (API)</span>
        </div>
        <input ref={file} type="file" hidden accept=".json,application/json" aria-label="A workflow of ComfyUI" onChange={(e) => (void open(e.target.files?.[0]), (e.target.value = ""))} />
      </div>
    </Dialog>
  );
}

/** One workflow that was taken over. Exported for the tests. */
export function FlowRow({ m, onChange }: { m: Maker; onChange: () => void }) {
  const forget = async () => {
    const yes = await ask({ title: `Remove ${m.name}?`, text: "ComfyUI keeps its own workflow, and what was made stays.", yes: "Remove", bad: true });
    if (yes !== null) await attempt(() => remove(`/media/flows/${m.id}`), "Removed.");
  };
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-1.5">
      <div className="flex min-w-40 flex-1 flex-wrap items-center gap-2 text-sm font-medium">
        {m.name}
        {m.used && <Badge tone="good">In use</Badge>}
      </div>
      <span className="flex items-center gap-1.5">
        {!m.used && (
          <Button small onClick={() => attempt(() => change({ media: { models: { [m.makes]: m.id } } }))}>
            Use it
          </Button>
        )}
        <IconButton small icon={Pencil} label={`Change ${m.name}`} onClick={onChange} />
        <IconButton small icon={Trash2} label={`Remove ${m.name}`} onClick={forget} />
      </span>
    </li>
  );
}

function Address({ v }: { v: ComfyView }) {
  const [address, setAddress] = useState(v.address);
  return (
    <form
      className="flex flex-wrap items-end gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        void attempt(() => post("/media/comfy", { address }));
      }}
    >
      <Field label="Address" note="This computer, or another one in your own network.">
        {(id) => <Input id={id} className="w-64!" value={address} onChange={(e) => setAddress(e.target.value)} />}
      </Field>
      <Button type="submit" disabled={address.trim() === v.address}>
        Save
      </Button>
    </form>
  );
}

export function Comfy({ makes, v }: { makes: Makes; v: MediaView }) {
  const { data: there, reload } = useData<ComfyView>("/media/comfy", "settings");
  const [choosing, setChoosing] = useState(false);
  const [found, setFound] = useState<{ found: FlowFound; old: Flow | null } | null>(null);
  const flows = v.models.filter((m) => m.flow && m.makes === makes);
  const edit = async (m: Maker) => {
    const ready = await attempt(async () => {
      const old = await call<Flow>("GET", `/media/flows/${m.id}`);
      return { old, found: await post<FlowFound>("/media/comfy/read", { graph: old.graph }) };
    });
    if (ready) setFound({ old: ready.old, found: asBefore(ready.found, ready.old, !!there?.here) });
  };
  return (
    <Card className="flex flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <div className="min-w-56 flex-1">
          <div className="flex flex-wrap items-center gap-2 text-sm font-medium">
            Your ComfyUI
            {there && <Badge tone={there.here ? "good" : "plain"}>{there.here ? "Running" : "Not running"}</Badge>}
          </div>
          <p className="max-w-xl text-[0.8125rem] text-faint">
            {there?.here ? `Version ${there.version}${there.card ? `, ${there.card}` : ""}.` : "Have it installed? Start it, and your workflows work from here and from your chats."} <Outside href="https://www.comfy.org">What it is</Outside>
          </p>
        </div>
        {there && !there.here ? (
          <Button small onClick={reload}>
            Look again
          </Button>
        ) : null}
        <Button small icon={Plus} kind={there?.here && !flows.length ? "main" : "plain"} disabled={!there} onClick={() => setChoosing(true)}>
          Take over a workflow
        </Button>
      </div>
      {flows.length > 0 && (
        <ul className="flex flex-col gap-3 border-t border-line pt-3">
          {flows.map((m) => (
            <FlowRow key={m.id} m={m} onChange={() => void edit(m)} />
          ))}
        </ul>
      )}
      {there && (
        <Fold title="Address">
          <Address key={there.address} v={there} />
        </Fold>
      )}
      {choosing && <Choose here={!!there?.here} onClose={() => setChoosing(false)} onFound={(f) => (setChoosing(false), setFound({ found: f, old: null }))} />}
      {found && <Settle found={found.found} old={found.old} makes={makes} onClose={() => setFound(null)} />}
    </Card>
  );
}
