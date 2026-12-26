// The video editor beside a chat. What a model changes appears here at once, and what the user changes the model finds there.

import { ChevronFirst, CircleStop, Clapperboard, FolderOpen, History, PanelRightClose, Pause, Play, Redo2, Scissors, Trash2, Undo2, X, ZoomIn, ZoomOut } from "lucide-react";
import { type KeyboardEvent, useEffect, useMemo, useState } from "react";
import { far, patch, post } from "../../lib/api";
import { type Wish, begin, change, clockOf, doing, nextStep, seconds, stop, useFilm } from "../../lib/film";
import { moment, percent } from "../../lib/format";
import { rememberUi } from "../../lib/state";
import type { FilmView, State } from "../../lib/types";
import { Bar, Button, IconButton, Loading, Notice, Pop, Tabs, Trouble, ask, attempt, cx } from "../../ui";
import { Edge } from "../chat/live";
import { Finish } from "./finish";
import { Cutting, Files, type Panel, Shape, Sounds, Titles, WordsPanel, languageName } from "./panels";
import { Player } from "./player";
import { Screen } from "./screen";
import { Timeline } from "./timeline";

const TABS = [["cut", "Cut"], ["words", "Words"], ["titles", "Titles"], ["sounds", "Sounds"], ["files", "Files"], ["shape", "Shape"]] as [Tab, string][];
type Tab = "cut" | "words" | "titles" | "sounds" | "files" | "shape";
const PANELS: Record<Tab, (p: Panel) => React.ReactNode> = { cut: Cutting, words: WordsPanel, titles: Titles, sounds: Sounds, files: Files, shape: Shape };

function Times({ v, player }: { v: FilmView; player: Player }) {
  const time = player.time.use();
  return (
    <span className="px-1 text-[0.8125rem] text-soft tabular-nums">
      <span className="text-text">{clockOf(time)}</span> / {clockOf(v.long)}
    </span>
  );
}

/** Everything that has happened with the film. One click goes back to any of it, or forward again. */
function Steps({ v, onGo }: { v: FilmView; onGo: (n: number) => void }) {
  return (
    <Pop role="menu" align="end" label="What has happened" trigger={(p) => <IconButton {...p} small icon={History} label="What has happened, and the way back" />}>
      {(close) => (
        <div className="w-84 max-w-[calc(100vw-1rem)] p-1.5">
          {[...v.steps].reverse().map((s) => (
            <button
              key={s.n}
              type="button"
              role="menuitem"
              onClick={() => (close(), onGo(s.n))}
              className={cx("flex w-full items-start gap-2 rounded-md px-2.5 py-1.5 text-left text-sm hover:bg-sunken focus:bg-sunken focus:outline-none", s.n > v.film.step && "text-faint")}
            >
              <span aria-hidden className={cx("mt-1.5 size-2 shrink-0 rounded-full", s.n === v.film.step ? "bg-accent" : "bg-line")} />
              <span className="min-w-0 flex-1">
                <span className="line-clamp-3 wrap-anywhere">{s.what}</span>
                <span className="block text-[0.78rem] text-faint">
                  {s.who === "you" ? "You" : "The AI"}, {moment(s.at)}
                  {s.n === v.film.step && ". This is how it is now."}
                </span>
              </span>
            </button>
          ))}
        </div>
      )}
    </Pop>
  );
}

/** What is being done for it, and what went wrong. */
function Doing({ v }: { v: FilmView }) {
  const [seen, setSeen] = useState<string[]>([]);
  const problems = v.problems.filter((p) => !seen.includes(p.do + p.why));
  if (!v.work.length && !problems.length) return null;
  return (
    <div className="flex shrink-0 flex-col gap-2 border-b border-line px-4 py-2.5">
      {v.work.map((w) => (
        <div key={w.id} className="flex items-center gap-3 text-[0.8125rem]">
          <span className="min-w-0 flex-1 truncate">
            {doing(w, v.files, languageName)}
            {w.share > 0 && `: ${percent(w.share)}`}
          </span>
          <Bar done={w.share} all={1} label={doing(w, v.files, languageName)} className="w-32 shrink-0 max-sm:w-20" />
          <IconButton small icon={CircleStop} label="Stop it" onClick={() => attempt(() => stop(v.film.id, w.id))} />
        </div>
      ))}
      {problems.map((p) => (
        <Notice key={p.do + p.why} tone="bad" action={<span className="flex gap-1">{p.do !== "export" && <Button small onClick={() => attempt(() => begin(v.film.id, p))}>Try again</Button>}<IconButton small icon={X} label="Close" onClick={() => setSeen([...seen, p.do + p.why])} /></span>}>
          {doing(p, v.files, languageName)} did not work. {p.why}
        </Notice>
      ))}
    </div>
  );
}

function Made({ v }: { v: FilmView }) {
  const [closed, setClosed] = useState(v.film.made);
  if (!v.film.made || closed === v.film.made) return null;
  return (
    <div className="shrink-0 border-b border-line px-4 py-2.5">
      <Notice tone="good" action={<span className="flex gap-1">{!far && <Button small icon={FolderOpen} onClick={() => attempt(() => post("/system/open", { what: "film", id: v.film.id }))}>Show it in its folder</Button>}<IconButton small icon={X} label="Close" onClick={() => setClosed(v.film.made)} /></span>}>
        Your video is finished: {v.film.made}
      </Notice>
    </div>
  );
}

export default function Editor({ film, state, onHide }: { film: string; state: State; onHide: () => void }) {
  const { data: v, error, reload } = useFilm(film);
  const [player] = useState(() => new Player());
  const [tab, setTab] = useState<Tab>("cut");
  const [picked, setPicked] = useState<string | null>(null);
  const [zoom, setZoom] = useState(1);
  const [finishing, setFinishing] = useState(false);
  const memory = (state.ui as { film?: { width?: number | null } }).film ?? {};
  const [width, setWidth] = useState(memory.width ?? null);
  const playing = player.playing.use();

  useEffect(() => () => player.close(), [player]);
  // Only what is seen and heard. While something goes on the view is read often, and that must not disturb the player.
  const key = v && JSON.stringify([v.cut.width, v.cut.height, v.cut.clips, v.cut.sounds, v.files.map((f) => [f.letter, f.ready, f.scenes.map((s) => s.focus)]), v.play]);
  useEffect(() => {
    if (v) player.show({ cut: v.cut, files: v.files, long: v.long, at: `/play/${v.play}` });
  }, [key, player]);
  // A file whose small copy is gone, or that has changed since, is made ready once more.
  const waiting = v?.files.filter((f) => !f.ready && !f.problem && !f.missing && !v.work.some((w) => w.do === "prepare" && w.file === f.letter)).map((f) => f.letter).join() ?? "";
  useEffect(() => {
    if (!waiting) return;
    const later = window.setTimeout(() => waiting.split(",").forEach((file) => void begin(film, { do: "prepare", file }).catch(() => {})), 800);
    return () => clearTimeout(later);
  }, [waiting, film]);
  const there = useMemo(() => new Set(v ? [...v.cut.clips, ...v.cut.titles, ...v.cut.sounds].map((x) => x.id) : []), [v]);
  useEffect(() => {
    if (picked && !there.has(picked)) setPicked(null);
  }, [there, picked]);

  const pick = (id: string | null) => {
    setPicked(id);
    if (id) setTab(id.startsWith("t") ? "titles" : id.startsWith("s") ? "sounds" : "cut");
  };
  const onChange = (...w: Wish[]) =>
    attempt(async () => {
      const done = await change(film, ...w);
      await reload();
      return done.said;
    });
  const go = (to: { n: number } | { by: number }) => attempt(() => post(`/films/${film}/step`, to).then(reload));
  const onAdd = (paths: string[]) =>
    attempt(async () => {
      for (const path of paths) await post(`/films/${film}/files`, { path });
      await reload();
    });
  const rename = async () => {
    const title = await ask({ title: "Rename the video", yes: "Rename", field: "Its name", value: v?.film.title });
    if (title) await attempt(() => patch(`/films/${film}`, { title }));
  };
  if (!v)
    return (
      <aside aria-label="Video editor" className="flex min-w-80 basis-1/2 flex-col border-l border-line p-4">
        {error ? <Trouble error={error} retry={reload} /> : <Loading />}
      </aside>
    );

  const [back, forward] = [nextStep(v, false), nextStep(v, true)];
  const keys = (e: KeyboardEvent) => {
    const on = e.target as HTMLElement;
    if (on.closest("input, textarea, select, [role=menu], dialog")) return;
    const command = e.ctrlKey || e.metaKey;
    const letter = e.key.toLowerCase();
    const frame = 1000 / v.cut.fps;
    const act: (() => unknown) | undefined = command
      ? { z: () => go({ by: e.shiftKey ? 1 : -1 }), y: () => go({ by: 1 }) }[letter]
      : e.altKey
        ? undefined
        : { " ": on.closest("button") ? undefined : () => player.toggle(), k: () => player.toggle(), s: () => onChange({ do: "split", at: seconds(player.time.get()) }), delete: () => picked && onChange({ do: "remove", id: picked }), backspace: () => picked && onChange({ do: "remove", id: picked }), arrowleft: () => (player.pause(), player.go(player.time.get() - (e.shiftKey ? 1000 : frame))), arrowright: () => (player.pause(), player.go(player.time.get() + (e.shiftKey ? 1000 : frame))), home: () => player.go(0), end: () => player.go(v.long) }[letter];
    if (!act) return;
    e.preventDefault();
    void act();
  };
  const Body = PANELS[tab];
  const closer = (n: number) => setZoom(Math.min(400, Math.max(1, n)));
  return (
    // A click anywhere in it gives it the keys.
    <aside aria-label="Video editor" tabIndex={-1} style={{ flexBasis: width ?? "58%" }} className="relative flex min-w-80 flex-col border-l border-line bg-bg outline-none max-sm:absolute max-sm:inset-0 max-sm:z-20 max-sm:border-l-0" onKeyDown={keys}>
      <Edge
        label="Width of the video editor"
        onWidth={setWidth}
        onDone={(n) => {
          setWidth(n);
          void rememberUi({ film: { width: n } });
        }}
      />
      <header className="flex h-12 shrink-0 items-center gap-0.5 border-b border-line pr-2 pl-2.5">
        <button type="button" data-tip="Rename it" onClick={rename} className="flex min-w-0 items-center gap-1.5 rounded-md px-1.5 py-1 text-sm font-medium hover:bg-sunken">
          <Clapperboard size={15} aria-hidden className="shrink-0 text-accent" />
          <span className="truncate">{v.film.title}</span>
        </button>
        <span className="flex-1" />
        <IconButton small icon={Undo2} label="Undo (Ctrl+Z)" disabled={back === null} onClick={() => go({ by: -1 })} />
        <IconButton small icon={Redo2} label="Do it again (Ctrl+Y)" disabled={forward === null} onClick={() => go({ by: 1 })} />
        <Steps v={v} onGo={(n) => go({ n })} />
        <Button small kind="main" className="mx-1" disabled={!v.long || v.work.some((w) => w.do === "export")} onClick={() => setFinishing(true)}>
          Make the video
        </Button>
        <IconButton small icon={PanelRightClose} label="Hide" onClick={onHide} />
      </header>
      <div className="flex min-h-0 flex-[1.15] flex-col">
        <Screen v={v} player={player} />
      </div>
      <div className="flex h-10 shrink-0 items-center gap-0.5 px-2">
        <IconButton small icon={ChevronFirst} label="To the beginning" onClick={() => player.go(0)} />
        <IconButton small icon={playing ? Pause : Play} label={playing ? "Pause (Space)" : "Play (Space)"} disabled={!v.long} onClick={() => player.toggle()} />
        <Times v={v} player={player} />
        <span className="flex-1" />
        <IconButton small icon={Scissors} label="Part the clip here (S)" disabled={!v.long} onClick={() => void onChange({ do: "split", at: seconds(player.time.get()) })} />
        <IconButton small icon={Trash2} label="Take out what is chosen (Delete)" disabled={!picked} onClick={() => picked && void onChange({ do: "remove", id: picked })} />
        <span aria-hidden className="mx-1 h-5 border-l border-line" />
        <IconButton small icon={ZoomOut} label="See more of it" disabled={zoom <= 1} onClick={() => closer(zoom / 1.6)} />
        <IconButton small icon={ZoomIn} label="Look closer" onClick={() => closer(zoom * 1.6)} />
      </div>
      <Timeline v={v} player={player} picked={picked} onPick={pick} zoom={zoom} onZoom={closer} onChange={onChange} />
      <Doing v={v} />
      <Made key={v.film.id} v={v} />
      <div className="px-4">
        <Tabs value={tab} options={TABS} onPick={setTab} />
      </div>
      <div className="min-h-24 flex-1 overflow-y-auto px-4 py-4">
        <Body key={tab} v={v} state={state} player={player} picked={picked} onPick={pick} onChange={onChange} onAdd={onAdd} />
      </div>
      {finishing && <Finish v={v} state={state} onClose={() => setFinishing(false)} />}
    </aside>
  );
}
