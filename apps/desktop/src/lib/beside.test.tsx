// What the window shows of the page beside the chat, and of what the user points at on it.

import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Instead } from "../pages/chat/live";
import { Files } from "../pages/chat/turn";
import { Problem } from "./api";
import { POINTED } from "./pane";
import type { LiveState, Part } from "./types";

type Shown = NonNullable<LiveState["shown"]>;
const shown = (more: Partial<Shown> = {}): Shown => ({ url: "http://localhost:3000/", title: "Shop", loading: false, size: { width: 800, height: 600 }, asks: null, leads: null, trouble: null, waits: false, note: null, lost: false, back: false, forward: false, ...more });
const live = (more: Partial<LiveState> = {}): LiveState => ({ id: "l1", page: "own", shown: shown(), file: null, local: true, agents: [], places: [], starting: false, trouble: null, ...more });
const instead = (now: LiveState | null, more: { problem?: Problem; elsewhere?: boolean; project?: boolean } = {}) => renderToStaticMarkup(<Instead now={now} problem={null} elsewhere={false} project again={() => {}} load={() => {}} {...more} />);

test("nothing stands in the way of a page that is there", () => {
  expect(instead(live())).toBe("");
  expect(instead(live({ shown: shown({ loading: true }) })), "the old page stays until the next one is there").toBe("");
  expect(instead(live({ starting: true }))).toBe("");
});

test("whoever sees no page reads why, and what to do", () => {
  expect(instead(null)).toContain("Opening the page");
  expect(instead(live({ shown: null, starting: true }))).toContain("Opening the page");
  expect(instead(live({ shown: null }))).toContain("As soon as an agent starts your app");
  expect(instead(live({ shown: null }), { project: false })).toContain("Choose a project below the message");
  expect(instead(live({ shown: null, trouble: "There is no Chrome or Edge on this computer." }))).toMatch(/no Chrome or Edge.*Try again/);
  expect(instead(live({ shown: shown({ lost: true }) }))).toMatch(/broke down.*Load it again/);
  expect(instead(null, { problem: new Problem("not_found", "This chat is gone.") })).toContain("This chat is gone.");
});

test("only a page that can come by itself is promised", () => {
  const nobody = shown({ trouble: "Nothing answers at localhost:3000. The program behind it may not be running.", waits: true });
  expect(instead(live({ shown: nobody }))).toMatch(/Nothing answers at localhost:3000.*You see it here as soon as it answers.*Try again/);
  expect(instead(live({ shown: { ...nobody, waits: false } }))).not.toContain("as soon as it answers");
  const agents = instead(live({ shown: nobody, page: "p2" }));
  expect(agents, "the page of an agent is not the user's to load").not.toContain("Try again");
});

test("a page that is open in another window can be brought back", () => {
  expect(instead(live(), { elsewhere: true })).toMatch(/open in another window.*Show it here/);
});

test("what the user pointed at stands in the question by its name, and is no file to open", () => {
  const parts = [{ type: "text", text: "Make this green." }, { type: "file", name: 'button "Order the sampler"', mime: POINTED, data: "artifact:a1" }] as unknown as Part[];
  const drawn = renderToStaticMarkup(<Files parts={parts} />);
  expect(drawn).toContain("Order the sampler");
  expect(drawn).not.toContain("<button");
  expect(renderToStaticMarkup(<Files parts={[{ type: "file", name: "notes.txt", mime: "text/plain", data: "artifact:a2" } as unknown as Part]} />)).toContain("<button");
});
