// What the window says about new versions, about other programs, and about the service that searches the web.

import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { ForJobs, Places, about, answers, baseOf, lines, mcpLines } from "../pages/apis";
import { whereNow } from "../pages/runs";
import { Account } from "../pages/web-search";
import { Told } from "../update";
import type { ApiKey, State, UpdateView, WebSearch } from "./types";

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
  const scopes: ApiKey["scopes"] = { format: "openai", model: null, project_id: null, projects: [], by_hand: false };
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

test("a key for another AI says where its jobs work", () => {
  const all = [{ id: "p1", name: "Shop" }, { id: "p2", name: "Site" }, { id: "p3", name: "Secret" }];
  const says = (more: Partial<ApiKey["scopes"]>) => about({ scopes: { format: "mcp", model: null, project_id: null, projects: [], by_hand: false, ...more }, kept: { answers: 0, bytes: 0 } }, [], all);
  expect(says({})).toBe("The app chooses the models · only answers questions");
  expect(says({ projects: ["p2", "p1"], model: "orchestrator/coding" }), "in the order of the key").toBe("The app chooses (Coding) · may work in Site, Shop");
  expect(says({ projects: ["gone"] }), "a project that was deleted since").toBe("The app chooses the models · only answers questions");
});

test("another AI gets the lines for its own way to add a tool server", () => {
  const of = (program: Parameters<typeof mcpLines>[2]) => mcpLines("http://127.0.0.1:4141", "practice", program, "key-1").text;
  expect(of("claude")).toBe('claude mcp add --transport http practice --scope user http://127.0.0.1:4141/mcp --header "Authorization: Bearer key-1"');
  expect(of("codex")).toBe('[mcp_servers.practice]\nurl = "http://127.0.0.1:4141/mcp"\nhttp_headers = { "Authorization" = "Bearer key-1" }');
  expect(of("gemini")).toBe('gemini mcp add --transport http --scope user --header "Authorization: Bearer key-1" practice http://127.0.0.1:4141/mcp');
  expect(JSON.parse(of("other")).mcpServers.practice).toEqual({ type: "http", url: "http://127.0.0.1:4141/mcp", headers: { Authorization: "Bearer key-1" } });

  const app = { name: "Practice App", slug: "practice" } as State["brand"];
  const page = (secret?: string) => renderToStaticMarkup(<ForJobs app={app} base="http://127.0.0.1:4141" secret={secret} hint="ab12" />);
  expect(page()).toContain("claude mcp add --transport http practice --scope user");
  expect(page("key-1")).toContain("It is shown only this once.");
  expect(page("key-1")).not.toContain("YOUR-KEY");
  expect(page(), "it cannot be shown again").toContain("Put the key in the place of YOUR-KEY.");
  expect(page()).toContain("<code>ab12</code>");
});

test("a team's changes are where the user has let them come", () => {
  expect(whereNow(true, true)).toBe("These changes are in your project.");
  expect(whereNow(null)).toBe("Changed in the folder itself.");
  expect(whereNow(false)).toContain("You did not take these changes over");
  expect(whereNow(false, true), "nobody has asked the user").toContain("nobody could ask you");
});

test("whoever ticks a project sees what a job can do there alone", () => {
  const p = (id: string, permission_mode: "READ_ONLY" | "ASK_BEFORE_WRITE" | "WORKSPACE_WRITE" | "APPROVED_AUTOMATION", archived = false) => ({ id, name: `Name ${id}`, root: `/${id}`, permission_mode, archived });
  const all = [p("a", "READ_ONLY"), p("b", "ASK_BEFORE_WRITE"), p("c", "WORKSPACE_WRITE"), p("d", "APPROVED_AUTOMATION"), p("old", "WORKSPACE_WRITE", true)];
  const page = (picked: string[]) => renderToStaticMarkup(<Places projects={all} picked={picked} onPick={() => {}} />);
  const words = page(["b"]).replace(/<[^>]*>/g, "|").replace(/\|+/g, "|");
  expect(words).toBe("|Name a|Only looks|Name b|Only looks, because changes need your yes|Name c|May change files|Name d|May change files and run tests|Add a folder as a project|");
  expect(page(["b"]).match(/checked=""/g)).toHaveLength(1);
  expect(page(["old"]), "it can be taken away").toContain("Name old");
  expect(renderToStaticMarkup(<Places projects={[]} picked={[]} onPick={() => {}} />)).toContain("Add a folder as a project");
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
