// What stands below the timeline: everything that can be changed in a film, one kind of thing after the other.

import { AudioLines, Captions, Clapperboard, Download as Get, FilePlus2, Image as Picture, Music, Plus, Scissors, Trash2, Type } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { post } from "../../lib/api";
import { type Wish, begin, clockOf, losesSides, seconds, soundLong } from "../../lib/film";
import { number, size } from "../../lib/format";
import { comes, toGet, useMedia } from "../../lib/media";
import type { FilmFile, FilmStyle, FilmView, State } from "../../lib/types";
import { languages } from "../../lib/voice";
import { Badge, Button, Empty, Field, Fold, IconButton, Input, Notice, Segments, Select, Switch, TextArea, attempt, cx } from "../../ui";
import { PickFiles } from "../../ui/folder";
import { Download } from "../local/download";
import { Looks, Moment, Slider } from "./fields";
import type { Player } from "./player";

export interface Panel {
  v: FilmView;
  state: State;
  player: Player;
  picked: string | null;
  onPick: (id: string | null) => void;
  onChange: (...w: Wish[]) => Promise<string[] | undefined>;
  onAdd: (paths: string[]) => Promise<unknown>;
}

const inMind = new Intl.DisplayNames(["en"], { type: "language" });
export const languageName = (code: string) => inMind.of(code) ?? code;
const Hint = ({ children }: { children: string }) => <p className="text-[0.8125rem] text-faint">{children}</p>;

// Cutting ----------------------------------------------------------------------------------------

function ClipFields({ v, id, onChange, onPick }: Panel & { id: string }) {
  const clip = v.cut.clips.find((c) => c.id === id);
  const file = v.files.find((f) => f.letter === clip?.file);
  if (!clip || !file) return null;
  const fits = Math.abs(file.width / file.height - v.cut.width / v.cut.height) < 0.02;
  return (
    <section aria-label="The chosen clip" className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        <h3 className="min-w-0 flex-1 truncate text-sm">This clip, from {file.name}</h3>
        <Button small icon={Trash2} onClick={() => void onChange({ do: "remove", id }).then(() => onPick(null))}>
          Take it out
        </Button>
      </div>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-3">
        <Moment label="Begins in its file at" value={clip.from} onDone={(from) => onChange({ do: "trim", id, from })} />
        <Moment label="Ends there at" value={clip.to} onDone={(to) => onChange({ do: "trim", id, to })} />
        {file.sound && <Slider label="Loudness" value={clip.volume} most={200} step={5} note={clip.volume > 100 ? "More than 100 % is only heard in the finished video." : undefined} onDone={(percent) => void onChange({ do: "volume", id, percent })} />}
        {!clip.whole && losesSides(file, v.cut) && <Slider label="Stays in view, from the left" value={clip.focus ?? 50} most={100} onDone={(focus) => void onChange({ do: "frame", id, focus })} />}
      </div>
      {!fits && <Switch on={clip.whole} onChange={(whole) => void onChange({ do: "frame", id, whole })} label="Show the whole picture" note="Nothing is cut off. What stays empty shows the same picture, blurred." />}
    </section>
  );
}

export function Cutting(p: Panel) {
  const { v, player, picked, onChange } = p;
  const [longer, setLonger] = useState("0.5");
  const [leave, setLeave] = useState("0.25");
  const [ums, setUms] = useState(true);
  const read = v.files.some((f) => f.spoken);
  const speaks = v.files.some((f) => f.sound && v.cut.clips.some((c) => c.file === f.letter));
  const chosen = v.cut.clips.some((c) => c.id === picked) ? picked : null;
  return (
    <div className="flex flex-col gap-5">
      {chosen ? <ClipFields {...p} id={chosen} /> : <Hint>Click a clip above to change it. Pull at its ends to make it shorter or longer, and pull it to another place.</Hint>}
      <section aria-label="Pauses" className="flex flex-col gap-3">
        <h3 className="text-sm">Pauses and ums</h3>
        <div className="grid grid-cols-[repeat(auto-fill,minmax(10rem,1fr))] gap-3">
          <Field label="Cut pauses longer than" note="In seconds">{(id) => <Input id={id} value={longer} inputMode="decimal" onChange={(e) => setLonger(e.target.value)} />}</Field>
          <Field label="Leave of each" note="In seconds">{(id) => <Input id={id} value={leave} inputMode="decimal" onChange={(e) => setLeave(e.target.value)} />}</Field>
        </div>
        <Switch on={ums} onChange={setUms} label="Take out the ums as well" note={read ? undefined : "For this its words have to be written down first, under Words."} />
        <Button icon={AudioLines} className="self-start" disabled={!speaks} onClick={() => void onChange({ do: "tighten", longer_than: longer.replace(",", "."), leave: leave.replace(",", "."), keep_ums: !ums })}>
          Cut them
        </Button>
      </section>
      <div className="flex flex-wrap gap-2">
        <Button small icon={Scissors} onClick={() => void onChange({ do: "split", at: seconds(player.time.get()) })}>
          Part the clip here (S)
        </Button>
        <Button small onClick={() => void onChange({ do: "remove", from: 0, to: seconds(player.time.get()) }).then(() => player.go(0))}>
          Take out everything before here
        </Button>
        <Button small onClick={() => void onChange({ do: "remove", from: seconds(player.time.get()), to: seconds(v.long) })}>
          Take out everything after here
        </Button>
      </div>
    </div>
  );
}

// Words ------------------------------------------------------------------------------------------

/** The model that writes down words, and its program, with one click. */
function GetEars() {
  const { data: m } = useMedia();
  const ears = m?.models.find((x) => x.makes === "words");
  if (!m || !ears) return null;
  const engine = m.engines.sounds;
  if (engine.lacks) return <Notice tone="warn">{engine.lacks}</Notice>;
  if (comes(ears) || engine.work)
    return (
      <div className="flex flex-col gap-3">
        {ears.coming.map((d) => (
          <Download key={d.id} d={d} />
        ))}
        {engine.work && <Hint>The program that runs it is on its way too.</Hint>}
      </div>
    );
  return (
    <Notice
      action={
        <Button small kind="main" icon={Get} onClick={() => attempt(() => post(`/media/models/${ears.id}`))}>
          Get it ({size(toGet(ears, m))})
        </Button>
      }
    >
      {ears.name} writes down what is said, on this computer. It is free, and nothing is sent anywhere.
      {engine.problem && <span className="block text-bad">{engine.problem}</span>}
    </Notice>
  );
}

function WriteDown({ v, state, files }: { v: FilmView; state: State; files: FilmFile[] }) {
  const { data: m } = useMedia();
  const ears = m?.models.find((x) => x.makes === "words");
  const usual = state.settings.films.language || navigator.language.split("-")[0];
  const [language, setLanguage] = useState(usual);
  const all = useMemo(() => languages(ears?.languages ?? []), [ears]);
  const busy = v.work.some((w) => w.do === "words");
  if (!m) return null;
  if (!m.ready.words) return <GetEars />;
  return (
    <div className="flex flex-wrap items-end gap-3">
      <Field label="Language that is spoken">{(id) => <Select id={id} className="w-52!" value={language} options={all} onPick={setLanguage} />}</Field>
      <Button kind={files.some((f) => !f.spoken) ? "main" : "plain"} icon={Captions} busy={busy} onClick={() => attempt(async () => void (await Promise.all(files.map((f) => begin(v.film.id, { do: "words", file: f.letter, language })))))}>
        Write down what is said
      </Button>
    </div>
  );
}

function LineField({ text, label, onDone }: { text: string; label: string; onDone: (text: string) => void }) {
  const [now, setNow] = useState(text);
  useEffect(() => setNow(text), [text]);
  return <TextArea aria-label={label} rows={1} value={now} className="border-transparent! bg-transparent! py-1! hover:border-line!" onChange={(e) => setNow(e.target.value)} onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), e.currentTarget.blur())} onBlur={() => now.trim() !== text && onDone(now.trim())} />;
}

function LineList({ v, player, onChange }: Panel) {
  const [language, setLanguage] = useState(v.languages[0]);
  const at = Math.max(0, v.languages.indexOf(language));
  const shown = v.languages[at];
  const time = player.time.use();
  const now = v.lines.findIndex((l) => l.from <= time && time < l.to);
  return (
    <section aria-label="Lines" className="flex flex-col gap-1.5">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="min-w-0 flex-1 text-sm">{v.lines.length === 1 ? "One line" : `${number(v.lines.length)} lines`}</h3>
        {v.languages.length > 1 && <Segments label="Language of the lines" value={shown} options={v.languages.map((l) => [l, languageName(l)])} onPick={setLanguage} />}
      </div>
      <ul className="-mx-1.5 flex flex-col">
        {v.lines.map((l, n) => (
          <li key={`${l.line} ${l.from}`} className={cx("lazy flex items-start gap-1.5 rounded-lg px-1.5 [contain-intrinsic-size:auto_2rem]", n === now && "bg-tint")}>
            <button type="button" aria-label={`Go to ${clockOf(l.from)}`} className="mt-1 shrink-0 rounded px-1 text-[0.8rem] text-accent tabular-nums hover:underline touch:py-1.5" onClick={() => player.go(l.from + 1)}>
              {clockOf(l.from)}
            </button>
            <LineField key={shown} text={l.says[at] ?? ""} label={`Line at ${clockOf(l.from)}`} onDone={(text) => void onChange({ do: "line", line: l.line, language: shown, text })} />
          </li>
        ))}
      </ul>
    </section>
  );
}

export function WordsPanel(p: Panel) {
  const { v, state, onChange } = p;
  const speaking = v.files.filter((f) => f.sound && f.kind === "video");
  const written = speaking.filter((f) => f.spoken);
  const s = v.cut.subtitles;
  const { data: m } = useMedia();
  const known = m?.models.find((x) => x.makes === "words")?.languages ?? [];
  const others = useMemo(() => languages(known.filter((l) => !v.languages.includes(l))), [known.join(), v.languages.join()]);
  if (!speaking.length) return <Empty icon={Captions} title="Nobody speaks in this film">As soon as a video with sound is in it, what is said can be written down here.</Empty>;
  if (!written.length)
    return (
      <div className="flex flex-col gap-3">
        <p className="text-sm text-soft">Once the words are written down, you can add subtitles in many languages, take out the ums, and the AI knows what is said and when.</p>
        <WriteDown v={v} state={state} files={speaking} />
      </div>
    );
  const show = (language: string, on: boolean) => void onChange({ do: "subtitles", languages: on ? [...s.show, language] : s.show.filter((l) => l !== language) });
  const missing = speaking.filter((f) => !f.spoken);
  return (
    <div className="flex flex-col gap-5">
      <section aria-label="Subtitles" className="flex flex-col gap-3">
        <h3 className="text-sm">Subtitles</h3>
        <div className="flex flex-wrap gap-x-5 gap-y-2">
          {v.languages.map((l) => (
            <Switch key={l} on={s.show.includes(l)} onChange={(on) => show(l, on)} label={languageName(l)} />
          ))}
        </div>
        <Field label="Another language" note="A model translates the lines, in the same way as this chat is answered.">
          {(id) => <Select id={id} className="w-60!" value="" options={[["", "Choose one"], ...others]} disabled={v.work.some((w) => w.do === "translate")} onPick={(language) => language && void attempt(() => begin(v.film.id, { do: "translate", language }))} />}
        </Field>
        {s.show.length > 0 && <Looks value={s} onChange={(w) => void onChange({ do: "subtitles", ...w })} />}
      </section>
      {missing.length > 0 && (
        <section className="flex flex-col gap-2">
          <Hint>{`What is said in ${missing.map((f) => f.name).join(", ")} is not written down yet.`}</Hint>
          <WriteDown v={v} state={state} files={missing} />
        </section>
      )}
      <LineList {...p} />
      <Fold title="Write it all down once more" note="In case it was the wrong language">
        <WriteDown v={v} state={state} files={written} />
      </Fold>
    </div>
  );
}

// Titles -----------------------------------------------------------------------------------------

function TitleText({ text, onDone }: { text: string; onDone: (text: string) => void }) {
  const [now, setNow] = useState(text);
  useEffect(() => setNow(text), [text]);
  return <Field label="Its words">{(id) => <TextArea id={id} rows={1} value={now} onChange={(e) => setNow(e.target.value)} onBlur={() => now.trim() && now !== text && onDone(now)} />}</Field>;
}

export function Titles({ v, player, picked, onPick, onChange }: Panel) {
  const title = v.cut.titles.find((t) => t.id === picked);
  const [text, setText] = useState("");
  const add = async () => {
    const at = Math.min(player.time.get(), Math.max(0, v.long - 500));
    await onChange({ do: "title", text: text.trim(), from: seconds(at), to: seconds(Math.min(v.long, at + 3000)) });
    setText("");
  };
  return (
    <div className="flex flex-col gap-5">
      {title && (
        <section aria-label="The chosen title" className="flex flex-col gap-3">
          <div className="flex items-center gap-2">
            <h3 className="min-w-0 flex-1 truncate text-sm">This title</h3>
            <Button small icon={Trash2} onClick={() => void onChange({ do: "remove", id: title.id }).then(() => onPick(null))}>
              Take it out
            </Button>
          </div>
          <TitleText text={title.text} onDone={(text) => void onChange({ do: "title", id: title.id, text })} />
          <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-3">
            <Moment label="Comes at" value={title.from} onDone={(from) => onChange({ do: "trim", id: title.id, from })} />
            <Moment label="Goes at" value={title.to} onDone={(to) => onChange({ do: "trim", id: title.id, to })} />
          </div>
          <Looks value={title} onChange={(w: Partial<FilmStyle>) => void onChange({ do: "title", id: title.id, ...w })} />
        </section>
      )}
      <section aria-label="A new title" className="flex flex-col gap-2">
        <h3 className="text-sm">{title ? "Another title" : "A title"}</h3>
        <div className="flex gap-2">
          <Input aria-label="Words of the new title" placeholder="What is to stand there" value={text} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => e.key === "Enter" && text.trim() && void add()} />
          <Button icon={Type} disabled={!text.trim() || !v.long} onClick={() => void add()}>
            Put it here
          </Button>
        </div>
        <Hint>It comes where the red line stands, for three seconds. Then you can pull it to another place.</Hint>
      </section>
      <List all={v.cut.titles.map((t) => ({ id: t.id, name: t.text, note: `${clockOf(t.from)} to ${clockOf(t.to)}`, from: t.from }))} picked={picked} onPick={(id, at) => (onPick(id), player.go(at))} />
    </div>
  );
}

function List({ all, picked, onPick }: { all: { id: string; name: string; note: string; from: number }[]; picked: string | null; onPick: (id: string, at: number) => void }) {
  if (!all.length) return null;
  return (
    <ul className="flex flex-col gap-1">
      {all.map((one) => (
        <li key={one.id}>
          <button type="button" aria-pressed={one.id === picked} onClick={() => onPick(one.id, one.from)} className={cx("flex w-full items-center gap-3 rounded-lg border px-3 py-1.5 text-left text-sm", one.id === picked ? "border-accent bg-tint" : "border-line hover:bg-sunken")}>
            <span className="min-w-0 flex-1 truncate">{one.name}</span>
            <span className="shrink-0 text-[0.8125rem] text-faint tabular-nums">{one.note}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

// Sounds -----------------------------------------------------------------------------------------

export function Sounds({ v, player, picked, onPick, onChange, onAdd }: Panel) {
  const sound = v.cut.sounds.find((s) => s.id === picked);
  const name = (letter: string) => v.files.find((f) => f.letter === letter)?.name ?? letter;
  const others = v.files.filter((f) => f.kind === "sound");
  return (
    <div className="flex flex-col gap-5">
      {sound && (
        <section aria-label="The chosen sound" className="flex flex-col gap-3">
          <div className="flex items-center gap-2">
            <h3 className="min-w-0 flex-1 truncate text-sm">{name(sound.file)}</h3>
            <Button small icon={Trash2} onClick={() => void onChange({ do: "remove", id: sound.id }).then(() => onPick(null))}>
              Take it out
            </Button>
          </div>
          <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-3">
            <Slider label="Loudness" value={sound.volume} most={200} step={5} onDone={(percent) => void onChange({ do: "volume", id: sound.id, percent })} />
            <Slider label="Becomes quiet at its end" value={sound.fade / 1000} most={10} step={0.5} unit="s" onDone={(fade) => void onChange({ do: "sound", id: sound.id, fade })} />
            <Moment label="Begins in the film at" value={sound.at} onDone={(at) => onChange({ do: "move", id: sound.id, at })} />
            <Moment label="From here in its file" value={sound.from} onDone={(from) => onChange({ do: "trim", id: sound.id, from })} />
            <Moment label="To here in its file" value={sound.from + soundLong(sound, v.files, v.long)} onDone={(to) => onChange({ do: "trim", id: sound.id, to })} />
          </div>
        </section>
      )}
      <section aria-label="Music and sounds" className="flex flex-col items-start gap-2">
        <h3 className="text-sm">Music and sounds</h3>
        <PickFiles icon={Music} label="Add music or a sound" onPick={onAdd} />
        <Hint>{`Music comes in quietly when somebody speaks in the film. You can make some yourself on the page Media.`}</Hint>
        {others.map((f) => (
          <Button key={f.letter} small icon={Plus} onClick={() => void onChange({ do: "sound", file: f.letter, at: seconds(Math.min(player.time.get(), Math.max(0, v.long - 200))) })}>
            {`${f.name} once more, from here`}
          </Button>
        ))}
      </section>
      <List all={v.cut.sounds.map((s) => ({ id: s.id, name: name(s.file), note: `from ${clockOf(s.at)}, ${s.volume} %`, from: s.at }))} picked={picked} onPick={(id, at) => (onPick(id), player.go(at))} />
    </div>
  );
}

// Files ------------------------------------------------------------------------------------------

const SIGNS = { video: Clapperboard, picture: Picture, sound: Music };
export function Files({ v, player, onChange, onAdd }: Panel) {
  return (
    <div className="flex flex-col gap-4">
      <ul className="flex flex-col gap-2">
        {v.files.map((f) => {
          const Sign = SIGNS[f.kind];
          const seen = f.scenes.filter((s) => s.seen).length;
          return (
            <li key={f.letter} className="flex flex-wrap items-center gap-x-3 gap-y-1.5 rounded-lg border border-line px-3 py-2">
              <Sign size={16} aria-hidden className="shrink-0 text-faint" />
              <div className="min-w-40 flex-1">
                <div className="flex items-center gap-2 text-sm">
                  <span className="truncate" data-tip={f.path}>{f.name}</span>
                  {f.missing && <Badge tone="bad">Not there any more</Badge>}
                </div>
                <div className="text-[0.8125rem] text-faint">
                  {[f.long ? clockOf(f.long) : "", f.kind !== "sound" ? `${f.width} × ${f.height}` : "", f.spoken ? `words in ${languageName(f.spoken.language)}` : "", seen ? "scenes looked at" : ""].filter(Boolean).join(" · ")}
                </div>
                {f.missing && <div className="text-[0.8125rem] text-bad">{`Put it back to ${f.path}, or the finished video cannot be made.`}</div>}
              </div>
              {f.kind === "video" && f.ready && !seen && (
                <Button small tip="Then the AI knows what can be seen, and what should stay in view" disabled={v.work.some((w) => w.do === "look")} onClick={() => attempt(() => begin(v.film.id, { do: "look", file: f.letter }))}>
                  Look at its scenes
                </Button>
              )}
              <IconButton small icon={Plus} label={f.kind === "sound" ? "Put it under the film, from here" : "Put it in here once more"} onClick={() => void onChange({ do: f.kind === "sound" ? "sound" : "add", file: f.letter, at: seconds(player.time.get()) })} />
            </li>
          );
        })}
      </ul>
      <PickFiles icon={FilePlus2} label="Add videos, pictures or sounds" onPick={onAdd} />
      <Hint>Your files stay where they are and are never changed.</Hint>
    </div>
  );
}

// Shape ------------------------------------------------------------------------------------------

const SHAPES: Record<string, string> = { wide: "Wide (16:9)", tall: "Tall, for telephones (9:16)", square: "Square (1:1)", portrait: "Portrait (4:5)" };
export function Shape({ v, onChange }: Panel) {
  const now = v.shapes.find((s) => s.width === v.cut.width && s.height === v.cut.height)?.name ?? "";
  return (
    <div className="flex flex-col gap-4">
      <div className="grid grid-cols-[repeat(auto-fill,minmax(12rem,1fr))] gap-2.5">
        {v.shapes.map((s) => (
          <button key={s.name} type="button" aria-pressed={now === s.name} onClick={() => now !== s.name && void onChange({ do: "shape", shape: s.name })} className={cx("flex items-center gap-3 rounded-xl border p-3 text-left text-sm", now === s.name ? "border-accent bg-tint" : "border-line hover:bg-sunken")}>
            <span aria-hidden className="grid size-9 shrink-0 place-items-center">
              <span className="block rounded-[3px] border-2 border-current text-soft" style={{ aspectRatio: `${s.width} / ${s.height}`, [s.width >= s.height ? "width" : "height"]: "100%" }} />
            </span>
            {SHAPES[s.name] ?? s.name}
          </button>
        ))}
      </div>
      {!now && <Hint>{`As the first video was: ${v.cut.width} × ${v.cut.height}.`}</Hint>}
      <Field label="Pictures a second" note="As many as your camera made is right.">
        {(id) => <Select id={id} className="w-28!" value={String(v.cut.fps)} options={v.rates.map((r) => [String(r), String(r)])} onPick={(fps) => void onChange({ do: "shape", fps: Number(fps) })} />}
      </Field>
    </div>
  );
}
