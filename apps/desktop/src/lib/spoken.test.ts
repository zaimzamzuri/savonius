import { expect, test } from "vitest";
import { type Piece, isEnglish, next, say } from "./spoken";

/** Everything that is read of an answer that arrives in parts of so many letters. */
function read(answer: string, parts = answer.length): string[] {
  const out: string[] = [];
  let at = 0;
  for (let there = Math.min(parts, answer.length); ; there = Math.min(there + parts, answer.length)) {
    const done = there === answer.length;
    for (let p: Piece | null; (p = next(answer.slice(0, there), at, done, !out.length)); at = p.to) if (p.text) out.push(p.text);
    if (done) return out;
  }
}

test("marks are not read, and code is not either", () => {
  const cases = {
    "**Bold** and *soft*, ~~gone~~ and __more__.": "Bold and soft, gone and more.",
    "See [the guide](https://example.com/a_(b)) or https://www.example.com/x/y?z=1.": "See the guide or example dot com.",
    "Open `src/pages/chat/index.tsx` and C:\\Users\\me\\notes.txt": "Open index dot tsx and notes dot txt",
    "Call `is_ready()` in `useAppState`, then `npm run build --silent`": "Call is ready in use App State, then npm run build silent",
    "Use `const a = b ? c : d; e(f);` here": "Use here",
    "Read/write access on 24/12/2025, and/or a .env file at 90 km/h": "Read write access on 24/12/2025, and or a dot env file at 90 km/h",
    "Node.js 22.1, v0.4.0, e.g. in the U.S. at 3.5 MB...": "Node dot js 22.1, v0.4.0, e.g. in the U.S. at 3.5 MB...",
    "Done \u{1f389}\u{1f468}\u200d\u{1f4bb} A → B &amp; C<br>D": "Done A, B & C D",
    "2 * 3 is 6, snake_case is not[^1] \\*this\\*": "2 * 3 is 6, snake case is not this",
    "![A red boat](boat.png)": "A red boat",
    "*** \u{1f389} `{}`": "",
  };
  for (const [from, to] of Object.entries(cases)) expect(say(from), from).toBe(to);
});

test("an answer is read in pieces of a good length, code and lines left out", () => {
  const answer = `Sure! Here is how it works, e.g. for Dr. Lee.

## The plan

1. Open \`index.tsx\`
2. Change the colour
   \`\`\`js
   const a = 1;

   go(a);
   \`\`\`
- [x] Test it

---

| Name | Size |
|------|-----:|
| **A** | 3 MB |

> A last word`;
  const all = ["Sure! Here is how it works, e.g. for Dr. Lee.", "The plan. 1. Open index dot tsx. 2. Change the colour. Test it. Name, Size. A, 3 MB. A last word."];
  expect(read(answer)).toEqual(all);
  // However it arrives, every word of it is read once.
  for (const parts of [1, 3, 7, 40]) expect(read(answer, parts).join(" "), `${parts} at a time`).toBe(all.join(" "));
});

test("the voice begins early, and never waits for something that is complete", () => {
  const one = "The header, which every page of the shop has, gets its colour from a file that also holds the fonts, and that is why both have changed. ";
  expect(read(one)[0]).toBe("The header, which every page of the shop has, gets its colour from a file that also holds the fonts,");
  expect(next("Yes. ", 0, false, true)).toBeNull();
  expect(next("Yes. ", 0, true, true)).toEqual({ text: "Yes.", to: 5, rests: true });
  expect(next("Yes, that is possible. And", 0, false, true)).toMatchObject({ text: "Yes, that is possible.", to: 22, rests: false });
  expect(next("Yes, that is possible.", 0, false, true), "there may come a number behind the point").toBeNull();
  // The end of the code is not there yet.
  expect(next("```js\nconst a = 1;\n", 0, false)).toBeNull();
  expect(next("```js\nconst a = 1;\n``", 0, false)).toBeNull();
  expect(next("```js\nconst a = 1;\n```\n", 0, false)).toMatchObject({ text: "" });
  expect(next("| a | b", 0, false)).toBeNull();
});

test("nothing is too long, in any language", () => {
  const endless = "word ".repeat(300);
  const pieces = read(endless, 9);
  expect(Math.max(...pieces.map((p) => p.length))).toBeLessThanOrEqual(320);
  expect(pieces.join(" ").match(/word/g)).toHaveLength(300);
  const chinese = "\u4f60\u597d\uff0c\u6211\u4eec\u5f00\u59cb\u5427\u3002".repeat(30);
  const signs = read(chinese, 5);
  expect(Math.max(...signs.map((p) => p.length))).toBeLessThanOrEqual(110);
  expect(signs.join("").replaceAll(" ", "")).toBe(chinese);
});

test("it notices when an answer is not English", () => {
  const english = ["The header is green now.", "You can open it with a click.", "This has to be done first, and then the rest."];
  const other = ["Saya dah siapkan semuanya, cuba tengok.", "Ich habe die Farbe ge\u00e4ndert, und sie ist jetzt gr\u00fcn.", "Het is een groene knop.", "El bot\u00f3n est\u00e1 en la p\u00e1gina.", "\u597d\u7684\u3002", "\u0413\u043e\u0442\u043e\u0432\u043e.", "Le bouton est dans la page."];
  const unknown = ["Done.", "Open settings.json, change port, restart server.", "3.5", ""];
  for (const t of english) expect(isEnglish(t), t).toBe(true);
  for (const t of other) expect(isEnglish(t), t).toBe(false);
  for (const t of unknown) expect(isEnglish(t), t).toBeNull();
});
