// Small fields that the parts of the editor share. Each of them tells the engine only when the user is done with it, because
// every change is a step that can be undone.

import { useEffect, useState } from "react";
import { clockOf } from "../../lib/film";
import type { FilmStyle } from "../../lib/types";
import { Field, Input, Select, cx } from "../../ui";

/** A moment such as "1:02.5". What is no moment is said by the engine, and the old one comes back. */
export function Moment({ label, value, onDone, note }: { label: string; value: number; onDone: (text: string) => Promise<unknown>; note?: string }) {
  const shown = clockOf(value, 2);
  const [text, setText] = useState(shown);
  useEffect(() => setText(shown), [shown]);
  const done = () => {
    if (text.trim() === shown) return;
    void onDone(text.trim()).finally(() => setText(shown));
  };
  return (
    <Field label={label} note={note}>
      {(id) => <Input id={id} value={text} inputMode="decimal" className="tabular-nums" onChange={(e) => setText(e.target.value)} onBlur={done} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />}
    </Field>
  );
}

export function Slider({ label, value, least = 0, most, step = 1, unit = "%", note, disabled, onDone }: { label: string; value: number; least?: number; most: number; step?: number; unit?: string; note?: string; disabled?: boolean; onDone: (n: number) => void }) {
  const [now, setNow] = useState(value);
  useEffect(() => setNow(value), [value]);
  const done = () => now !== value && onDone(now);
  return (
    <Field label={`${label}: ${now} ${unit}`} note={note}>
      {(id) => <input id={id} type="range" min={least} max={most} step={step} value={now} disabled={disabled} className="h-7 w-full accent-accent" onChange={(e) => setNow(Number(e.target.value))} onPointerUp={done} onKeyUp={done} onBlur={done} />}
    </Field>
  );
}

const COLOURS = ["#ffffff", "#ffd400", "#ff9500", "#ff3b30", "#ff2d92", "#34c759", "#0a84ff", "#000000"];
const NAMES = ["White", "Yellow", "Orange", "Red", "Pink", "Green", "Blue", "Black"];
/** How words stand in the picture: of a title, or of the subtitles. */
export function Looks({ value, onChange }: { value: FilmStyle; onChange: (w: Partial<FilmStyle>) => void }) {
  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-3">
      <Field label="Place">{(id) => <Select id={id} value={value.place} options={[["top", "At the top"], ["middle", "In the middle"], ["bottom", "At the bottom"]]} onPick={(place) => onChange({ place })} />}</Field>
      <Field label="Size">{(id) => <Select id={id} value={value.size} options={[["small", "Small"], ["normal", "Normal"], ["large", "Large"]]} onPick={(size) => onChange({ size })} />}</Field>
      <Field label="Letters">{(id) => <Select id={id} value={value.look} options={[["plain", "With a dark line"], ["box", "On a dark box"]]} onPick={(look) => onChange({ look })} />}</Field>
      <fieldset className="col-span-full flex flex-col gap-1.5">
        <legend className="text-[0.8125rem] font-medium">Colour</legend>
        <div className="flex flex-wrap items-center gap-1.5 pt-1.5">
          {COLOURS.map((c, n) => (
            <button key={c} type="button" aria-label={NAMES[n]} data-tip={NAMES[n]} aria-pressed={value.colour === c} onClick={() => onChange({ colour: c })} style={{ background: c }} className={cx("size-6 rounded-full border border-strong", value.colour === c && "ring-2 ring-accent ring-offset-2 ring-offset-bg")} />
          ))}
          <label className="ml-1 flex items-center gap-1.5 text-[0.8125rem] text-soft">
            <Own value={value.colour} onDone={(colour) => onChange({ colour })} />
            Another one
          </label>
        </div>
      </fieldset>
    </div>
  );
}
/** The browser tells every colour on the way to the one that is chosen. Only the last one is a change. */
function Own({ value, onDone }: { value: string; onDone: (colour: string) => void }) {
  const [now, setNow] = useState(value);
  useEffect(() => setNow(value), [value]);
  return <input type="color" value={now} className="h-6 w-8 cursor-pointer rounded border border-strong bg-panel p-0.5" onChange={(e) => setNow(e.target.value)} onBlur={() => now !== value && onDone(now)} />;
}
