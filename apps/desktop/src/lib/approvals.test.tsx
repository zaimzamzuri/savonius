import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { ApprovalCard } from "../approvals";
import type { Approval } from "./types";

const card = (more: Partial<Approval>) => renderToStaticMarkup(<ApprovalCard a={{ id: "q", tool: "browser_open", title: "Open a page in a browser", summary: "", why: "", can_remember: true, subject: null, ...more } as Approval} />);

test("the question says by itself whom a long address leads to", () => {
  // It begins like the address of a bank, and its end is far away.
  const url = `https://bank.example.login.${"a".repeat(40)}.evil.example/https://bank.example/${"x".repeat(5_000)}`;
  const html = card({ summary: `Open ${url.slice(0, 300)}… in a browser`, details: { url } });
  expect(html).toContain(`>bank.example.login.${"a".repeat(40)}.evil.example</p>`);
  expect(html, "all of it can be read").toContain(`>${url}</p>`);
  expect(html.split("https://bank.example.login").length, "and only once").toBe(2);
});

test("a long line goes on below, so that nothing is out of sight on the right", () => {
  const line = `npm test ${" ".repeat(400)}&& del /q *`;
  const html = card({ tool: "run_command", details: { line, sql: "SELECT 1", diff: "+one", files: [{ path: "a.txt", diff: "+two" }] } });
  const boxes = html.match(/<pre class="[^"]*"/g) ?? [];
  expect(boxes).toHaveLength(4);
  for (const box of boxes) expect(box).toContain("whitespace-pre-wrap");
});

test("the answers stay in sight, however much there is to read", () => {
  const html = card({ tool: "write_file", why: "Changes a file in the project.", details: { diff: "+one\n".repeat(500) } });
  // What scrolls ends before the buttons begin.
  const parts = html.slice(html.indexOf(" overflow-y-auto")).split(/(?=<\/?div)/);
  let open = 1;
  const after = parts.findIndex((p, i) => i > 0 && (open += p.startsWith("</") ? -1 : 1) === 0);
  const [scrolls, stays] = [parts.slice(0, after).join(""), parts.slice(after).join("")];
  expect(scrolls).toContain("Changes a file in the project.");
  expect(scrolls).not.toContain("<button");
  expect(stays).toMatch(/Allow.*No/s);
  expect(html.match(/^<section[^>]*>/)![0], "the card itself does not scroll").not.toContain("overflow");
});

test("a program that stays is said to outlive the job", () => {
  expect(card({ tool: "run_command", details: { line: "npm run dev", background: true } })).toContain("keeps running after this job");
});

test("steps on a page are listed with its host", () => {
  const steps = ['type "tea" into the field "Search"', 'click the button "Buy" [4] at "Green tea"'];
  const html = card({ tool: "browser_interact", summary: `On shop.example: ${steps.join(", then ")}`, details: { url: "https://shop.example/a", steps, agree: true } });
  expect(html).toContain(">shop.example</p>");
  expect(html.match(/<li/g)).toHaveLength(2);
  expect(html).toContain("the answer is OK");
});
