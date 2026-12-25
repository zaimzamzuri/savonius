// What the window says about questions that the user takes to a chat website by hand.

import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { SiteCard, ended } from "../pages/by-hand";
import { ErrandCard, NewChat } from "../pages/chat/errand";
import { begunWith, goesAlong, isByHand, siteOf } from "./by-hand";
import type { ByHand, Errand, WebChat, Website } from "./types";

const site: Website = {
  id: "chatgpt", name: "ChatGPT", maker: "OpenAI", address: "https://chatgpt.com/", good_for: "General questions", automatic: "blocked",
  why: "Its terms forbid it.", terms: "https://openai.com/policies/terms-of-use/", training: "It can be used for training.", holds: 24000, holds_from: "A price page names it.",
};
const chat = (more: Partial<WebChat> = {}): WebChat => ({ id: "w1", website: "chatgpt", number: 1, address: "", tokens: 900, first_message_id: "m1", why: "", closed: null, created_at: 0, used_at: 0, ...more });
const about: Errand["about"] = { why: "", instructions: false, summary: false, turns: 0, beginnings: 0, left_out: 0, notes: 0, places: [], files: [], attach: [] };
const errand = (more: Partial<Errand> = {}): Errand => ({
  id: "e1", run_id: "r1", conversation_id: "c1", website: "chatgpt", text: "How tall is the tallest tree?", tokens: 9, about, created_at: 0, expires_at: 1, goes_on: null, title: "Trees", site, ...more,
});
const card = (more: Partial<Errand> = {}, inChat = true) => renderToStaticMarkup(<ErrandCard e={errand(more)} inChat={inChat} />);

test("what goes along with a question is said in words", () => {
  expect(goesAlong(errand())).toBe("Only your question.");
  const much = { ...about, instructions: true, summary: true, turns: 3, beginnings: 2, left_out: 5, notes: 1, places: ["a.ts:1-9", "b.ts:1-9"] };
  expect(goesAlong(errand({ about: much }))).toBe(
    "Your question, and with it your instructions, a summary of what was said before, how 2 older questions began, the last 3 questions with their answers, 1 note and 2 parts of your files. 5 older questions had no room.",
  );
  expect(goesAlong(errand({ about: { ...about, turns: 1 } }))).toContain("the last question with its answer");
  expect(goesAlong(errand({ about: { ...about, files: ["prices.csv", "cup.svg"] } }))).toBe("Your question, and with it the text of prices.csv and cup.svg.");
  expect(goesAlong(errand({ about: { ...about, files: ["a", "b", "c", "d"] } }))).toBe("Your question, and with it the text of 4 files.");
  expect(goesAlong(errand({ about: { ...about, turns: 1 }, goes_on: chat() })), "a chat that goes on knows the rest").toContain("what was said here in the meantime");
});

test("the text is shown whole before it is taken anywhere, together with where it goes", () => {
  const first = card();
  expect(first).toMatch(/<pre[^>]*>How tall is the tallest tree\?<\/pre>/);
  expect(first).toMatch(/href="https:\/\/chatgpt\.com\/"[^>]*>.*Copy and open ChatGPT/);
  expect(first).toContain("Begin a new chat there.");
  expect(first).toContain("The app sends nothing there. OpenAI reads what you paste. It can be used for training.");
  expect(first, "there is none that could be left").not.toContain("New chat there");
  const more = card({ goes_on: chat({ address: "https://chatgpt.com/c/1" }) });
  expect(more).toContain('href="https://chatgpt.com/c/1"');
  expect(more).toMatch(/Go on in your chat there from .*New chat there/);
  const new_one = card({ about: { ...about, why: "The last chat there is nearly full.", attach: [{ id: "f1", name: "prices.csv", mime: "text/csv" }] } });
  expect(new_one).toMatch(/The last chat there is nearly full\..*attach this file.*prices\.csv/);
  expect(card({}, false), "on the page of its own it says which chat it is from").toMatch(/href="\/chat\/c1"[^>]*>Trees/);
  expect(card()).not.toContain("Trees");
  expect(card({ site: null })).toMatch(/no longer on the list.*Stop/);
});

test("every website says why the app does not ask it by itself", () => {
  const settings = { off: [], holds: {}, full: 0.8, hours: 24 };
  const w = (more: Partial<ByHand["websites"][number]> = {}) => renderToStaticMarkup(<SiteCard w={{ ...site, route_id: "web:chatgpt", off: false, usual_holds: 24000, ways: [], chats: 0, last: null, ...more }} checked="2026-12-25" settings={settings} />);
  expect(w()).toMatch(/Not allowed.*Its terms forbid it\..*href="https:\/\/openai\.com\/policies\/terms-of-use\/"/);
  expect(w({ automatic: "unverified" })).toContain("Not confirmed, so no");
  expect(w()).toContain("None of your providers has a model of this kind for free");
  expect(w({ ways: [{ id: "a:b", name: "GPT-OSS 120B", provider: "Groq" }] })).toMatch(/href="\/chat\?model=a%3Ab"[^>]*>GPT-OSS 120B<\/a>.*at Groq/);
  expect(w()).toContain("A price page names it.");
  expect(w({ holds: 60000 })).toContain("Set by you. The usual number is 24,000.");
  expect(w({ chats: 2 })).toMatch(/2 chats there belong to your conversations\..*Forget them/);
  expect(w({ off: true })).toMatch(/<button[^>]*disabled=""[^>]*>.*Ask there/);
  expect(w()).toMatch(/<code>web\/chatgpt<\/code> as the model/);
});

test("how it came out is said in a few words", () => {
  const past = { status: "ANSWERED", label: "ChatGPT (GPT-6 (fast)), by hand", partial: false, created_at: 0, ended_at: 90_000 } as const;
  expect(ended(past)).toBe("answered by GPT-6 (fast) after 1 min 30 s");
  expect(ended({ ...past, label: "ChatGPT, by hand", partial: true })).toBe("a part of the answer after 1 min 30 s");
  expect(ended({ ...past, status: "EXPIRED", label: null })).toBe("nobody came back in time");
  expect(ended({ ...past, status: "CANCELLED", label: null })).toBe("stopped");
});

test("only a chat that takes the place of another one is marked in the conversation", () => {
  const chats = [chat(), chat({ id: "w2", number: 2, first_message_id: "m7", why: "The last chat there is nearly full." })];
  expect([begunWith(chats, "m1"), begunWith(chats, "m7")?.id, begunWith(chats, "m8")]).toEqual([undefined, "w2", undefined]);
  expect(renderToStaticMarkup(<NewChat chat={chats[1]} name="ChatGPT" />)).toContain("A new chat at ChatGPT begins here. The last chat there is nearly full.");
  expect([isByHand("web:glm"), siteOf("web:glm"), isByHand("groq:a/b"), isByHand(null)]).toEqual([true, "glm", false, false]);
});
