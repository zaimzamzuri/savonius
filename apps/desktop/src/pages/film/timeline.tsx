// The film from its beginning to its end: clips with their pictures and their sound, titles, music and subtitles. Everything on
// it can be pulled with the mouse, and the fields below do the same with the keys.

import { Music, Type } from "lucide-react";
import { type PointerEvent as Pointer, type ReactNode, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { type Wish, clipAt, clockOf, longOf, pulled, rowsOf, seconds, soundLong, startsOf, stepOf } from "../../lib/film";
import type { FilmCut, FilmFile, FilmView } from "../../lib/types";
import { cx } from "../../ui";
import { type Player, copyOf } from "./player";

const [RULER, HIGH, ROW, LINES] = [20, 56, 26, 22];
/** Room beside the film, so that its borders can be reached. */
const SIDE = 12;
/** So far the mouse has to go before it pulls something and does not only click. */
const PULLS = 4;
/** Points for a millisecond, at most. */
const CLOSEST = 0.3;

/** The small pictures and the wave of each file, read once. */
function useStrips(v: FilmView, changed: () => void) {
  const all = useRef(new Map<string, { strip: HTMLImageElement | null; wave: Uint8Array | null }>());
  const ready = v.files.filter((f) => f.ready).map((f) => f.letter).join();
  useEffect(() => {
    const there = new Set(ready.split(","));
    for (const letter of all.current.keys()) if (!there.has(letter)) all.current.delete(letter);
    for (const f of v.files) {
      if (!f.ready || all.current.has(f.letter)) continue;
      const one: { strip: HTMLImageElement | null; wave: Uint8Array | null } = { strip: null, wave: null };
      all.current.set(f.letter, one);
      const at = `/play/${v.play}`;
      if (f.kind !== "sound") {
        const strip = new Image();
        strip.onload = () => {
          one.strip = strip;
          changed();
        };
        strip.src = f.kind === "picture" ? copyOf(at, f) : `${at}/${f.letter}/strip.jpg`;
      }
      if (f.sound)
        void fetch(`${at}/${f.letter}/wave`)
          .then((r) => (r.ok ? r.arrayBuffer() : null))
          .then(
            (bytes) => {
              one.wave = bytes && new Uint8Array(bytes);
              changed();
            },
            () => {},
          );
    }
  }, [ready, v.play]);
  return all.current;
}

/** Paints the clips as far as they are in sight. */
function paint(canvas: HTMLCanvasElement, cut: FilmCut, v: FilmView, strips: ReturnType<typeof useStrips>, scale: number, left: number, width: number) {
  const ratio = devicePixelRatio || 1;
  const [w, h] = [Math.round(width * ratio), Math.round(HIGH * ratio)];
  if (canvas.width !== w || canvas.height !== h) [canvas.width, canvas.height] = [w, h];
  const g = canvas.getContext("2d")!;
  g.setTransform(ratio, 0, 0, ratio, 0, 0);
  g.clearRect(0, 0, width, HIGH);
  const starts = startsOf(cut.clips);
  cut.clips.forEach((c, n) => {
    const x = SIDE + starts[n] * scale - left;
    const long = longOf(c) * scale;
    if (x + long < 0 || x > width) return;
    const file = v.files.find((f) => f.letter === c.file);
    const has = strips.get(c.file);
    g.save();
    g.beginPath();
    g.roundRect(x, 0, Math.max(1, long - 1), HIGH, 5);
    g.clip();
    g.fillStyle = "#26312e";
    g.fillRect(x, 0, long, HIGH);
    if (has?.strip && file) {
      const stills = file.kind === "picture" ? 1 : file.stills;
      const one = has.strip.naturalWidth / stills;
      const wide = (one / has.strip.naturalHeight) * HIGH;
      for (let at = Math.max(0, Math.floor(-x / wide)); at * wide < long && x + at * wide < width; at++) {
        const time = c.from + ((at + 0.5) * wide) / scale;
        const still = Math.max(0, Math.min(stills - 1, Math.floor((time / Math.max(1, file.long)) * stills)));
        g.drawImage(has.strip, still * one, 0, one, has.strip.naturalHeight, x + at * wide, 0, wide, HIGH);
      }
    }
    if (has?.wave && c.volume > 0) {
      const base = HIGH - 2;
      g.fillStyle = "rgb(0 0 0 / 0.45)";
      g.fillRect(x, HIGH - 20, long, 20);
      g.fillStyle = "rgb(255 255 255 / 0.85)";
      const loud = Math.min(1, c.volume / 100);
      for (let at = Math.max(0, Math.floor(-x / 3)); at * 3 < long && x + at * 3 < width; at++) {
        // The loudest value below each line, so that a short sound is seen from far away too.
        const [a, b] = [at, at + 1].map((k) => Math.floor((c.from + (k * 3) / scale) / v.point));
        let most = 0;
        for (let k = a; k <= Math.max(a, b - 1); k++) most = Math.max(most, has.wave[k] ?? 0);
        const high = Math.max(1, (most / 100) * 17 * loud);
        g.fillRect(x + at * 3, base - high, 2, high);
      }
    }
    g.restore();
  });
}

function Head({ player, scale, high }: { player: Player; scale: number; high: number }) {
  const time = player.time.use();
  return (
    <span aria-hidden className="pointer-events-none absolute top-0 z-10 w-0.5 -translate-x-px bg-bad" style={{ left: SIDE + time * scale, height: high }}>
      <span className="absolute -top-px -left-[4px] size-2.5 rounded-full bg-bad" />
    </span>
  );
}

interface Pull {
  id: string;
  what: "move" | "from" | "to";
  /** Milliseconds. */
  by: number;
}

/** A bar for a title or a sound. */
function Bar({ id, label, from, to, row, top, scale, on, pull, handlers, children }: { id: string; label: string; from: number; to: number; row: number; top: number; scale: number; on: boolean; pull: Pull | null; handlers: (id: string, what: Pull["what"]) => object; children: ReactNode }) {
  const by = pull?.id === id ? pull.by : 0;
  const [a, b] = [from + (pull?.what === "to" ? 0 : by), to + (pull?.what === "from" ? 0 : by)];
  return (
    <div
      className={cx("absolute flex cursor-grab items-center overflow-hidden rounded-md border text-[0.75rem] select-none", on ? "z-[1] border-accent bg-tint text-text ring-1 ring-accent" : "border-line bg-sunken text-soft hover:border-strong")}
      style={{ left: SIDE + a * scale, width: Math.max(6, (b - a) * scale - 1), top: top + row * ROW, height: ROW - 4 }}
      {...handlers(id, "move")}
    >
      <button type="button" tabIndex={-1} aria-label={label} className="flex min-w-0 flex-1 cursor-grab items-center gap-1 px-2 text-left">
        {children}
      </button>
      {on && (["from", "to"] as const).map((edge) => <span key={edge} aria-hidden className={cx("absolute inset-y-0 w-2 cursor-ew-resize touch-none bg-accent", edge === "from" ? "left-0" : "right-0")} {...handlers(id, edge)} />)}
    </div>
  );
}

export function Timeline({ v, player, picked, onPick, zoom, onZoom, onChange }: { v: FilmView; player: Player; picked: string | null; onPick: (id: string | null) => void; zoom: number; onZoom: (n: number) => void; onChange: (...w: Wish[]) => Promise<unknown> }) {
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [seen, setSeen] = useState({ left: 0, width: 0 });
  const [pull, setPull] = useState<Pull | null>(null);
  const [turn, setTurn] = useState(0);
  const strips = useStrips(v, useCallback(() => setTurn((n) => n + 1), []));
  const begun = useRef({ x: 0, at: 0, pulls: false });

  // While a border is pulled the film already looks as it will be. Afterwards the engine says how it is.
  const edge = pull && pull.what !== "move" && v.cut.clips.some((c) => c.id === pull.id) ? pull : null;
  const cut = useMemo(() => (edge ? pulled(v.cut, edge.id, edge.what as "from" | "to", edge.by, v.files) : v.cut), [v.cut, v.files, edge]);
  const starts = useMemo(() => startsOf(cut.clips), [cut]);
  const long = starts.length ? starts[starts.length - 1] + longOf(cut.clips[cut.clips.length - 1]) : 0;
  const fit = Math.max(0, seen.width - 2 * SIDE) / Math.max(long, 1_000);
  // Pulling at a border must not change how large everything is.
  const kept = useRef(fit);
  if (!edge) kept.current = fit;
  const scale = Math.min(Math.max(CLOSEST, kept.current), kept.current * zoom);
  const wide = Math.max(seen.width, long * scale + 2 * SIDE);

  useLayoutEffect(() => {
    const b = box.current!;
    const look = () => setSeen({ left: b.scrollLeft, width: b.clientWidth });
    look();
    const watch = new ResizeObserver(look);
    watch.observe(b);
    b.addEventListener("scroll", look, { passive: true });
    return () => {
      watch.disconnect();
      b.removeEventListener("scroll", look);
    };
  }, []);
  useLayoutEffect(() => {
    if (canvas.current && seen.width) paint(canvas.current, cut, v, strips, scale, seen.left, seen.width);
  }, [cut, v.files, scale, seen, turn]);

  // The head stays where it is on the screen when somebody looks closer.
  const last = useRef(scale);
  useLayoutEffect(() => {
    const b = box.current!;
    const at = player.time.get();
    if (last.current !== scale && !edge) b.scrollLeft += at * (scale - last.current);
    last.current = scale;
  }, [scale]);
  // While it plays the head stays in sight.
  const playing = player.playing.use();
  useEffect(() => {
    if (!playing) return;
    const follow = window.setInterval(() => {
      const b = box.current;
      if (!b) return;
      const x = SIDE + player.time.get() * scale;
      if (x < b.scrollLeft || x > b.scrollLeft + b.clientWidth - 24) b.scrollLeft = x - b.clientWidth * 0.1;
    }, 200);
    return () => clearInterval(follow);
  }, [playing, scale, player]);
  useEffect(() => {
    const b = box.current!;
    const wheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      onZoom(zoom * (e.deltaY < 0 ? 1.25 : 0.8));
    };
    b.addEventListener("wheel", wheel, { passive: false });
    return () => b.removeEventListener("wheel", wheel);
  }, [zoom, onZoom]);

  const timeAt = (x: number) => (x - box.current!.getBoundingClientRect().left + box.current!.scrollLeft - SIDE) / scale;
  const scrub = {
    onPointerDown: (e: Pointer<HTMLElement>) => {
      if (e.button) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      player.pause();
      player.go(timeAt(e.clientX));
    },
    onPointerMove: (e: Pointer<HTMLElement>) => e.currentTarget.hasPointerCapture(e.pointerId) && player.go(timeAt(e.clientX)),
  };

  /** Where a clip would go that is dropped here: the border that is nearest, and none that changes nothing. */
  const target = (id: string, time: number): number | null => {
    const n = v.cut.clips.findIndex((c) => c.id === id);
    const all = [...startsOf(v.cut.clips), v.long];
    const at = all.reduce((best, _, k) => (Math.abs(all[k] - time) < Math.abs(all[best] - time) ? k : best), 0);
    return at === n || at === n + 1 ? null : all[at];
  };
  const drop = async (p: Pull, at: number) => {
    const { id, what, by } = p;
    const clip = v.cut.clips.find((c) => c.id === id);
    const title = v.cut.titles.find((t) => t.id === id);
    const sound = v.cut.sounds.find((s) => s.id === id);
    if (clip && what === "move") {
      const to = target(id, at);
      if (to !== null) await onChange({ do: "move", id, at: seconds(to) });
    } else if (clip) {
      const now = pulled(v.cut, id, what as "from" | "to", by, v.files).clips.find((c) => c.id === id)!;
      await onChange({ do: "trim", id, [what]: seconds(now[what as "from" | "to"]) });
    } else if (title) {
      const least = 200;
      const [from, to] = [title.from + (what === "to" ? 0 : by), title.to + (what === "from" ? 0 : by)];
      if (what === "move") await onChange({ do: "move", id, at: seconds(Math.max(0, from)) });
      else if (what === "from") await onChange({ do: "trim", id, from: seconds(Math.max(0, Math.min(from, title.to - least))) });
      else await onChange({ do: "trim", id, to: seconds(Math.max(title.from + least, to)) });
    } else if (sound) {
      const heard = soundLong(sound, v.files, v.long);
      if (what === "move") await onChange({ do: "move", id, at: seconds(Math.max(0, sound.at + by)) });
      else if (what === "to") await onChange({ do: "trim", id, to: seconds(sound.from + Math.max(200, heard + by)) });
      else {
        // The music does not shift: it only begins earlier or later.
        const cutOff = Math.max(-Math.min(sound.from, sound.at), Math.min(by, heard - 200));
        await onChange({ do: "sound", id, at: seconds(sound.at + cutOff), from: seconds(sound.from + cutOff) });
      }
    }
  };
  const [aim, setAim] = useState<number | null>(null);
  const handlers = (id: string, what: Pull["what"]) => ({
    onPointerDown: (e: Pointer<HTMLElement>) => {
      if (e.button) return;
      e.stopPropagation();
      e.currentTarget.setPointerCapture(e.pointerId);
      begun.current = { x: e.clientX, at: e.pointerId, pulls: false };
      onPick(id);
    },
    onPointerMove: (e: Pointer<HTMLElement>) => {
      if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
      const x = e.clientX - begun.current.x;
      if (!begun.current.pulls && Math.abs(x) < PULLS) return;
      begun.current.pulls = true;
      setPull({ id, what, by: x / scale });
      if (what === "move" && v.cut.clips.some((c) => c.id === id)) setAim(target(id, timeAt(e.clientX)));
    },
    onPointerUp: (e: Pointer<HTMLElement>) => {
      if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
      setAim(null);
      if (!begun.current.pulls) {
        // A click also puts the head there, so that one sees what was clicked.
        if (what === "move") {
          player.pause();
          player.go(timeAt(e.clientX));
        }
        return setPull(null);
      }
      const done = { id, what, by: (e.clientX - begun.current.x) / scale };
      setPull(done);
      void drop(done, timeAt(e.clientX)).finally(() => setPull(null));
    },
    onPointerCancel: () => {
      setPull(null);
      setAim(null);
    },
  });

  const near = (from: number, to: number) => SIDE + to * scale > seen.left - 200 && SIDE + from * scale < seen.left + seen.width + 200;
  const titles = v.cut.titles;
  const sounds = v.cut.sounds.map((s) => ({ ...s, start: s.at, end: s.at + soundLong(s, v.files, v.long) }));
  const [titleRows, soundRows] = [rowsOf(titles), rowsOf(sounds.map((s) => ({ from: s.start, to: s.end })))];
  const lines = v.cut.subtitles.show.length ? v.lines : [];
  const many = (rows: number[]) => (rows.length ? Math.max(...rows) + 1 : 0);
  const topOfClips = RULER + 4 + many(titleRows) * ROW;
  const topOfLines = topOfClips + HIGH + 4;
  const topOfSounds = topOfLines + (lines.length ? LINES : 0);
  const high = topOfSounds + many(soundRows) * ROW;
  const step = stepOf(scale);
  const first = Math.max(0, Math.floor((seen.left - SIDE) / scale / step));
  const ticks = Array.from({ length: Math.ceil(seen.width / scale / step) + 2 }, (_, n) => (first + n) * step).filter((t) => SIDE + t * scale < wide);
  const nameOf = (letter: string, files: FilmFile[]) => files.find((f) => f.letter === letter)?.name ?? letter;
  return (
    <div ref={box} role="group" aria-label="Timeline" className="relative shrink-0 overflow-x-auto overflow-y-hidden border-y border-line bg-panel" style={{ height: high + 14 }}>
      <div className="relative" style={{ width: wide, height: high }} onPointerDown={() => onPick(null)}>
        <div className="absolute inset-x-0 top-0 cursor-pointer touch-none" style={{ height: RULER }} {...scrub}>
          {ticks.map((t) => (
            <span key={t} aria-hidden className="absolute bottom-0 h-2 border-l border-strong pl-1 text-[0.7rem] leading-none text-faint tabular-nums" style={{ left: SIDE + t * scale }}>
              <span className="absolute bottom-0.5 whitespace-nowrap">{clockOf(t, step < 1_000 ? 1 : 0)}</span>
            </span>
          ))}
        </div>
        {titles.map((t, n) => near(t.from, t.to) && (
          <Bar key={t.id} id={t.id} label={`Title: ${t.text}`} from={t.from} to={t.to} row={titleRows[n]} top={RULER + 4} scale={scale} on={picked === t.id} pull={pull} handlers={handlers}>
            <Type size={12} aria-hidden className="shrink-0" />
            <span className="truncate">{t.text}</span>
          </Bar>
        ))}
        {/* Only what is in sight is painted, so a long film costs no more than a short one. */}
        <canvas ref={canvas} aria-hidden className="pointer-events-none absolute" style={{ left: seen.left, top: topOfClips, width: seen.width, height: HIGH }} />
        {cut.clips.map((c, n) => {
          const [from, to] = [starts[n], starts[n] + longOf(c)];
          if (!near(from, to)) return null;
          const on = picked === c.id;
          const goes = pull?.id === c.id && pull.what === "move";
          const file = v.files.find((f) => f.letter === c.file);
          return (
            <div
              key={c.id}
              className={cx("absolute cursor-grab rounded-[5px] select-none", on ? "z-[1] ring-2 ring-accent" : "hover:ring-1 hover:ring-strong", goes && "opacity-70")}
              style={{ left: SIDE + from * scale, width: Math.max(4, longOf(c) * scale - 1), top: topOfClips, height: HIGH, translate: goes ? `${pull.by * scale}px 0` : undefined }}
              {...handlers(c.id, "move")}
            >
              <button type="button" tabIndex={-1} aria-label={`Clip ${n + 1} of ${cut.clips.length}: ${nameOf(c.file, v.files)}, ${clockOf(c.from)} to ${clockOf(c.to)}`} aria-pressed={on} className="absolute inset-0 cursor-grab overflow-hidden rounded-[5px]">
                {longOf(c) * scale > 70 && <span className="absolute top-1 left-1 max-w-[calc(100%-0.5rem)] truncate rounded bg-[rgb(0_0_0/0.6)] px-1 text-[0.7rem] text-white">{nameOf(c.file, v.files)}</span>}
                {file && !file.ready && <span className="absolute inset-0 grid place-items-center text-[0.75rem] text-white">{longOf(c) * scale > 90 && <span className="rounded bg-[rgb(0_0_0/0.75)] px-1.5">Getting it ready</span>}</span>}
              </button>
              {on && (["from", "to"] as const).map((side) => <span key={side} aria-hidden className={cx("absolute inset-y-0 w-2.5 cursor-ew-resize touch-none bg-accent", side === "from" ? "left-0 rounded-l-[5px]" : "right-0 rounded-r-[5px]")} {...handlers(c.id, side)} />)}
            </div>
          );
        })}
        {aim !== null && <span aria-hidden className="pointer-events-none absolute z-10 w-1 -translate-x-1/2 rounded-full bg-accent" style={{ left: SIDE + aim * scale, top: topOfClips - 3, height: HIGH + 6 }} />}
        {lines.map((l) => near(l.from, l.to) && (
          <span key={`${l.line} ${l.from}`} className="absolute overflow-hidden rounded border border-line bg-bg px-1 text-[0.7rem] leading-[1.1rem] text-ellipsis whitespace-nowrap text-soft" style={{ left: SIDE + l.from * scale, width: Math.max(3, (l.to - l.from) * scale - 1), top: topOfLines, height: LINES - 4 }}>
            {(l.to - l.from) * scale > 30 && l.says.find(Boolean)}
          </span>
        ))}
        {sounds.map((s, n) => near(s.start, s.end) && (
          <Bar key={s.id} id={s.id} label={`Sound: ${nameOf(s.file, v.files)}`} from={s.start} to={s.end} row={soundRows[n]} top={topOfSounds} scale={scale} on={picked === s.id} pull={pull} handlers={handlers}>
            <Music size={12} aria-hidden className="shrink-0" />
            <span className="truncate">{nameOf(s.file, v.files)}</span>
          </Bar>
        ))}
        <Head player={player} scale={scale} high={high} />
      </div>
    </div>
  );
}

/** The clip that is seen now. */
export const clipNow = (v: FilmView, time: number) => v.cut.clips[clipAt(v.cut.clips, time)];
