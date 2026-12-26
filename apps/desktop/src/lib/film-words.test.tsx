import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Words } from "../pages/film/screen";
import type { FilmView } from "./types";

const style = { place: "bottom", size: "normal", colour: "#ffffff", look: "outline" } as const;
const v = {
  cut: {
    width: 1920,
    height: 1080,
    titles: [{ ...style, id: "t1", text: "On the beach", from: 1_000, to: 3_000, place: "top" }],
    subtitles: { ...style, show: ["ms", "en"] },
  },
  layout: { font: "Arial", small: 0.04, normal: 0.055, large: 0.09, second: 0.8, side: 0.06, edge: 0.05, edge_of_tall: 0.16 },
  languages: ["en", "ms"],
  lines: [
    { file: "a", line: "a1", from: 0, to: 2_000, says: ["Good morning.", "Selamat pagi."] },
    { file: "a", line: "a2", from: 2_500, to: 4_000, says: ["That is all.", ""] },
  ],
} as unknown as FilmView;
const at = (time: number) => renderToStaticMarkup(<Words v={v} time={time} />);

test("words stand in the preview as they will in the finished video", () => {
  const both = at(1_500);
  expect(both.replace(/<[^>]*>/g, "|").replace(/\|+/g, "|")).toBe("|Selamat pagi.|Good morning.|On the beach|");
  // The first language is bold, the second one smaller and not bold.
  expect([...both.matchAll(/font-weight:(\d+);font-size:([\d.]+)cqmin/g)].map((m) => [m[1], +(+m[2]).toFixed(2)])).toEqual([["700", 5.5], ["400", 4.4], ["700", 5.5]]);
  // Without a translation, the other language stands there alone, and as large as the first one.
  expect(at(3_500)).toMatch(/font-weight:700;font-size:5\.5cqmin[^>]*>That is all\.</);
  expect([at(2_200).includes("On the beach"), at(2_200).includes("morning"), at(4_000)]).toEqual([true, false, ""]);
});
