// The page beside the chat. The browser runs in the engine. Here is its picture, and the mouse and the keys go back to it.

import { AppWindow, ArrowLeft, ArrowRight, ChevronDown, Eye, PanelRightClose, Plug, RotateCw, Smartphone, SquareMousePointer, Unplug, X } from "lucide-react";
import { type KeyboardEvent, type PointerEvent, type ReactNode, type RefObject, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { type Problem, asProblem, patch, post, send } from "../../lib/api";
import { type Box, type List, type Room, type Spot, addressOf, clicks, drawnIn, hand, keyOf, meaningOf, pieces, roomIn, siteOf, withOf } from "../../lib/pane";
import { rememberUi } from "../../lib/state";
import type { Artifact, LiveState, PageAsks, State } from "../../lib/types";
import { Button, Empty, IconButton, Input, Loading, Menu, Notice, Pop, Trouble, arrows, attempt, cx, toast } from "../../ui";

/** What the window remembers about the pane. */
interface Memory {
  open?: boolean;
  width?: number | null;
  phone?: boolean;
  /** The page that was open last, for each project. */
  pages?: Record<string, string>;
}
export const memoryOf = (state: State) => (state.ui.live ?? {}) as Memory;
export const remember = (live: Memory) => rememberUi({ live });

// The picture ------------------------------------------------------------------------------------

interface Wish {
  address: string | null;
  room: Room;
}
/** Follows the page for as long as the pane is there, and paints it. */
function useStream(canvas: RefObject<HTMLCanvasElement | null>, ready: boolean, conversation: string | null, project: string | null, wish: () => Wish) {
  const [now, setNow] = useState<LiveState | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [elsewhere, setElsewhere] = useState(false);
  /** Whose picture is on the canvas. Without one of its own, a page must not show that of another. */
  const [painted, setPainted] = useState("");
  /** The size of the last sharp picture, in points of the screen. */
  const [sharp, setSharp] = useState({ width: 0, height: 0 });
  const [turn, setTurn] = useState(0);
  const latest = useRef(wish);
  latest.current = wish;
  useEffect(() => {
    if (!ready) return;
    const stop = new AbortController();
    const over = stop.signal;
    /** True: it ended, and not because the line was cut. */
    const follow = async () => {
      const answer = await send("POST", "/live", { conversation_id: conversation, project_id: project, ...latest.current() }, over);
      let page = "";
      for await (const [head, picture] of pieces(answer.body!)) {
        if (over.aborted) return true;
        if (head.kind === "end") {
          setElsewhere(true);
          return true;
        }
        if (head.kind === "state") {
          page = pageOf(head.state);
          setNow(head.state);
        }
        if (head.kind !== "picture") continue;
        const image = await createImageBitmap(new Blob([picture], { type: head.mime })).catch(() => null);
        const c = canvas.current;
        if (!image || !c || over.aborted) continue;
        const { width, height } = image;
        if (c.width !== width || c.height !== height) [c.width, c.height] = [width, height];
        c.getContext("2d", { alpha: false })?.drawImage(image, 0, 0);
        image.close();
        setPainted(page);
        if (head.mime === "image/png") setSharp((old) => (old.width === width && old.height === height ? old : { width, height }));
      }
      return false;
    };
    void (async () => {
      setElsewhere(false);
      setProblem(null);
      while (!over.aborted) {
        try {
          if (await follow()) return;
        } catch (e) {
          if (over.aborted) return;
          const p = asProblem(e);
          // The engine was gone for a moment. Anything else is for the user to see.
          if (p.kind !== "offline" && p.kind !== "window") return setProblem(p);
        }
        await new Promise((r) => setTimeout(r, 1000));
      }
    })();
    return () => stop.abort();
  }, [ready, conversation, project, turn, canvas]);
  return { now, problem, elsewhere, painted, sharp, again: () => setTurn((n) => n + 1) };
}
const pageOf = (now: LiveState) => `${now.id} ${now.page}`;

// What stands in place of the page ---------------------------------------------------------------

/** Null: the page itself can be shown. */
export function Instead({ now, problem, elsewhere, project, again, load }: { now: LiveState | null; problem: Problem | null; elsewhere: boolean; project: boolean; again: () => void; load: () => void }): ReactNode {
  if (elsewhere)
    return (
      <Empty icon={AppWindow} title="It is open in another window" action={<Button onClick={again}>Show it here</Button>}>
        There is one live view at a time.
      </Empty>
    );
  if (problem)
    return (
      <div className="p-4">
        <Trouble error={problem} retry={again} />
      </div>
    );
  if (!now || (now.starting && !now.shown)) return <Loading label="Opening the page" />;
  if (now.trouble)
    return (
      <Empty icon={Unplug} title="There is no live view right now" action={<Button onClick={load}>Try again</Button>}>
        {now.trouble}
      </Empty>
    );
  if (!now.shown)
    return (
      <Empty icon={AppWindow} title="No page to show yet">
        {project ? "As soon as an agent starts your app, or there is a page in the project, you see it here." : "Choose a project below the message, and you see its pages here."} You can also type an address above, such as localhost:3000.
      </Empty>
    );
  if (now.shown.lost)
    return (
      <Empty icon={Unplug} title="This page broke down" action={now.page === "own" && <Button onClick={load}>Load it again</Button>}>
        It used up too much, or the browser behind it ended.
      </Empty>
    );
  if (now.shown.trouble)
    return (
      <Empty icon={Plug} title="This page is not there" action={now.page === "own" && <Button onClick={load}>Try again</Button>}>
        {now.shown.trouble} {now.shown.waits && now.page === "own" && "You see it here as soon as it answers."}
      </Empty>
    );
  return null;
}

/** The page wants an answer and does nothing until it has one. */
function AskOfPage({ asks, site, onAnswer }: { asks: PageAsks; site: string; onAnswer: (yes: boolean, text: string) => void }) {
  const [text, setText] = useState(asks.value);
  return (
    <form
      role="dialog"
      aria-label="The page asks"
      className="absolute inset-x-3 top-3 z-10 mx-auto flex max-w-sm animate-in flex-col gap-3 rounded-xl bg-raised p-4 shadow-pop"
      onSubmit={(e) => {
        e.preventDefault();
        onAnswer(true, text);
      }}
      onKeyDown={(e) => e.key === "Escape" && onAnswer(false, "")}
    >
      <div>
        <p className="text-[0.8rem] text-faint">{site} {asks.kind === "alert" ? "says" : "asks"}</p>
        <p className="max-h-48 overflow-y-auto text-sm wrap-anywhere whitespace-pre-wrap">{asks.text}</p>
      </div>
      {asks.kind === "prompt" && <Input autoFocus aria-label="Your answer" value={text} onFocus={(e) => e.target.select()} onChange={(e) => setText(e.target.value)} />}
      <div className="flex justify-end gap-2">
        {asks.kind !== "alert" && (
          <Button small kind="quiet" onClick={() => onAnswer(false, "")}>
            Cancel
          </Button>
        )}
        <Button small kind="main" type="submit" autoFocus={asks.kind !== "prompt"}>
          OK
        </Button>
      </div>
    </form>
  );
}

/** The entries of a list of the page, where the browser itself would have drawn them. */
function Choices({ list, at, onPick, onClose }: { list: List; at: { left: number; top: number; bottom: number; width: number }; onPick: (entry: number) => void; onClose: () => void }) {
  const box = useRef<HTMLUListElement>(null);
  useLayoutEffect(() => {
    const b = box.current!;
    b.showPopover();
    const below = innerHeight - at.bottom - 10;
    const above = at.top - 10;
    const high = Math.min(b.scrollHeight, 340);
    const down = below >= high || below >= above;
    const height = Math.min(high, down ? below : above);
    Object.assign(b.style, { maxHeight: `${height}px`, top: `${down ? at.bottom + 2 : at.top - 2 - height}px`, left: `${Math.max(8, Math.min(at.left, innerWidth - b.offsetWidth - 8))}px` });
    (b.querySelector<HTMLElement>("[aria-selected=true]") ?? b.querySelector<HTMLElement>("[role=option]"))?.focus();
  }, []);
  const entries = list.entries.map((e, i) => ({ ...e, i, first: !!e.group && e.group !== list.entries[i - 1]?.group }));
  return (
    <ul
      ref={box}
      popover="auto"
      role="listbox"
      aria-label="Choose one"
      style={{ minWidth: at.width }}
      className="max-w-88 overflow-y-auto p-1 text-[0.8125rem]"
      onToggle={(e) => (e as unknown as ToggleEvent).newState === "closed" && onClose()}
      onKeyDown={(e) => {
        arrows(e);
        // A letter jumps to the next entry that begins with it, as in every list.
        if (e.key.length !== 1 || e.ctrlKey || e.altKey || e.metaKey) return;
        const all = [...e.currentTarget.querySelectorAll<HTMLElement>("[role=option]:not([aria-disabled=true])")];
        const from = all.indexOf(document.activeElement as HTMLElement) + 1;
        const next = [...all.slice(from), ...all.slice(0, from)].find((o) => o.textContent?.trim().toLowerCase().startsWith(e.key.toLowerCase()));
        if (next && e.key !== " ") next.focus();
      }}
    >
      {entries.map((e) => (
        <li key={e.i} role="presentation">
          {e.first && <div className="px-2.5 pt-2 pb-0.5 text-[0.75rem] font-medium text-faint">{e.group}</div>}
          <button
            type="button"
            role="option"
            aria-selected={e.i === list.chosen}
            aria-disabled={e.off || undefined}
            tabIndex={-1}
            onClick={() => !e.off && onPick(e.i)}
            className={cx("block w-full truncate rounded-md px-2.5 py-1 text-left focus:bg-sunken focus:outline-none", e.off ? "text-faint" : "hover:bg-sunken", e.i === list.chosen && "font-medium text-accent", e.group && "pl-5")}
          >
            {e.text || "\u00a0"}
          </button>
        </li>
      ))}
    </ul>
  );
}

// The frame around it ----------------------------------------------------------------------------

/** The edge that makes the pane wider and narrower. */
export function Edge({ label, onWidth, onDone }: { label: string; onWidth: (n: number | null) => void; onDone: (n: number | null) => void }) {
  const pane = (e: HTMLElement) => e.parentElement!.getBoundingClientRect();
  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      tabIndex={0}
      className="absolute inset-y-0 -left-1 z-20 w-2 cursor-col-resize touch-none transition-colors hover:bg-accent/30 focus-visible:bg-accent/30 focus-visible:outline-none active:bg-accent/40 max-sm:hidden"
      onPointerDown={(e) => {
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => e.currentTarget.hasPointerCapture(e.pointerId) && onWidth(Math.round(pane(e.currentTarget).right - e.clientX))}
      // What it really became counts: the chat keeps a room of its own.
      onPointerUp={(e) => onDone(Math.round(pane(e.currentTarget).width))}
      onDoubleClick={() => onDone(null)}
      onKeyDown={(e) => {
        const by = { ArrowLeft: 24, ArrowRight: -24 }[e.key];
        if (!by) return;
        e.preventDefault();
        onDone(Math.round(pane(e.currentTarget).width + by));
      }}
    />
  );
}

function Address({ now, field, go, off, onGone }: { now: LiveState | null; field: RefObject<HTMLInputElement | null>; go: (to: unknown) => Promise<unknown>; off: boolean; onGone: () => void }) {
  // What is being typed. The page may go somewhere else meanwhile without taking it away.
  const [typed, setTyped] = useState<string | null>(null);
  const [asked, setAsked] = useState(false);
  const shown = now?.shown;
  const is = now ? addressOf(now) : "";
  const places = now?.places.filter((p) => p.url !== shown?.url) ?? [];
  return (
    <form
      className="relative flex h-10 shrink-0 items-center gap-0.5 border-b border-line px-1.5"
      onSubmit={async (e) => {
        e.preventDefault();
        const to = (typed ?? is).trim();
        if (!to || asked) return;
        setAsked(true);
        // What was no address stays there to be corrected.
        if ((await go({ address: to })) !== undefined) {
          setTyped(null);
          onGone();
        }
        setAsked(false);
      }}
    >
      <IconButton small icon={ArrowLeft} label="Back" disabled={off || !shown?.back} onClick={() => go({ step: -1 })} />
      <IconButton small icon={ArrowRight} label="Forward" disabled={off || !shown?.forward} onClick={() => go({ step: 1 })} />
      <IconButton small icon={shown?.loading ? X : RotateCw} label={shown?.loading ? "Stop loading" : "Load again"} disabled={off || !shown} onClick={() => go(shown?.loading ? "stop" : "again")} />
      <Input
        ref={field}
        aria-label="Address"
        placeholder="localhost:3000, about.html, example.com"
        className="mx-1 h-7 min-w-0 flex-1 rounded-full! border-transparent! bg-sunken! px-3! text-[0.8125rem]!"
        disabled={off}
        value={typed ?? is}
        onFocus={(e) => e.target.select()}
        onChange={(e) => setTyped(e.target.value)}
        onBlur={() => typed !== null && (typed.trim() === is || !typed.trim()) && setTyped(null)}
        onKeyDown={(e) => {
          if (e.key !== "Escape" || typed === null) return;
          e.stopPropagation();
          setTyped(null);
        }}
      />
      {places.length > 0 && (
        <Pop role="menu" align="end" label="Pages" trigger={(p) => <IconButton small icon={ChevronDown} label="What there is to see" {...p} />}>
          {(close) => <Menu className="max-w-80" close={close} items={places.map((p) => ({ label: addressOf({ shown: p, file: p.file, local: true }), note: p.file ? "In the project" : p.title, pick: () => void go({ address: p.url }).then(() => setTyped(null)) }))} />}
        </Pop>
      )}
      {shown?.loading && <span aria-hidden className="pulse absolute inset-x-0 -bottom-px h-0.5 bg-accent" />}
    </form>
  );
}

interface Props {
  state: State;
  /** The chat was read, so it is known which project it belongs to. */
  ready: boolean;
  /** Null: a chat that has not begun. */
  conversation: string | null;
  project: string | null;
  onPoint: (what: Artifact) => void;
  onHide: () => void;
}
export function LiveView({ state, ready, conversation, project, onPoint, onHide }: Props) {
  const memory = memoryOf(state);
  const [phone, setPhone] = useState(memory.phone ?? false);
  const [width, setWidth] = useState(memory.width ?? null);
  const area = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const keys = useRef<HTMLTextAreaElement>(null);
  const field = useRef<HTMLInputElement>(null);

  // The place for the page. Another screen can have finer points, and a line above the chat moves everything down.
  const [place, setPlace] = useState<(Box & { ratio: number }) | null>(null);
  useLayoutEffect(() => {
    const measure = () => {
      const { left, top, width, height } = area.current!.getBoundingClientRect();
      setPlace({ left, top, width, height, ratio: devicePixelRatio || 1 });
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(area.current!);
    addEventListener("resize", measure);
    return () => {
      watch.disconnect();
      removeEventListener("resize", measure);
    };
  }, []);
  const room = place && roomIn(place, place.ratio, phone);
  const told = useRef("");
  const stream = useStream(canvas, ready && !!room, conversation, project, () => {
    told.current = JSON.stringify(room);
    return { address: (project && memory.pages?.[project]) || null, room: room! };
  });
  const { now, problem, elsewhere, sharp } = stream;
  // Once another window has it, there is nobody to talk to here.
  const id = elsewhere ? null : (now?.id ?? null);
  const want = JSON.stringify(room);
  useEffect(() => {
    if (!id || !room || want === told.current) return;
    // While the edge is dragged, only the picture grows. The page itself follows once that is over.
    const t = setTimeout(() => {
      told.current = want;
      patch(`/live/${id}`, { room }).catch(() => {});
    }, 120);
    return () => clearTimeout(t);
  }, [id, want]);
  useEffect(() => {
    if (!id) return;
    // Nobody sees it, so nobody has to paint it.
    const tell = () => void patch(`/live/${id}`, { quiet: document.hidden }).catch(() => {});
    document.addEventListener("visibilitychange", tell);
    return () => document.removeEventListener("visibilitychange", tell);
  }, [id]);

  const shown = now?.shown ?? null;
  const mine = now?.page === "own";
  const instead = Instead({ now, problem, elsewhere, project: !!project, again: stream.again, load: () => void go("again") });
  const there = !instead && !!shown && shown.size.width > 0;

  // The next time this project is open, it begins where it was.
  const keep = there && mine && now.local && !shown.loading ? shown.url : null;
  const kept = project ? memory.pages?.[project] : undefined;
  useEffect(() => {
    if (!project || !keep || keep === kept || keep.length > 500) return;
    const t = setTimeout(() => void remember({ pages: { [project]: keep } }), 1500);
    return () => clearTimeout(t);
  }, [project, keep, kept]);

  // Where a sharp picture is a point wider or narrower, its own size counts. Otherwise all of it would be a little blurred.
  const ratio = place?.ratio ?? 1;
  const fit = place && there ? drawnIn(place, shown.size, ratio, mine && phone) : null;
  const near = fit && Math.abs(sharp.width - fit.width * ratio) <= 2 && Math.abs(sharp.height - fit.height * ratio) <= 2;
  const box = fit && near ? { ...fit, width: sharp.width / ratio, height: sharp.height / ratio } : fit;
  const scale = box && shown ? box.width / shown.size.width : 1;

  // What the user does -------------------------------------------------------------------------

  const [cursor, setCursor] = useState("default");
  const [list, setList] = useState<List | null>(null);
  const [composing, setComposing] = useState(false);
  const page = useMemo(
    () =>
      hand(id ?? "", (d) => {
        if (d.cursor) setCursor(d.cursor);
        if (d.list) setList(d.list);
      }),
    [id],
  );
  const toPage = () => keys.current?.focus({ preventScroll: true });
  const tell = <T,>(what: string, body: unknown = {}) => attempt(() => post<T>(`/live/${id}/${what}`, body).then((r) => r ?? (null as T)));
  const go = (to: unknown) => (id ? tell("go", to) : Promise.resolve(undefined));
  /** The page is there, it is the user's own, and it waits for nothing. */
  const usable = there && mine && !shown.asks;
  const at = (e: { clientX: number; clientY: number }) => {
    const r = canvas.current!.getBoundingClientRect();
    const two = (n: number) => Math.round(n * 100) / 100;
    return { x: two(((e.clientX - r.left) / r.width) * shown!.size.width), y: two(((e.clientY - r.top) / r.height) * shown!.size.height) };
  };

  // Pointing at something.
  const [pointing, setPointing] = useState(false);
  const [spot, setSpot] = useState<Spot | null>(null);
  const look = useRef({ on: false, busy: false, next: null as { x: number; y: number } | null, last: null as { x: number; y: number } | null });
  look.current.on = pointing && there;
  const lookAt = async (where: { x: number; y: number }) => {
    const l = look.current;
    l.next = l.last = where;
    if (l.busy) return;
    l.busy = true;
    while (l.next) {
      const here = l.next;
      l.next = null;
      const found = await post<Spot | null>(`/live/${id}/at`, here).catch(() => null);
      setSpot(look.current.on ? found : null);
    }
    l.busy = false;
  };
  const stopPointing = useCallback(() => {
    setPointing(false);
    setSpot(null);
  }, []);
  useEffect(() => {
    if (!pointing) return;
    const key = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      stopPointing();
    };
    addEventListener("keydown", key, true);
    return () => removeEventListener("keydown", key, true);
  }, [pointing, stopPointing]);
  const take = async (where: { x: number; y: number }) => {
    const found = await tell<Artifact>("point", where);
    if (!found) return;
    stopPointing();
    onPoint(found);
  };

  // The mouse, a pen, or a finger. A finger moves the page, as everywhere, unless the page is that of a phone and knows fingers itself.
  const count = useMemo(clicks, []);
  const times = useRef(1);
  const finger = useRef<{ x: number; y: number; far: boolean } | null>(null);
  const press = (kind: "press" | "release", e: PointerEvent, held = e.buttons) => page.act({ do: kind, ...at(e), button: e.button, held, with: withOf(e), times: times.current });
  const down = (e: PointerEvent<HTMLCanvasElement>) => {
    if (pointing || !usable || e.button > 2) return;
    toPage();
    // What is typed with an input method shows up here first.
    const r = area.current!.getBoundingClientRect();
    Object.assign(keys.current!.style, { left: `${e.clientX - r.left}px`, top: `${e.clientY - r.top}px` });
    e.currentTarget.setPointerCapture(e.pointerId);
    if (e.pointerType === "touch" && !phone) {
      finger.current = { x: e.clientX, y: e.clientY, far: false };
      return;
    }
    times.current = count(e.clientX, e.clientY, e.button, e.timeStamp);
    press("press", e);
  };
  const move = (e: PointerEvent<HTMLCanvasElement>) => {
    if (!there) return;
    if (pointing) return void lookAt(at(e));
    if (!usable) return;
    const f = finger.current;
    if (f) {
      const [dx, dy] = [f.x - e.clientX, f.y - e.clientY];
      if (!f.far && Math.hypot(dx, dy) < 8) return;
      page.act({ do: "wheel", ...at(e), dx: dx / scale, dy: dy / scale, with: 0 });
      finger.current = { x: e.clientX, y: e.clientY, far: true };
      return;
    }
    page.act({ do: "move", ...at(e), held: e.buttons, with: withOf(e) });
  };
  const up = (e: PointerEvent<HTMLCanvasElement>) => {
    if (pointing || !usable || e.button > 2) return;
    const f = finger.current;
    finger.current = null;
    if (f?.far) return;
    if (f) {
      times.current = count(e.clientX, e.clientY, 0, e.timeStamp);
      press("press", e, 1);
    }
    press("release", e);
  };
  const wheel = useRef((_: WheelEvent) => {});
  wheel.current = (e) => {
    e.preventDefault();
    if (!usable) return;
    // A page that is drawn smaller moves as far under the finger as any other.
    const by = (e.deltaMode === 1 ? 16 : 1) / scale;
    page.act({ do: "wheel", ...at(e), dx: e.deltaX * by, dy: e.deltaY * by, with: withOf(e) });
    if (pointing) setTimeout(() => look.current.on && look.current.last && void lookAt(look.current.last), 200);
  };
  useEffect(() => {
    const c = canvas.current!;
    const turn = (e: WheelEvent) => wheel.current(e);
    // React listens in a way that cannot keep the window from moving or zooming itself.
    c.addEventListener("wheel", turn, { passive: false });
    return () => c.removeEventListener("wheel", turn);
  }, []);

  // The keys.
  const dead = useRef(false);
  const words = (from: HTMLTextAreaElement) => {
    const text = from.value;
    from.value = "";
    if (text) page.act({ do: "text", text });
  };
  const copy = async (cut: boolean) => {
    // What was just typed or marked has to be there first.
    await page.settled();
    const marked = await tell<{ text: string }>("marked", { take: cut });
    if (marked?.text) await navigator.clipboard.writeText(marked.text).catch(() => toast("Copying is not allowed here.", "bad"));
  };
  const key = (e: KeyboardEvent<HTMLTextAreaElement>, pressed: boolean) => {
    const k = e.nativeEvent;
    // The page has the keyboard. Nothing of it may start something in the window as well.
    e.stopPropagation();
    const meaning = meaningOf(k);
    // Pasting comes as an event of its own, with the text.
    if (meaning === "paste") return;
    if (meaning) {
      e.preventDefault();
      if (!pressed || k.repeat) return;
      if (meaning === "leave") field.current?.focus();
      else if (meaning === "again") void go("again");
      else if (meaning === "back" || meaning === "forward") void go({ step: meaning === "back" ? -1 : 1 });
      else void copy(meaning === "cut");
      return;
    }
    if (!pressed && k.key.length === 1 && dead.current) return;
    if (pressed && k.key === "Dead") dead.current = true;
    else if (pressed && dead.current) {
      // The accent and the letter become one sign, and the field gets it.
      dead.current = false;
      if (k.key.length === 1) return;
    }
    const act = keyOf(k, pressed);
    if (!act) return;
    e.preventDefault();
    page.act(act);
  };

  const pick = async (entry: number) => {
    setList(null);
    toPage();
    await tell("pick", { entry });
  };
  const dismiss = () => void tell("dismiss").then(toPage);
  const choose = (which: string) => id && attempt(() => patch(`/live/${id}`, { page: which }));
  const agents = now?.agents ?? [];
  const listAt = () => {
    const r = canvas.current!.getBoundingClientRect();
    return { left: r.left + list!.x * scale, top: r.top + list!.y * scale, bottom: r.top + (list!.y + list!.height) * scale, width: list!.width * scale };
  };
  return (
    <aside aria-label="Live view" style={{ flexBasis: width ?? "50%" }} className="relative flex min-w-72 flex-col border-l border-line bg-bg max-sm:absolute max-sm:inset-0 max-sm:z-20 max-sm:border-l-0">
      <Edge
        label="Width of the live view"
        onWidth={setWidth}
        onDone={(n) => {
          setWidth(n);
          void remember({ width: n });
        }}
      />
      <header className="flex h-12 shrink-0 items-center gap-0.5 border-b border-line pr-2 pl-2.5">
        {agents.length > 0 ? (
          <Pop
            role="menu"
            label="Whose page"
            trigger={(p) => (
              <Button small kind="quiet" className="min-w-0 px-2! text-text!" {...p}>
                <span className="truncate">{mine ? "Your page" : "The agent's page"}</span>
                <ChevronDown size={13} aria-hidden />
              </Button>
            )}
          >
            {(close) => (
              <Menu
                className="max-w-80"
                close={close}
                items={[
                  { label: "Your page", note: "You use it yourself.", checked: mine, pick: () => choose("own") },
                  ...agents.map((a, i) => ({ label: agents.length > 1 ? `Page of agent ${i + 1}` : "The agent's page", note: a.title || siteOf(a.url), checked: now?.page === a.id, pick: () => choose(a.id) })),
                ]}
              />
            )}
          </Pop>
        ) : (
          <h2 className="truncate px-1.5 text-sm">Live view</h2>
        )}
        <span className="flex-1" />
        {mine && (
          <IconButton
            small
            icon={Smartphone}
            label={phone ? "As large as on a computer" : "As on a phone"}
            on={phone}
            onClick={() => {
              setPhone(!phone);
              void remember({ phone: !phone });
            }}
          />
        )}
        <IconButton small icon={SquareMousePointer} label={pointing ? "Stop pointing (Esc)" : "Point at something and say what to change"} on={pointing} disabled={!there} onClick={() => (pointing ? stopPointing() : setPointing(true))} />
        <IconButton small icon={PanelRightClose} label="Hide" onClick={onHide} />
      </header>
      {mine || !now ? (
        <Address now={now} field={field} go={go} off={!id} onGone={toPage} />
      ) : (
        <p className="flex h-10 shrink-0 items-center gap-2 border-b border-line px-4 text-[0.8125rem] text-soft" data-tip="Only the agent uses this page. You can point at something on it.">
          <Eye size={14} aria-hidden className="shrink-0 text-accent" />
          <span className="truncate">The agent is at {addressOf(now) || "an empty page"}</span>
        </p>
      )}
      <div ref={area} className="relative min-h-0 flex-1 overflow-hidden bg-sunken">
        <canvas
          ref={canvas}
          role="img"
          aria-label={shown?.title || "The page"}
          hidden={!box || stream.painted !== (now && pageOf(now))}
          style={{ ...box, cursor: pointing ? "crosshair" : mine ? cursor : "default" }}
          className={cx("absolute max-w-none touch-none select-none", mine && phone && "rounded-[1.1rem] shadow-pop", shown?.asks && "opacity-60")}
          onPointerDown={down}
          onPointerMove={move}
          onPointerUp={up}
          onPointerCancel={() => (finger.current = null)}
          onPointerLeave={(e) => {
            setSpot(null);
            look.current.last = null;
            // Nothing stays lit when the mouse is gone.
            if (usable && !pointing && !e.buttons) page.act({ do: "move", x: -10, y: -10, held: 0, with: 0 });
          }}
          onClick={(e) => pointing && void take(at(e))}
          // The keyboard stays where the page can get it.
          onMouseDown={(e) => e.preventDefault()}
          onMouseUp={(e) => {
            if (e.button < 3 || !usable) return;
            e.preventDefault();
            void go({ step: e.button === 3 ? -1 : 1 });
          }}
          onContextMenu={(e) => e.preventDefault()}
        />
        {usable && (
          <textarea
            ref={keys}
            aria-label={`${shown.title || "The page"}. What you type goes to the page. F6 leaves it.`}
            autoCapitalize="off"
            autoComplete="off"
            autoCorrect="off"
            spellCheck={false}
            className={cx("peer absolute resize-none", composing ? "field z-10 w-auto! field-sizing-content shadow-pop" : "pointer-events-none size-px overflow-hidden border-0 p-0 opacity-0")}
            onKeyDown={(e) => key(e, true)}
            onKeyUp={(e) => key(e, false)}
            onInput={(e) => !(e.nativeEvent as InputEvent).isComposing && words(e.currentTarget)}
            onCompositionStart={() => setComposing(true)}
            onCompositionEnd={(e) => {
              setComposing(false);
              words(e.currentTarget);
            }}
            onPaste={(e) => {
              e.preventDefault();
              const text = e.clipboardData.getData("text/plain");
              if (text) page.act({ do: "text", text });
            }}
          />
        )}
        {box && usable && <span aria-hidden style={box} className={cx("pointer-events-none absolute hidden ring-2 ring-accent peer-focus:block", phone ? "rounded-[1.1rem]" : "ring-inset")} />}
        {box && spot && pointing && (
          <span aria-hidden style={{ left: box.left + spot.x * scale, top: box.top + spot.y * scale, width: spot.width * scale, height: spot.height * scale }} className="pointer-events-none absolute rounded-[3px] bg-accent/15 ring-2 ring-accent">
            <span className={cx("absolute left-0 max-w-64 truncate rounded-md bg-accent px-1.5 py-0.5 text-[0.75rem] font-medium whitespace-nowrap text-on", spot.y * scale > 30 ? "bottom-full mb-1" : "top-full mt-1")}>
              {spot.kind}
              {spot.name && ` "${spot.name}"`}
            </span>
          </span>
        )}
        {instead && <div className="absolute inset-0 overflow-y-auto bg-bg">{instead}</div>}
        {there && shown.asks && <AskOfPage key={shown.asks.kind + shown.asks.text} asks={shown.asks} site={siteOf(shown.url)} onAnswer={(yes, text) => void tell("answer", { yes, text }).then(toPage)} />}
        {there && (shown.leads || shown.note) && (
          <div className="absolute inset-x-3 bottom-3 z-10 flex flex-col gap-2">
            {shown.leads && (
              <Notice
                className="shadow-pop"
                action={
                  <span className="-my-0.5 flex shrink-0 gap-1">
                    <Button small onClick={() => go({ address: shown.leads })}>
                      Open it
                    </Button>
                    <IconButton small icon={X} label="Stay here" onClick={dismiss} />
                  </span>
                }
              >
                This link leads away from your computer, to {siteOf(shown.leads)}.
              </Notice>
            )}
            {shown.note && (
              <Notice className="shadow-pop" action={<IconButton small icon={X} label="Close" className="-my-1" onClick={dismiss} />}>
                {shown.note}
              </Notice>
            )}
          </div>
        )}
        {list && usable && <Choices key={`${list.x} ${list.y} ${list.entries.length}`} list={list} at={listAt()} onPick={pick} onClose={() => setList(null)} />}
      </div>
    </aside>
  );
}
