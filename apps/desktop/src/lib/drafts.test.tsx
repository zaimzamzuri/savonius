import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Composer } from "../pages/chat/composer";
import { drafts } from "./drafts";
import type { Artifact, Settings } from "./types";
import { heard, mic } from "./voice";

const file = (id: string, more: Partial<Artifact> = {}) => ({ id, name: `${id}.txt`, mime: "text/plain", size: 3, ...more }) as unknown as Artifact;
/** The message box of a chat, as it looks when that chat is opened. */
const box = (place: string) => renderToStaticMarkup(<Composer place={place} project={null} busy={false} look={{ send_with: "enter" } as Settings["look"]} hint="Ask anything" onSend={async () => "c1"} onStop={() => {}} children={null} />);

test("an idea to begin with is in the message once, and gone when it was sent", () => {
  drafts.write("new", "What is");
  drafts.begin("new", "Explain how a wind turbine works.");
  expect(box("new")).toContain("Explain how a wind turbine works.");
  drafts.sent("new", drafts.of("new"), "c1");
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
  drafts.sent("k", drafts.of("k"), "k");
  expect(drafts.of("k").came).toBe(before);
  drafts.point("k", file("two"));
  expect(drafts.of("k").came).toBe(before + 1);
});

test("what comes in while a question is on its way is not lost", () => {
  drafts.write("new", "Make it green.");
  drafts.add("new", file("one"));
  const asked = drafts.of("new");
  drafts.write("new", "Make it green. And larger.");
  drafts.add("new", file("two"));
  // The chat has got its place, and the next words went there.
  drafts.write("c2", "Please.");
  drafts.sent("new", asked, "c2");
  expect(drafts.of("new")).toMatchObject({ text: "", files: [] });
  expect(drafts.of("c2")).toMatchObject({ text: "And larger. Please.", files: [{ id: "two" }] });
  // Whoever changes the question after they sent it has sent it all the same.
  drafts.write("c2", "one");
  const sent = drafts.of("c2");
  drafts.write("c2", "won");
  drafts.sent("c2", { ...sent, files: [] }, "c2");
  expect(drafts.of("c2").text).toBe("");
});

test("words from the microphone stand behind what was typed, before anybody has to do something", () => {
  drafts.write("v", "Make the header");
  heard.set("green");
  expect(box("v")).toContain(">Make the header green</textarea>");
  expect(drafts.of("v").text, "they may still change").toBe("Make the header");
  drafts.write("v", "");
  expect(box("v")).toMatch(/<button[^>]*aria-label="Send"/);
  expect(box("v"), "they can be sent").not.toMatch(/<button[^>]*disabled[^>]*aria-label="Send"/);
  heard.set("");
  expect(box("v")).toMatch(/<button[^>]*disabled[^>]*aria-label="Send"/);
  expect(box("v")).toContain('placeholder="Ask anything"');
  mic.set("on");
  expect(box("v")).toContain('placeholder="Speak');
  mic.set("off");
});
