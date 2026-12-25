import { expect, test } from "vitest";
import { answerOf } from "../pages/chat/turn";
import type { Stored } from "./types";

const said = (text: string, calls = 0) => ({ parts: text ? [{ type: "text", text }] : [], tool_calls: calls ? [{ id: "c", name: "x", arguments: "{}" }] : [] }) as unknown as Stored;

test("the whole answer is copied, and not the words on the way to it", () => {
  const all: [Stored[], string][] = [
    [[], ""],
    [[said("Hello.")], "Hello."],
    [[said("I look.", 1), said("", 1), said("It is blue.")], "It is blue."],
    // It was asked to go on: it said why not, it only brought its plan up to date, or it did more.
    [[said("", 1), said("It is blue."), said("Nothing is left.")], "It is blue.\n\nNothing is left."],
    [[said("", 1), said("It is blue."), said("", 1)], "It is blue."],
    [[said("One is there."), said("", 1), said("Both are there.")], "Both are there."],
  ];
  for (const [replies, answer] of all) expect(answerOf(replies)).toBe(answer);
});
