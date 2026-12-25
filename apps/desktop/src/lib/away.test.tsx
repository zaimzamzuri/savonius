// What the window says about the user's bots and other devices, and about questions on a small screen.

import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Asked, Approvals } from "../approvals";
import { guess } from "../enter";
import { CodeBox, Connected, DeviceRow, WayNow } from "../pages/away";
import { ProjectPicker } from "../pages/chat/pickers";
import { Switch } from "../ui";
import type { Approval, BotView, Code, Device, State, Way } from "./types";

const code = (more: Partial<Code> = {}): Code => ({ text: "abcd-efgh", link: "https://t.me/tea_bot?start=abcdefgh", picture: { size: 25, path: "M0 0h1v1H0z" }, until: Date.now() + 600_000, lost: false, ...more });
const bot = (more: Partial<BotView> = {}): BotView => ({ name: "Tea helper", handle: "tea_bot", hint: "wXyZ", owner: null, reached: false, chats: 0, link: "https://example.com/add", open: true, topics: false, public: false, trouble: null, code: null, ...more });
const telegram = (more: Partial<BotView>) => renderToStaticMarkup(<Connected service="telegram" bot={bot(more)} />);
const discord = (more: Partial<BotView>) => renderToStaticMarkup(<Connected service="discord" bot={bot(more)} />);
const way = (w: Way) => renderToStaticMarkup(<WayNow way={w} />);

test("only the line under a message leaves out the words for the project on a phone", () => {
  const picker = (brief: boolean) => renderToStaticMarkup(<ProjectPicker brief={brief} project={null} onPick={() => {}} empty="No, only answers" />);
  expect(picker(true)).toMatch(/class="[^"]*sr-only[^"]*">No, only answers</);
  expect(picker(false)).toContain("No, only answers");
  expect(picker(false)).not.toContain("sr-only");
});

test("a code is there as a picture and as text, until it was tried too often", () => {
  const box = (c: Code) => renderToStaticMarkup(<CodeBox code={c} picture="Opens the app on your phone" renew={() => {}}>Read this</CodeBox>);
  const good = box(code());
  for (const part of ['aria-label="Opens the app on your phone"', "M0 0h1v1H0z", ">abcd-efgh<", "Read this", "works once"]) expect(good).toContain(part);
  expect(good, "a camera wants it black on white, also in the dark").toContain('fill="#000"');
  const lost = box(code({ lost: true }));
  expect(lost).toContain("Make a new one");
  expect(lost, "it lets nobody in any more").not.toContain("abcd-efgh");
});

test("a Telegram bot says what it waits for", () => {
  const fresh = telegram({});
  expect(fresh).toContain("Tell the bot who you are");
  expect(fresh, "nobody can write to it yet").not.toContain("Write to it");
  const asks = telegram({ code: code() });
  expect(asks).toContain("the bot has to know who you are");
  expect(asks).toContain('href="https://t.me/tea_bot?start=abcdefgh"');
  const mine = telegram({ owner: "Sam", reached: true });
  expect(mine).toContain("Only Sam gets an answer.");
  expect(mine).toContain("No chat yet. Write to it, and it answers.");
  expect(telegram({ owner: "Sam", reached: true, chats: 2 })).toContain("2 chats so far.");
  expect(telegram({ owner: "Sam", code: code() }), "a code for another account takes it away from the first").toContain("takes it over");
});

test("a bot that does not work says why, and offers no code", () => {
  const html = telegram({ trouble: "Telegram does not know this token any more." });
  expect(html).toContain("Telegram does not know this token any more.");
  expect(html).not.toContain("Tell the bot who you are");
});

test("a Discord bot has to share a server with its owner, and should be nobody else's", () => {
  const apart = discord({ owner: "Sam" });
  expect(apart).toContain('href="https://example.com/add"');
  expect(apart).toContain("Try again");
  expect(apart).not.toContain("Only Sam gets an answer");
  const there = discord({ owner: "Sam", reached: true });
  expect(there).toContain("Only Sam gets an answer.");
  expect(there).not.toContain("Try again");
  expect(discord({ owner: "Sam", reached: true, public: true })).toContain("switch off Public Bot");
});

test("whatever is missing for the way, there is something to do about it", () => {
  expect(way({ state: "off" })).toBe("");
  expect(way({ state: "missing" })).toContain('href="https://tailscale.com/download"');
  expect(way({ state: "signed_out" })).toContain("sign in");
  expect(way({ state: "stopped" })).toContain("choose Connect");
  expect(way({ state: "no_names" })).toContain("MagicDNS");
  expect(way({ state: "no_https", link: "https://login.tailscale.com/f/serve?node=1" })).toContain('href="https://login.tailscale.com/f/serve?node=1"');
  expect(way({ state: "trouble", why: "Another program uses the port." })).toContain("Another program uses the port.");
  for (const state of ["missing", "signed_out", "stopped", "no_names"] as const) expect(way({ state }), state).toContain("Look again");
  const open = way({ state: "open", address: "https://pc.tail1.ts.net:7443", problem: null });
  expect(open).toContain(">https://pc.tail1.ts.net:7443<");
  expect(open).not.toContain("could not open");
  expect(way({ state: "open", address: "https://pc.tail1.ts.net:7443", problem: "no certificate" })).toContain("could not open the address itself: no certificate");
});

test("this device is signed out, another one is shut out", () => {
  const row = (d: Partial<Device>) => renderToStaticMarkup(<DeviceRow d={{ id: "a", name: "iPhone", created_at: 0, seen_at: null, this: false, ...d }} />);
  expect(row({})).toContain('aria-label="Shut out iPhone"');
  expect(row({})).toContain("Never here");
  const here = row({ this: true, seen_at: Date.now() });
  expect(here).toContain("This device");
  expect(here).toContain('aria-label="Sign out"');
});

test("a device gets a name that its user knows", () => {
  const safari = "AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0";
  expect(guess(`Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) ${safari} Mobile/15E148 Safari/604.1`, 5)).toBe("iPhone");
  expect(guess(`Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) ${safari} Safari/605.1.15`, 5), "an iPad says that it is a Mac").toBe("iPad");
  expect(guess(`Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) ${safari} Safari/605.1.15`, 0)).toBe("Mac");
  expect(guess("Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36", 5)).toBe("Android phone");
  expect(guess("Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36", 5)).toBe("Android tablet");
  expect(guess("Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36", 0)).toBe("Chromebook");
  expect(guess("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36", 0)).toBe("Windows PC");
  expect(guess("Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0", 0)).toBe("Linux PC");
  expect(guess("something else", 0), "better none than a wrong one").toBe("");
});

test("on a small screen a question is one line that leads to it, and the card does not cover the page", () => {
  const question = (more: Partial<Approval> = {}) => ({ id: "q", tool: "write_file", title: "Write a file", summary: "", why: "", can_remember: false, subject: null, conversation_id: "a", run_id: "r", ...more }) as Approval;
  const line = (approvals: Approval[]) => renderToStaticMarkup(<Asked state={{ approvals } as State} />);
  const card = (approvals: Approval[]) => renderToStaticMarkup(<Approvals state={{ approvals } as State} />);
  expect(line([])).toBe("");
  expect(line([question()])).toContain('aria-label="Question: Write a file"');
  expect(line([question()])).toContain("An agent waits for your answer");
  expect(line([question(), question({ id: "p" })])).toContain("2 questions wait for your answer");
  expect(card([question()])).toMatch(/^<div class="fixed [^"]*tight:hidden"/);
  // Nothing leads to this one, so the card is the only place where it can be answered.
  const alone = question({ conversation_id: null, run_id: null } as Partial<Approval>);
  expect(line([alone])).toBe("");
  expect(card([alone])).not.toContain("tight:hidden");
});

test("a switch that cannot be used still says clearly why", () => {
  const html = renderToStaticMarkup(<Switch label="Open the app for my other devices" note="Only the PC itself can switch it off." disabled on onChange={() => {}} />);
  expect(html, "the words are not made paler").toMatch(/^<label class="[^"]*"><input[^>]*disabled/);
  expect(html.match(/^<label class="([^"]*)"/)![1]).not.toContain("opacity");
  expect(html).toContain('<span class="block text-[0.8125rem] text-faint">Only the PC itself can switch it off.</span>');
});
