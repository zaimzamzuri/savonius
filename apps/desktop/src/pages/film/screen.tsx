// The film as it is now: its picture, and the words that stand over it.

import { Clapperboard } from "lucide-react";
import { type CSSProperties, useEffect, useRef } from "react";
import type { FilmCut, FilmStyle, FilmView } from "../../lib/types";
import { cx } from "../../ui";
import type { Player } from "./player";

type Layout = FilmView["layout"];

/** Words as they will stand in the finished video, where a second language is smaller and not bold. A `cqmin` is a hundredth of the
 *  shorter side of the film. */
function wordStyle(s: FilmStyle, l: Layout, part = 1): CSSProperties {
  return {
    fontFamily: `${l.font}, sans-serif`,
    fontWeight: part < 1 ? 400 : 700,
    fontSize: `${l[s.size] * part * 100}cqmin`,
    lineHeight: 1.149,
    color: s.colour,
    ...(s.look === "box" ? { background: "rgb(16 16 16 / 0.75)", padding: "0.22em", boxDecorationBreak: "clone", WebkitBoxDecorationBreak: "clone" } : { WebkitTextStroke: "0.14em rgb(16 16 16 / 0.88)", paintOrder: "stroke fill" }),
  };
}
function boxStyle(place: FilmStyle["place"], l: Layout, cut: FilmCut): CSSProperties {
  const edge = `${(cut.height > cut.width * 1.2 ? l.edge_of_tall : l.edge) * 100}%`;
  const side = `${l.side * 100}%`;
  return { left: side, right: side, ...(place === "top" ? { top: edge } : place === "bottom" ? { bottom: edge } : { top: "50%", translate: "0 -50%" }) };
}

/** What can be read at this moment. Exported for the tests. */
export function Words({ v, time }: { v: Pick<FilmView, "cut" | "layout" | "lines" | "languages">; time: number }) {
  const s = v.cut.subtitles;
  const line = s.show.length ? v.lines.find((l) => l.from <= time && time < l.to) : undefined;
  const says = s.show.map((language) => line?.says[v.languages.indexOf(language)]?.trim() ?? "");
  const titles = v.cut.titles.filter((t) => t.from <= time && time < t.to);
  return (
    <>
      {says.some(Boolean) && (
        <div className="absolute text-center text-balance whitespace-pre-line" style={boxStyle(s.place, v.layout, v.cut)}>
          {says.map((text, n) => text && <div key={n}><span style={wordStyle(s, v.layout, says.slice(0, n).some(Boolean) ? v.layout.second : 1)}>{text}</span></div>)}
        </div>
      )}
      {titles.map((t) => (
        <div key={t.id} className="absolute text-center text-balance whitespace-pre-line" style={boxStyle(t.place, v.layout, v.cut)}>
          <span style={wordStyle(t, v.layout)}>{t.text}</span>
        </div>
      ))}
    </>
  );
}
function WordsNow({ v, player }: { v: FilmView; player: Player }) {
  return <Words v={v} time={player.time.use()} />;
}

export function Screen({ v, player }: { v: FilmView; player: Player }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const problem = player.problem.use();
  useEffect(() => {
    player.onto(canvas.current);
    return () => player.onto(null);
  }, [player]);
  const { width, height } = v.cut;
  const empty = !v.cut.clips.length;
  return (
    <div className="grid min-h-0 flex-1 place-items-center overflow-hidden bg-[#0b0f0e] p-3" style={{ containerType: "size" }}>
      <div
        className="relative overflow-hidden rounded-sm bg-[#1a211f]"
        style={{ aspectRatio: `${width} / ${height}`, width: `min(100cqw, calc(100cqh * ${width} / ${height}))`, containerType: "size" }}
      >
        <canvas ref={canvas} role="img" aria-label="The film" className="absolute inset-0 size-full cursor-pointer" onClick={() => player.toggle()} />
        <div className="pointer-events-none absolute inset-0">
          <WordsNow v={v} player={player} />
        </div>
        {empty && (
          <div className="absolute inset-0 grid place-items-center text-[#a9b6b2]">
            <Clapperboard size={30} strokeWidth={1.4} aria-label="Nothing is in the film yet" />
          </div>
        )}
        {problem && <p className={cx("absolute inset-x-0 bottom-0 bg-[#0b0f0e] px-3 py-1.5 text-center text-[0.8125rem] text-[#e6ecea]")}>{problem}</p>}
      </div>
    </div>
  );
}
