// What the window says about new versions, about other programs, and about the service that searches the web.

import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { about, answers, baseOf, lines } from "../pages/apis";
import { Account } from "../pages/web-search";
import { Told } from "../update";
import type { State, UpdateView, WebSearch } from "./types";

test("a new version is one line, and says what holds it up", () => {
  const state = { brand: { name: "Practice", website: "https://example.com/app/", source: "https://example.com/source" } } as State;
  const nothing: UpdateView = { version: "0.2.0", possible: true, cannot: null, looked_at: 1, in_vain: null, step: "none", done: 0, waits: null, problem: null, waits_for: [], news: null, updated: null };
  const told = (more: Partial<UpdateView>) => renderToStaticMarkup(<Told state={state} u={{ ...nothing, ...more }} />);
  const news = { version: "0.3.0", size: 20 * 1024 ** 2, changes: [], hidden: false };
  expect(told({})).toBe("");
  expect(told({ news })).toContain("Version 0.3.0 is here.");
  expect(told({ news })).toContain("Install and restart");
  expect(told({ news: { ...news, hidden: true } }), "the user has said later").toBe("");
  const by_hand = told({ news, cannot: "This copy was unpacked by hand." });
  expect(by_hand).toContain("How to get it");
  expect(by_hand).not.toContain("Install and restart");
  expect(told({ news, step: "loading", done: 5 * 1024 ** 2 })).toContain("is on its way: 25% of 20 MB");
  expect(told({ news, step: "waiting", waits_for: ["runs", "tests"] })).toContain("as soon as a job and a benchmark are done");
  expect(told({ news, step: "waiting", waits_for: ["requests"] })).toContain("as soon as an answer is done");
  const bad = told({ news, problem: "The signature does not fit." });
  expect(bad).toContain("The signature does not fit.");
  expect(bad).toContain("Try again");
  expect(told({ updated: { from: "0.1.0", changes: [] } })).toContain("This is version 0.2.0 now.");
});

test("an API for another program says who answers there", () => {
  const models = [{ provider_id: "practice", upstream_id: "tea/small", name: "Tea Small", provider: "Practice" }];
  expect(answers(null, models)).toBe("The program chooses the model");
  expect(answers("orchestrator/deep-work", models)).toBe("The app chooses (Deep Work)");
  expect(answers("practice/tea/small", models)).toBe("Tea Small at Practice");
  expect(answers("gone/model", models)).toBe("gone/model");
});

test("the address for other programs has its /v1 once", () => {
  // As the engine says it, see "follow" in crates/api/src/door.rs.
  const state = (address: string | null) => ({ api: { address, problem: null }, settings: { api: { port: 8080 } } }) as State;
  const base = baseOf(state("http://127.0.0.1:4141/v1"));
  expect(lines(base, "openai", null).address).toBe("http://127.0.0.1:4141/v1");
  expect(lines(base, "anthropic", null).address).toBe("http://127.0.0.1:4141");
  expect(baseOf(state(null)), "it is not open yet").toBe("http://127.0.0.1:8080");
});

test("an API says what it is allowed and what is kept for it", () => {
  const scopes = { format: "openai", model: null, project_id: null, by_hand: false } as const;
  const none = { answers: 0, bytes: 0 };
  expect(about({ scopes, kept: none }, [], [])).toBe("The program chooses the model");
  const much = { ...scopes, project_id: "p1", by_hand: true };
  expect(about({ scopes: much, kept: { answers: 1, bytes: 2048 } }, [], [{ id: "p1", name: "Tea shop" }])).toBe(
    "The program chooses the model · may work in Tea shop · may hand you questions for websites · 1 answer kept (2 KB)",
  );
  expect(about({ scopes: much, kept: { answers: 1200, bytes: 5 * 1024 ** 2 } }, [], [])).toMatch(/may work in a project · .* · 1,200 answers kept \(5 MB\)$/);
});

test("the lines to copy fit the format of the program", () => {
  const [base, model] = ["http://127.0.0.1:4141", "practice/tea/small"];
  for (const windows of [false, true]) {
    const openai = lines(base, "openai", model, "key-1", windows);
    const anthropic = lines(base, "anthropic", model, "key-1", windows);
    expect([openai.address, anthropic.address]).toEqual([`${base}/v1`, base]);
    expect(openai.example).toMatch(/Authorization.*Bearer key-1/);
    expect(anthropic.example).toMatch(/x-api-key.*key-1/);
    for (const { example } of [openai, anthropic]) expect(JSON.parse(/(?:-d|Body =) '(.*)'/.exec(example)![1]).model).toBe(model);
  }
  expect(lines(base, "openai", null)).toMatchObject({ name: "orchestrator/smart" });
});

test("the name of a model cannot end the text for the terminal", () => {
  const evil = "a'; calc; '\u2019; calc; \u2018";
  const [curl, powershell] = [false, true].map((windows) => lines("http://127.0.0.1:1", "openai", evil, "k", windows).example);
  expect(curl).toContain(`a'\\''; calc; '\\''\u2019; calc; \u2018`);
  expect(powershell).toContain("a''; calc; ''\u2019\u2019; calc; \u2018\u2018");
});

test("searching the web says what is left, and warns when money could be involved", () => {
  const account = (more: Partial<NonNullable<WebSearch["tavily"]>>) => renderToStaticMarkup(<Account t={{ plan: "Researcher", used: 250, limit: 1000, left: 750, charges: false, checked_at: 0, hint: "ab12", problem: null, ...more }} />);
  expect(account({})).toContain("750 of 1,000 free searches left this month");
  expect(account({})).not.toContain("Pay as you go");
  expect(account({ limit: null, left: 0 }), "not known is not free").toContain("so none is made");
  expect(account({ charges: true })).toContain("Pay as you go is switched on");
  expect(account({ problem: "Tavily does not know this key." })).toContain("Tavily does not know this key.");
});
