import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Composer } from "../pages/chat/composer";
import { drafts } from "./drafts";
import type { Artifact, Settings } from "./types";

const file = (id: string, more: Partial<Artifact> = {}) => ({ id, name: `${id}.txt`, mime: "text/plain", size: 3, ...more }) as unknown as Artifact;
/** The message box of a chat, as it looks when that chat is opened. */
const box = (place: string) => renderToStaticMarkup(<Composer place={place} busy={false} look={{ send_with: "enter" } as Settings["look"]} hint="" onSend={async () => true} onStop={() => {}} children={null} />);

test("an idea to begin with is in the message once, and gone when it was sent", () => {
  drafts.write("new", "What is");
  drafts.begin("new", "Explain how a wind turbine works.");
  expect(box("new")).toContain("Explain how a wind turbine works.");
  drafts.sent("new");
  // The chat that began with it, and the next new one.
  for (const place of ["c1", "new"]) expect(box(place), place).not.toContain("wind turbine");
});

test("a file that took long to read is in the chat it was given to", () => {
  drafts.write("a", "With this");
  drafts.write("b", "Something else");
  drafts.add("a", file("notes"));
  expect(box("a")).toContain("notes.txt");
  expect(box("a")).toContain("With this");
  expect(box("b")).not.toContain("notes.txt");
  drafts.drop("a", "notes");
  expect(box("a")).not.toContain("notes.txt");
  expect(drafts.of("a").text).toBe("With this");
});

test("only what comes from beside the box takes the keyboard there", () => {
  const before = drafts.of("k").came;
  drafts.write("k", "a");
  drafts.add("k", file("one"));
  drafts.drop("k", "one");
  drafts.sent("k");
  expect(drafts.of("k").came).toBe(before);
  drafts.point("k", file("two"));
  expect(drafts.of("k").came).toBe(before + 1);
});
