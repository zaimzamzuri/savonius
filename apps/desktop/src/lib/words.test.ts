import { expect, test } from "vitest";
import { layout } from "../pages/runs";
import { plural, size, took, until } from "./format";
import { read, tabOf } from "./route";
import type { Level } from "./types";
import { errorWord, gist, isShort, levelText, parseArgs, runWord, windowWord } from "./words";

const level = (more: Partial<Level>) => ({ bucket_id: "b", metric: "requests", label: "requests", window: "day", scope: "account", limit: 50, used: 8, held: 0, remaining: 42, resets_at: null, source: "assumed", from_provider: false, ...more }) as Level;

test("a limit is a sentence", () => {
  expect(levelText(level({}))).toBe("42 of 50 requests a day");
  expect(levelText(level({ window: "5h", label: "tokens", limit: 2_000_000, remaining: 1_500_000 }))).toBe("1.5M of 2M tokens in 5 hours");
  expect(levelText(level({ limit: null, remaining: null }))).toContain("does not say how many");
  // More was used than there is, for example by another program with the same key.
  expect(levelText(level({ remaining: -3 }))).toBe("0 of 50 requests a day");
  expect(windowWord("30s")).toBe("in 30 seconds");
  expect([isShort("minute"), isShort("10m"), isShort("5h"), isShort("day")]).toEqual([true, true, false, false]);
});

test("an address with an unknown tab shows the first one", () => {
  const tabs: [string, string][] = [["", "Overview"], ["files", "Files"]];
  expect([tabOf("files", tabs), tabOf("jobs", tabs), tabOf(undefined, tabs)]).toEqual(["files", "", ""]);
});

test("a name the window does not know is still readable", () => {
  expect(runWord("ON_HOLD" as never)[0]).toBe("on hold");
  expect(errorWord("something_new")).toBe("something new");
});

test("a tool call in one line", () => {
  expect(gist({ content: "long", path: "src/a.ts" })).toBe("src/a.ts");
  expect(gist({ command: ["npm", "test"] })).toBe("npm test");
  expect(gist({ text: "\n  one\ntwo" })).toBe("one");
  expect(gist({ a: 2, b: 3 })).toBe("a: 2, b: 3");
  expect(gist({ city: "Ipoh" })).toBe("Ipoh");
  expect(gist({ options: { deep: 1 } })).toBe("");
  expect(gist(null)).toBe("");
  expect([parseArgs('{"a":1}'), parseArgs('{"a":'), parseArgs("[1]"), parseArgs("")]).toEqual([{ a: 1 }, null, null, {}]);
});

test("numbers and times", () => {
  expect([size(900), size(1536), size(5 * 1024 ** 3)]).toEqual(["900 B", "1.5 KB", "5 GB"]);
  expect([took(80), took(2_340), took(65_000), took(7_260_000)]).toEqual(["80 ms", "2.3 s", "1 min 5 s", "2 h 1 min"]);
  expect([plural(1, "token"), plural(1200, "token"), plural(2, "reply", "replies")]).toEqual(["1 token", "1,200 tokens", "2 replies"]);
  expect([until(Date.now() - 5), until(Date.now() + 90_000)]).toEqual(["now", "in 2 min"]);
});

test("an address typed by hand does not stop the window", () => {
  location.pathname = "/models/%";
  expect(read().parts).toEqual(["models", "%"]);
  location.pathname = "/projects/a%20b";
  expect(read().parts).toEqual(["projects", "a b"]);
});

test("tasks stand behind what they wait for", () => {
  const at = (id: string, ...on: string[]) => ({ id, depends_on: on.map((d) => [d, true] as [string, boolean]) });
  const [a, b, c, d] = layout([at("a"), at("b", "a"), at("c", "a"), at("d", "b", "c")]);
  expect(a.x).toBe(0);
  expect([b.x === c.x, b.x > a.x, c.y > b.y, d.x > c.x]).toEqual([true, true, true, true]);
  // Two that wait for each other cannot be drawn in order, but they are drawn.
  expect(layout([at("a", "b"), at("b", "a")])).toHaveLength(2);
});
