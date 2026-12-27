// What is to be made: the words, and the values of the model that makes it.

import { ImagePlus, Sparkles, X } from "lucide-react";
import { type KeyboardEvent, useRef, useState } from "react";
import { call, post, query } from "../../lib/api";
import { useData } from "../../lib/data";
import { type Draft, given, kindOf, noteOf, shapeOf, shownIn, useDraft, useFile, write } from "../../lib/media";
import { change } from "../../lib/state";
import { CTRL } from "../../lib/system";
import type { Artifact, Dial, Makes, MediaView, Piece, State } from "../../lib/types";
import { languages, useVoice } from "../../lib/voice";
import { Button, Card, Dialog, Empty, Field, Fold, IconButton, Input, Link, Segments, Select, TextArea, attempt } from "../../ui";
import { Speakers } from "../voice";

function DialField({ d, value, onChange }: { d: Dial; value: string; onChange: (value: string) => void }) {
  const wide = d.kind === "lines" || d.kind === "text";
  const [note, usual] = [noteOf(d) || undefined, d.usual === null || d.usual === "" ? "" : String(d.usual)];
  return (
    <Field label={d.name} note={d.first && !d.note ? undefined : note} wide={wide}>
      {(id) =>
        d.kind === "choice" ? (
          <Select id={id} value={value} options={[...(usual ? [] : ([["", "The model decides"]] as [string, string][])), ...(d.id === "language" ? languages(d.choices) : d.choices.map((c): [string, string] => [c, c]))]} onPick={onChange} />
        ) : d.kind === "lines" ? (
          <TextArea id={id} rows={5} most={280} value={value} onChange={(e) => onChange(e.target.value)} />
        ) : (
          <Input id={id} inputMode={d.kind === "whole" ? "numeric" : d.kind === "number" ? "decimal" : undefined} placeholder={usual} value={value} onChange={(e) => onChange(e.target.value)} />
        )
      }
    </Field>
  );
}

function Thumb({ id, alt }: { id: string; alt: string }) {
  const url = useFile(`/files/${id}`);
  return <span className="block size-full overflow-hidden rounded-lg bg-sunken">{url && <img src={url} alt={alt} className="size-full object-cover" />}</span>;
}

/** One of the pictures that were made here. */
function FromGallery({ onPick, onClose }: { onPick: (first: Draft["first"]) => void; onClose: () => void }) {
  const { data } = useData<Piece[]>(`/media/pieces${query({ makes: "picture", limit: 40 })}`, "media");
  const all = data?.filter((p) => p.artifact_id);
  return (
    <Dialog title="A picture from the gallery" width="44rem" onClose={onClose}>
      {all && !all.length && <Empty title="There is no picture yet">Make one first, or take a file.</Empty>}
      <div className="grid grid-cols-[repeat(auto-fill,minmax(8rem,1fr))] gap-2.5">
        {all?.map((p) => (
          <button key={p.id} type="button" aria-label={p.words.slice(0, 200)} data-tip={p.words.slice(0, 120)} className="aspect-square rounded-lg" onClick={() => (onPick({ id: p.artifact_id!, name: p.name ?? "Your picture" }), onClose())}>
            <Thumb id={p.artifact_id!} alt="" />
          </button>
        ))}
      </div>
    </Dialog>
  );
}

/** A video can begin with a picture, and a workflow can work with one. */
function First({ makes, first, onChange }: { makes: Makes; first: Draft["first"]; onChange: (first: Draft["first"]) => void }) {
  const file = useRef<HTMLInputElement>(null);
  const [choosing, setChoosing] = useState(false);
  const [loading, setLoading] = useState(false);
  const its = makes === "video" ? "The first picture of the video" : "Your picture";
  const take = async (picture: File | undefined) => {
    if (!picture) return;
    setLoading(true);
    const kept = await attempt(() => call<Artifact>("POST", `/files${query({ name: picture.name || "picture.png" })}`, picture));
    setLoading(false);
    if (kept) onChange({ id: kept.id, name: kept.name });
  };
  return (
    <div className="flex flex-col gap-1">
      <span className="text-[0.8125rem] font-medium">{makes === "video" ? "Begins with a picture" : "Your picture"}</span>
      {first ? (
        <div className="flex items-center gap-2.5 rounded-lg border border-line p-1.5">
          <span className="size-12 shrink-0">
            <Thumb id={first.id} alt={its} />
          </span>
          <span className="min-w-0 flex-1 truncate text-[0.8125rem]">{first.name}</span>
          <IconButton small icon={X} label={makes === "video" ? "Begin without it" : "Go on without it"} onClick={() => onChange(null)} />
        </div>
      ) : (
        <div className="flex flex-wrap gap-1.5">
          <Button small icon={ImagePlus} busy={loading} onClick={() => file.current?.click()}>
            Take a file
          </Button>
          <Button small onClick={() => setChoosing(true)}>
            From the gallery
          </Button>
        </div>
      )}
      <input ref={file} type="file" hidden accept="image/png,image/jpeg,image/webp" aria-label={its} onChange={(e) => (void take(e.target.files?.[0]), (e.target.value = ""))} />
      {choosing && <FromGallery onPick={onChange} onClose={() => setChoosing(false)} />}
    </div>
  );
}

/** Who reads, and how fast. The voices belong to the settings, and here they can be changed for one recording. */
function HowToRead({ draft, state, onChange }: { draft: Draft; state: State; onChange: (values: Draft["values"]) => void }) {
  const { data: v } = useVoice();
  const reader = v?.models.find((m) => m.id === v.reads);
  if (!v || !reader) return null;
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end gap-3">
        <div className="flex flex-col gap-1">
          <span className="text-[0.8125rem] font-medium">Voice</span>
          <Speakers v={v} value={draft.values.speaker ?? state.settings.voice.speaker} onPick={(speaker) => onChange({ ...draft.values, speaker })} />
        </div>
        {reader.speed && (
          <Field label="Speed" note="From 0.5 to 2. 1 is as it was made.">
            {(id) => <Input id={id} inputMode="decimal" className="w-24!" value={draft.values.speed ?? String(state.settings.voice.speed)} onChange={(e) => onChange({ ...draft.values, speed: e.target.value })} />}
          </Field>
        )}
      </div>
      <p className="text-[0.8125rem] text-faint">
        {reader.name} reads. Another voice model can be chosen under <Link to="/settings/voice">Settings</Link>.
      </p>
    </div>
  );
}

export function Form({ makes, v, state }: { makes: Makes; v: MediaView; state: State }) {
  const kind = kindOf(makes);
  const draft = useDraft(makes);
  const [sending, setSending] = useState(false);
  const all = v.models.filter((m) => m.makes === makes);
  const here = all.filter((m) => m.here);
  // What was used for a piece before may be gone.
  const m = here.find((m) => m.id === draft.model) ?? here.find((m) => m.used) ?? here[0];
  const set = (what: Partial<Draft>) => write(makes, what);
  const turn = (id: string, value: string) => set({ values: { ...draft.values, [id]: value } });
  const words = draft.words.trim();
  const make = async () => {
    if (!words || sending) return;
    setSending(true);
    const speed = draft.values.speed?.replace(",", ".");
    const values = m ? given(m.dials, draft.values) : { ...(draft.values.speaker && { speaker: draft.values.speaker }), ...(speed?.trim() && { speed: Number(speed) }) };
    const seed = draft.seed.trim() ? Number(draft.seed) : null;
    await attempt(() => post("/media/pieces", { makes, model: m?.id ?? null, words, values, seed, first: m?.begins ? (draft.first?.id ?? null) : null }));
    setSending(false);
  };
  const send = (e: KeyboardEvent) => {
    if (e.key !== "Enter" || !(e.ctrlKey || e.metaKey)) return;
    e.preventDefault();
    void make();
  };
  const field = (d: Dial) => <DialField key={d.id} d={d} value={shownIn(d, draft.values)} onChange={(value) => turn(d.id, value)} />;
  const [first, more] = [m?.dials.filter((d) => d.first) ?? [], m?.dials.filter((d) => !d.first) ?? []];
  const pick = (model: string) => {
    set({ model: null });
    void attempt(() => change({ media: { models: { [makes]: model } } }));
  };
  return (
    <Card className="flex flex-col gap-3.5 p-4">
      <Field label={kind.ask}>{(id) => <TextArea id={id} rows={makes === "speech" ? 8 : 4} spellCheck placeholder={kind.hint} value={draft.words} onChange={(e) => set({ words: e.target.value })} onKeyDown={send} />}</Field>
      {m?.begins && <First makes={makes} first={draft.first} onChange={(first) => set({ first })} />}
      {m && m.shapes.length > 0 && (
        <Segments
          label="Shape"
          value={shapeOf(m, draft.values)}
          options={m.shapes.map(([name]) => [name, name])}
          onPick={(name) => {
            const [, width, height] = m.shapes.find((s) => s[0] === name)!;
            set({ values: { ...draft.values, width: String(width), height: String(height) } });
          }}
        />
      )}
      {first.length > 0 && <div className="grid grid-cols-2 gap-3">{first.map(field)}</div>}
      {makes === "speech" && <HowToRead draft={draft} state={state} onChange={(values) => set({ values })} />}
      {m && (
        <Fold title="More">
          <div className="grid grid-cols-2 gap-3">
            {here.length > 1 && (
              <Field label="Model" note="Chats take the same one." wide>
                {(id) => <Select id={id} value={m.id} options={here.map((m) => [m.id, m.name])} onPick={pick} />}
              </Field>
            )}
            {more.map(field)}
            <Field label="Seed" note="The same number with the same words and values gives the same result. Empty: another one each time." wide>
              {(id) => <Input id={id} inputMode="numeric" value={draft.seed} onChange={(e) => set({ seed: e.target.value.replace(/\D/g, "").slice(0, 10) })} />}
            </Field>
          </div>
        </Fold>
      )}
      <Button kind="main" icon={Sparkles} disabled={!words} busy={sending} tip={`${CTRL}+Enter`} onClick={make}>
        {kind.make}
      </Button>
    </Card>
  );
}
