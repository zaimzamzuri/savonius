import { expect, test } from "vitest";
import { type Act, type Done, type Head, type KeyLike, addressOf, clicks, drawnIn, hand, keyOf, meaningOf, pieces, queue, roomIn } from "./pane";

// The same way as in crates/api/src/window/live.rs.
function piece(head: object, picture: number[] = []): Uint8Array {
  const words = new TextEncoder().encode(JSON.stringify(head));
  const out = new Uint8Array(8 + words.length + picture.length);
  const write = new DataView(out.buffer);
  write.setUint32(0, words.length, true);
  write.setUint32(4, picture.length, true);
  out.set(words, 8);
  out.set(picture, 8 + words.length);
  return out;
}
const stream = (parts: Uint8Array[]) =>
  new ReadableStream<Uint8Array>({
    start(c) {
      parts.forEach((p) => c.enqueue(p));
      c.close();
    },
  });

test("pieces are found again, wherever the network has cut them", async () => {
  const sent: [object, number[]][] = [[{ kind: "state", state: { id: "ü" } }, []], [{ kind: "picture", mime: "image/jpeg" }, [1, 2, 3, 0, 255]], [{ kind: "alive" }, []], [{ kind: "picture", mime: "image/png" }, [9]]];
  const bytes = sent.flatMap(([h, p]) => [...piece(h, p)]);
  for (const size of [1, 3, 7, 50, 10_000]) {
    const parts = Array.from({ length: Math.ceil(bytes.length / size) }, (_, i) => new Uint8Array(bytes.slice(i * size, (i + 1) * size)));
    const got: [Head, number[]][] = [];
    for await (const [head, picture] of pieces(stream(parts))) got.push([head, [...picture]]);
    expect(got, `in parts of ${size}`).toEqual(sent);
  }
});

test("a piece that never came whole is not shown", async () => {
  const whole = piece({ kind: "picture", mime: "image/png" }, [1, 2, 3, 4]);
  const got = [];
  for await (const p of pieces(stream([piece({ kind: "alive" }), whole.slice(0, whole.length - 1)]))) got.push(p[0].kind);
  expect(got).toEqual(["alive"]);
});

const move = (x: number, held = 0): Act => ({ do: "move", x, y: 0, held, with: 0 });
const wheel = (dy: number, more = 0): Act => ({ do: "wheel", x: dy, y: 0, dx: 0, dy, with: more });
const press = (x: number): Act => ({ do: "press", x, y: 0, button: 0, held: 1, with: 0, times: 1 });

test("of a way only its end counts, but never beyond a click", () => {
  const waiting: Act[] = [];
  [move(1), move(2), press(2), move(3, 1), move(4, 1), move(5), wheel(10), wheel(20), wheel(5, 2)].forEach((a) => queue(waiting, a));
  expect(waiting).toEqual([move(2), press(2), move(4, 1), move(5), { ...wheel(30), x: 20 }, wheel(5, 2)]);
});

test("one message goes after the other, and what waits meanwhile goes together", async () => {
  const told: Act[][] = [];
  let let_go: (d: Done) => void = () => {};
  const done: Done[] = [];
  const { act, settled } = hand("l1", (d) => done.push(d), (acts) => {
    told.push(acts);
    return new Promise((ok) => (let_go = ok));
  });
  act(move(1));
  act(move(2));
  act(press(2));
  expect(told).toEqual([[move(1)]]);
  let all = false;
  void settled().then(() => (all = true));
  let_go({ cursor: "text", list: null });
  await new Promise((r) => setTimeout(r));
  expect(told).toEqual([[move(1)], [move(2), press(2)]]);
  expect(done).toEqual([{ cursor: "text", list: null }]);
  expect(all, "the second one is still on its way").toBe(false);
  let_go({ cursor: null, list: null });
  await new Promise((r) => setTimeout(r));
  expect(all).toBe(true);
  act(move(9));
  expect(told.at(-1), "and it goes on after a break").toEqual([move(9)]);
});

test("a message that was lost does not stop the ones after it", async () => {
  let n = 0;
  const { act } = hand("l1", () => {}, () => (n++ ? Promise.resolve({ cursor: null, list: null }) : Promise.reject(new Error("gone"))));
  act(move(1));
  await new Promise((r) => setTimeout(r));
  act(move(2));
  await new Promise((r) => setTimeout(r));
  expect(n).toBe(2);
});

test("a double click is the same place twice, soon enough", () => {
  const count = clicks();
  expect([count(10, 10, 0, 1000), count(11, 10, 0, 1200), count(11, 11, 0, 1400), count(11, 11, 0, 1600)]).toEqual([1, 2, 3, 1]);
  expect([count(11, 11, 0, 9000), count(60, 11, 0, 9100), count(60, 11, 2, 9200), count(60, 11, 2, 9800)]).toEqual([1, 1, 1, 1]);
});

const key = (name: string, more: Partial<KeyLike> & { on?: string } = {}): KeyLike => ({
  key: name, code: "", keyCode: 1, altKey: false, ctrlKey: false, metaKey: false, shiftKey: false, repeat: false, isComposing: false, getModifierState: (m) => more.on === m, ...more,
});
const text = (k: KeyLike, down = true) => {
  const act = keyOf(k, down);
  return act?.do === "key" ? act.text : null;
};

test("a key writes what is printed on it, and only without Ctrl", () => {
  expect([text(key("a")), text(key("A", { shiftKey: true })), text(key(" ")), text(key("Enter")), text(key("漢"))]).toEqual(["a", "A", " ", "\r", "漢"]);
  expect([text(key("a", { ctrlKey: true })), text(key("Tab")), text(key("Enter", { ctrlKey: true })), text(key("a", { altKey: true })), text(key("a"), false)]).toEqual(["", "", "", "", ""]);
  // Of a German keyboard on Windows, and of a Mac.
  expect(keyOf(key("@", { ctrlKey: true, altKey: true, on: "AltGraph" }), true)).toMatchObject({ text: "@", with: 0 });
  expect(keyOf(key("ø", { altKey: true }), true)).toMatchObject({ text: "ø", with: 0 });
  expect(keyOf(key("ArrowLeft", { ctrlKey: true, shiftKey: true, repeat: true }), true)).toMatchObject({ with: 10, again: true, text: "" });
});

test("what an input method puts together comes as words, not as keys", () => {
  for (const k of [key("Process"), key("Dead"), key("n", { isComposing: true }), key("n", { keyCode: 229 })]) expect(keyOf(k, true)).toBeNull();
});

test("a few keys belong to the window, and one of them always gets out", () => {
  expect(meaningOf(key("F6"))).toBe("leave");
  expect([meaningOf(key("F5")), meaningOf(key("r", { ctrlKey: true })), meaningOf(key("ArrowLeft", { altKey: true })), meaningOf(key("ArrowRight", { altKey: true }))]).toEqual(["again", "again", "back", "forward"]);
  expect([meaningOf(key("c", { ctrlKey: true })), meaningOf(key("X", { ctrlKey: true })), meaningOf(key("v", { metaKey: true }))]).toEqual(["copy", "cut", "paste"]);
  for (const k of [key("Tab"), key("Escape"), key("c"), key("k", { ctrlKey: true }), key("ArrowLeft"), key("c", { ctrlKey: true, altKey: true }), key("C", { ctrlKey: true, shiftKey: true })]) expect(meaningOf(k)).toBeNull();
});

test("a page is drawn on whole points of the screen, wherever its place begins", () => {
  for (const ratio of [1, 1.25, 1.5, 2]) {
    for (const phone of [false, true]) {
      const place = { left: 731.4, top: 96.25, width: 531.7, height: 701.3 };
      const room = roomIn(place, ratio, phone);
      expect(Math.abs(room.width * ratio - Math.round(room.width * ratio))).toBeLessThan(1e-6);
      const page = phone ? { width: 390, height: 844 } : { width: 1280, height: Math.round(room.height / (room.width / 1280)) };
      const box = drawnIn(place, page, ratio, phone);
      for (const n of [place.left + box.left, place.top + box.top, box.width, box.height]) expect(Math.abs(n * ratio - Math.round(n * ratio))).toBeLessThan(1e-6);
      expect(box.width).toBeLessThanOrEqual(place.width);
      expect(box.height).toBeLessThanOrEqual(place.height);
      if (!phone) expect(place.width - box.width, "it fills its place").toBeLessThan(2);
    }
  }
  // A small page of an agent is not blown up.
  expect(drawnIn({ left: 0, top: 0, width: 1500, height: 1000 }, { width: 1280, height: 800 }, 1, false)).toEqual({ left: 110, top: 0, width: 1280, height: 800 });
});

test("an address is shown the way it can be typed", () => {
  const at = (url: string, file: string | null, local = true) => addressOf({ shown: { url }, file, local });
  expect(at("http://tea-shop.localhost/about.html?a=1#top", "about.html")).toBe("about.html?a=1#top");
  expect(at("http://localhost:5173/", null)).toBe("localhost:5173");
  expect(at("http://localhost:5173/shop?page=2", null)).toBe("localhost:5173/shop?page=2");
  expect(at("https://shop.test/", null)).toBe("https://shop.test/");
  expect(at("http://example.com/", null, false)).toBe("http://example.com/");
  expect(addressOf({ shown: null, file: null, local: false })).toBe("");
});
