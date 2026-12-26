// The building blocks of the window. They use what the browser already has: dialogs, popovers, selects.

import { AlertTriangle, Check, ChevronRight, Copy, Info, type LucideIcon, X } from "lucide-react";
import {
  type ComponentProps,
  type KeyboardEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useId,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { asProblem, type Problem } from "../lib/api";
import { store } from "../lib/data";
import { go } from "../lib/route";
import { Rotor } from "./rotor";

export type Icon = LucideIcon;
export const cx = (...parts: (string | false | null | undefined)[]) => parts.filter(Boolean).join(" ");

// Buttons ----------------------------------------------------------------------------------------

const KINDS = {
  main: "bg-accent text-on font-medium hover:brightness-110 active:brightness-95 disabled:bg-sunken disabled:text-faint disabled:brightness-100",
  plain: "bg-panel border border-strong hover:bg-sunken disabled:text-faint disabled:hover:bg-panel",
  quiet: "text-soft hover:text-text hover:bg-sunken disabled:text-faint disabled:hover:bg-transparent",
  bad: "bg-panel border border-strong text-bad hover:bg-bad-tint hover:border-bad disabled:text-faint disabled:hover:bg-panel",
};

export interface ButtonProps extends ComponentProps<"button"> {
  kind?: keyof typeof KINDS;
  small?: boolean;
  icon?: Icon;
  busy?: boolean;
  tip?: string;
}
export function Button({ kind = "plain", small, icon: Glyph, busy, tip, className, children, disabled, ...rest }: ButtonProps) {
  return (
    <button
      type="button"
      data-tip={tip}
      disabled={disabled || busy}
      className={cx(
        "inline-flex shrink-0 items-center justify-center rounded-lg whitespace-nowrap transition-colors select-none",
        small ? "h-7 gap-1.5 px-2.5 text-[0.8125rem]" : "h-9 gap-2 px-3.5 text-sm",
        KINDS[kind],
        className,
      )}
      {...rest}
    >
      {busy ? <Rotor size={small ? 13 : 15} turning /> : Glyph && <Glyph size={small ? 14 : 16} aria-hidden />}
      {children}
    </button>
  );
}

export function IconButton({ icon: Glyph, label, small, on, className, ...rest }: ComponentProps<"button"> & { icon: Icon; label: string; small?: boolean; on?: boolean }) {
  return (
    <button
      type="button"
      aria-label={label}
      data-tip={label}
      aria-pressed={on}
      className={cx(
        "inline-flex shrink-0 items-center justify-center rounded-lg transition-colors disabled:text-faint disabled:hover:bg-transparent",
        small ? "size-7" : "size-9",
        on ? "bg-tint text-accent" : "text-soft hover:bg-sunken hover:text-text",
        className,
      )}
      {...rest}
    >
      <Glyph size={small ? 15 : 17} aria-hidden />
    </button>
  );
}

/** A link inside the window. */
export function Link({ to, className, children, ...rest }: { to: string } & ComponentProps<"a">) {
  return (
    <a
      href={to}
      className={className}
      onClick={(e) => {
        if (e.ctrlKey || e.metaKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        go(to);
      }}
      {...rest}
    >
      {children}
    </a>
  );
}

export function CopyButton({ text, label = "Copy", small = true }: { text: string | (() => string); label?: string; small?: boolean }) {
  const [done, setDone] = useState(false);
  return (
    <IconButton
      small={small}
      icon={done ? Check : Copy}
      label={done ? "Copied" : label}
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(typeof text === "function" ? text() : text);
          setDone(true);
          setTimeout(() => setDone(false), 1500);
        } catch {
          toast("Copying is not allowed here.", "bad");
        }
      }}
    />
  );
}

// Fields -----------------------------------------------------------------------------------------

export function Field({ label, note, error, children, wide }: { label: string; note?: ReactNode; error?: string | null; wide?: boolean; children: (id: string) => ReactNode }) {
  const id = useId();
  return (
    <div className={cx("flex flex-col gap-1", wide && "col-span-full")}>
      <label htmlFor={id} className="text-[0.8125rem] font-medium">
        {label}
      </label>
      {children(id)}
      {error ? <p className="text-[0.8125rem] text-bad">{error}</p> : note && <p className="text-[0.8125rem] text-faint">{note}</p>}
    </div>
  );
}
export const Input = ({ className, ...rest }: ComponentProps<"input">) => <input spellCheck={false} className={cx("field", className)} {...rest} />;

/** Grows with its text. */
/** A box that is as high as its text. `field-sizing` in the styles does that, but the browser part of macOS 15 does not know it. */
export function TextArea({ className, most = 420, rows, style, ref, ...rest }: ComponentProps<"textarea"> & { most?: number }) {
  const box = useRef<HTMLTextAreaElement>(null);
  useImperativeHandle(ref, () => box.current!);
  useLayoutEffect(() => {
    if (!box.current || CSS.supports("field-sizing", "content")) return;
    const { style, offsetHeight, clientHeight } = box.current;
    style.height = "auto";
    style.height = `${box.current.scrollHeight + offsetHeight - clientHeight}px`;
  });
  return <textarea ref={box} className={cx("field resize-none", className)} style={{ maxHeight: most, minHeight: rows && `calc(${rows}lh + 1.1rem)`, ...style }} {...rest} />;
}

export function Select<T extends string>({ value, options, onPick, className, ...rest }: Omit<ComponentProps<"select">, "value"> & { value: T; options: [T, string][] | Record<T, string>; onPick: (v: T) => void }) {
  const all = Array.isArray(options) ? options : (Object.entries(options) as [T, string][]);
  return (
    <select className={cx("field", className)} value={value} onChange={(e) => onPick(e.target.value as T)} {...rest}>
      {all.map(([id, label]) => (
        <option key={id} value={id}>
          {label}
        </option>
      ))}
    </select>
  );
}

export function Switch({ on, onChange, label, note, disabled, hideLabel }: { on: boolean; onChange: (on: boolean) => void; label: string; note?: ReactNode; disabled?: boolean; hideLabel?: boolean }) {
  return (
    <label className="flex items-start gap-3">
      <input type="checkbox" role="switch" className="peer sr-only" checked={on} disabled={disabled} onChange={(e) => onChange(e.target.checked)} aria-label={hideLabel ? label : undefined} />
      <span
        aria-hidden
        className="mt-0.5 flex h-5 w-9 shrink-0 items-center rounded-full border border-faint bg-sunken p-0.5 transition-colors peer-disabled:opacity-60 peer-checked:border-accent peer-checked:bg-accent peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-accent [&>i]:size-3.5 [&>i]:rounded-full [&>i]:bg-soft [&>i]:transition-transform peer-checked:[&>i]:translate-x-4 peer-checked:[&>i]:bg-on"
      >
        <i />
      </span>
      {!hideLabel && (
        <span className="min-w-0">
          {/* The note often says why it cannot be changed, so it stays as easy to read as before. */}
          <span className={cx("block text-sm", disabled && "text-soft")}>{label}</span>
          {note && <span className="block text-[0.8125rem] text-faint">{note}</span>}
        </span>
      )}
    </label>
  );
}

export function Segments<T extends string>({ value, options, onPick, label }: { value: T; options: [T, string][]; onPick: (v: T) => void; label: string }) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex w-fit max-w-full flex-wrap rounded-lg bg-sunken p-0.5">
      {options.map(([id, text]) => (
        <button
          key={id}
          type="button"
          role="radio"
          aria-checked={value === id}
          onClick={() => onPick(id)}
          className={cx("h-7 rounded-md px-3 text-[0.8125rem] whitespace-nowrap transition-colors", value === id ? "bg-raised font-medium shadow-card" : "text-soft hover:text-text")}
        >
          {text}
        </button>
      ))}
    </div>
  );
}

export function Search({ value, onChange, placeholder, className }: { value: string; onChange: (v: string) => void; placeholder: string; className?: string }) {
  return (
    <div className={cx("relative", className)}>
      <input
        type="search"
        spellCheck={false}
        className="field [&::-webkit-search-cancel-button]:hidden"
        value={value}
        placeholder={placeholder}
        aria-label={placeholder}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => e.key === "Escape" && value && (e.stopPropagation(), onChange(""))}
      />
      {value && <IconButton small icon={X} label="Clear" className="absolute top-0.5 right-0.5" onClick={() => onChange("")} />}
    </div>
  );
}

// Things that open -------------------------------------------------------------------------------

type Side = "bottom" | "top";
interface PopProps {
  trigger: (p: { onClick: () => void; "aria-expanded": boolean; "aria-haspopup": "menu" | "dialog"; ref: (e: HTMLButtonElement | null) => void }) => ReactNode;
  children: (close: () => void) => ReactNode;
  side?: Side;
  align?: "start" | "end";
  role?: "menu" | "dialog";
  label: string;
  className?: string;
}
/** Opens next to its button, stays on the screen, and closes with Escape or a click beside it. */
export function Pop({ trigger, children, side = "bottom", align = "start", role = "dialog", label, className }: PopProps) {
  const button = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const place = useCallback(() => {
    const b = button.current?.getBoundingClientRect();
    const p = panel.current;
    if (!b || !p) return;
    const gap = 6;
    const below = innerHeight - b.bottom - gap - 8;
    const above = b.top - gap - 8;
    const down = side === "bottom" ? below >= Math.min(p.scrollHeight, 260) || below >= above : above < Math.min(p.scrollHeight, 260) && below > above;
    p.style.maxHeight = `${down ? below : above}px`;
    const height = Math.min(p.scrollHeight, down ? below : above);
    p.style.top = `${down ? b.bottom + gap : b.top - gap - height}px`;
    const left = align === "start" ? b.left : b.right - p.offsetWidth;
    p.style.left = `${Math.max(8, Math.min(left, innerWidth - p.offsetWidth - 8))}px`;
  }, [side, align]);
  useLayoutEffect(() => {
    if (!open) return;
    panel.current?.showPopover();
    place();
    const first = panel.current?.querySelector<HTMLElement>("[data-first], [role=menuitem]:not(:disabled), [role=option]");
    first?.focus({ preventScroll: true });
    addEventListener("resize", place);
    // A list that is still loading grows after it was opened.
    const watch = new ResizeObserver(place);
    if (panel.current?.firstElementChild) watch.observe(panel.current.firstElementChild);
    return () => {
      removeEventListener("resize", place);
      watch.disconnect();
    };
  }, [open, place]);
  const close = () => {
    panel.current?.hidePopover();
    button.current?.focus({ preventScroll: true });
  };
  return (
    <>
      {trigger({ onClick: () => (open ? close() : setOpen(true)), "aria-expanded": open, "aria-haspopup": role, ref: (e) => void (button.current = e) })}
      {open && (
        <div
          ref={panel}
          popover="auto"
          role={role}
          aria-label={label}
          className={cx("overflow-y-auto", className)}
          onToggle={(e) => (e as unknown as ToggleEvent).newState === "closed" && setOpen(false)}
          onKeyDown={(e) => {
            // The browser gives the focus back to what had it. On a Mac that is not the button: a click there does not focus it.
            if (e.key === "Escape") button.current?.focus({ preventScroll: true });
            else if (role === "menu") arrows(e);
          }}
        >
          {children(close)}
        </div>
      )}
    </>
  );
}

/** Up and down move through a list, as in every menu. */
export function arrows(e: KeyboardEvent<HTMLElement>) {
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
  const all = [...e.currentTarget.querySelectorAll<HTMLElement>("[role=menuitem]:not(:disabled), [role=menuitemradio]:not(:disabled), [role=option]:not([aria-disabled=true])")];
  if (!all.length) return;
  e.preventDefault();
  const at = all.indexOf(document.activeElement as HTMLElement);
  const next = e.key === "Home" ? 0 : e.key === "End" ? all.length - 1 : (at + (e.key === "ArrowDown" ? 1 : -1) + all.length) % all.length;
  all[next]?.focus();
}

export interface Item {
  label: string;
  icon?: Icon;
  note?: string;
  checked?: boolean;
  bad?: boolean;
  disabled?: boolean;
  line?: boolean;
  pick: () => void;
}
export function Menu({ items, close, className }: { items: (Item | false | null | undefined)[]; close: () => void; className?: string }) {
  return (
    <div className={cx("min-w-48 p-1.5", className)}>
      {items.map(
        (i) =>
          i && (
            <button
              key={i.label}
              type="button"
              role="menuitem"
              disabled={i.disabled}
              onClick={() => {
                close();
                i.pick();
              }}
              className={cx(
                "flex w-full items-center gap-2.5 rounded-md px-2.5 py-1.5 text-left text-sm focus:bg-sunken focus:outline-none enabled:hover:bg-sunken disabled:text-faint",
                i.bad && "text-bad",
                i.line && "mt-1.5 before:absolute before:inset-x-1.5 before:-mt-9 before:border-t before:border-line",
              )}
            >
              {i.icon && <i.icon size={15} aria-hidden className={i.bad ? "" : "text-faint"} />}
              <span className="min-w-0 flex-1">
                <span className="block">{i.label}</span>
                {i.note && <span className="block text-[0.8rem] text-faint">{i.note}</span>}
              </span>
              {i.checked && <Check size={15} className="text-accent" aria-label="chosen" />}
            </button>
          ),
      )}
    </div>
  );
}

export function Dialog({ title, onClose, children, footer, width = "34rem" }: { title: ReactNode; onClose: () => void; children: ReactNode; footer?: ReactNode; width?: string }) {
  const box = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => {
    const d = box.current;
    if (!d || d.open) return;
    d.showModal();
    // Where a person would start: what is marked, or the first field. Never the cross in the corner.
    (d.querySelector<HTMLElement>("[data-first]") ?? d.querySelector<HTMLElement>("[data-body] :is(input,textarea,select):not(:disabled)") ?? d).focus();
  }, []);
  return (
    <dialog
      ref={box}
      tabIndex={-1}
      aria-labelledby={id}
      onClose={onClose}
      onMouseDown={(e) => e.target === box.current && box.current?.close()}
      style={{ width }}
      className="m-auto max-h-[min(50rem,92vh)] max-w-[94vw] flex-col overflow-hidden rounded-2xl bg-raised shadow-pop outline-none open:flex"
    >
      <header className="flex items-center gap-3 border-b border-line py-3 pr-3 pl-5">
        <h2 id={id} className="min-w-0 flex-1 truncate text-base">
          {title}
        </h2>
        <IconButton small icon={X} label="Close" onClick={() => box.current?.close()} />
      </header>
      <div data-body className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
        {children}
      </div>
      {footer && <footer className="flex flex-wrap items-center justify-end gap-2 border-t border-line px-5 py-3">{footer}</footer>}
    </dialog>
  );
}

interface Asking {
  title: string;
  text?: ReactNode;
  yes: string;
  bad?: boolean;
  /** Asks for a line of text as well, with this one to start from. */
  value?: string;
  field?: string;
  /** Something that can happen as well. The answer is ALSO if it is wanted. */
  also?: string;
  answer: (v: string | null) => void;
}
export const ALSO = "also";
const asking = store<Asking | null>(null);
/** Asks first. Null is no; without a field, any text is yes. */
export const ask = (q: Omit<Asking, "answer">) => new Promise<string | null>((answer) => asking.set({ ...q, answer }));

export function AskHost() {
  const q = asking.use();
  return q && <AskBox key={q.title} q={q} />;
}
function AskBox({ q }: { q: Asking }) {
  const [value, setValue] = useState(q.value ?? "");
  const [also, setAlso] = useState(false);
  const end = (v: string | null) => {
    if (asking.get() !== q) return;
    asking.set(null);
    q.answer(v);
  };
  return (
    <Dialog
      title={q.title}
      width="27rem"
      onClose={() => end(null)}
      footer={
        <>
          <Button kind="quiet" data-first={q.field === undefined && q.bad ? "" : undefined} onClick={() => end(null)}>
            Cancel
          </Button>
          <Button kind={q.bad ? "bad" : "main"} data-first={q.field === undefined && !q.bad ? "" : undefined} disabled={q.field !== undefined && !value.trim()} onClick={() => end(also ? ALSO : value)}>
            {q.yes}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3 text-sm">
        {q.text && <div className="text-soft">{q.text}</div>}
        {q.also && <Switch on={also} onChange={setAlso} label={q.also} />}
        {q.field !== undefined && (
          <Field label={q.field}>
            {(id) => (
              <Input id={id} value={value} autoFocus onFocus={(e) => e.target.select()} onChange={(e) => setValue(e.target.value)} onKeyDown={(e) => e.key === "Enter" && value.trim() && end(value)} />
            )}
          </Field>
        )}
      </div>
    </Dialog>
  );
}

// Messages ---------------------------------------------------------------------------------------

interface Toast {
  id: number;
  text: string;
  more: string;
  kind: "good" | "bad";
}
const toasts = store<Toast[]>([]);
let toastId = 0;
export function toast(text: string, kind: Toast["kind"] = "good", more = "", ms = kind === "bad" ? 9000 : 3500) {
  const id = ++toastId;
  toasts.set((all) => [...all.filter((t) => t.text !== text), { id, text, more, kind }].slice(-4));
  setTimeout(() => toasts.set((all) => all.filter((t) => t.id !== id)), ms);
}
/** Shows what went wrong. For the end of every call that a button starts. */
export function fail(e: unknown) {
  const p = asProblem(e);
  toast(p.message, "bad", p.advice);
}
/** Runs what a button does, and shows the reason if it fails. */
export async function attempt<T>(work: () => Promise<T>, done?: string): Promise<T | undefined> {
  try {
    const result = await work();
    if (done) toast(done);
    return result;
  } catch (e) {
    fail(e);
    return undefined;
  }
}
/** On the right, below the head of the page. Further down it would lie on the button that sends a question. */
export function ToastHost() {
  const all = toasts.use();
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // Above everything, open dialogs included.
    box.current?.hidePopover();
    if (all.length) box.current?.showPopover();
  }, [all]);
  return (
    <div ref={box} popover="manual" role="status" aria-live="polite" className="fixed top-14 right-3 bg-transparent shadow-none">
      <div className="flex w-88 max-w-[calc(100vw-1.5rem)] flex-col gap-2 p-1">
        {all.map((t) => (
          <div key={t.id} className="flex animate-in items-start gap-2.5 rounded-xl bg-raised px-3.5 py-2.5 text-sm shadow-pop">
            {t.kind === "bad" ? <AlertTriangle size={16} className="mt-0.5 shrink-0 text-bad" /> : <Check size={16} className="mt-0.5 shrink-0 text-good" />}
            <div className="min-w-0 flex-1 wrap-anywhere">
              {t.text}
              {t.more && <div className="text-[0.8125rem] text-soft">{t.more}</div>}
            </div>
            <IconButton small icon={X} label="Close" className="-mr-1.5" onClick={() => toasts.set((l) => l.filter((x) => x.id !== t.id))} />
          </div>
        ))}
      </div>
    </div>
  );
}

const TONES = {
  info: "bg-sunken text-text [&>svg]:text-soft",
  good: "bg-good-tint text-text [&>svg]:text-good",
  warn: "bg-warn-tint text-text [&>svg]:text-warn",
  bad: "bg-bad-tint text-text [&>svg]:text-bad",
};
export function Notice({ tone = "info", children, action, className }: { tone?: keyof typeof TONES; children: ReactNode; action?: ReactNode; className?: string }) {
  const Glyph = tone === "info" || tone === "good" ? Info : AlertTriangle;
  return (
    // Where the words would become a narrow column beside the buttons, these go below.
    <div className={cx("flex flex-wrap items-start justify-end gap-x-2.5 gap-y-2 rounded-xl px-3.5 py-2.5 text-sm", TONES[tone], className)}>
      <Glyph size={16} aria-hidden className="mt-0.5 shrink-0" />
      <div className="min-w-0 shrink grow basis-48 wrap-anywhere">{children}</div>
      {action}
    </div>
  );
}
export function Trouble({ error, retry }: { error: Problem; retry?: () => void }) {
  return (
    <Notice
      tone="bad"
      action={
        retry && (
          <Button small onClick={retry}>
            Try again
          </Button>
        )
      }
    >
      {error.message}
      {error.advice && <div className="text-soft">{error.advice}</div>}
    </Notice>
  );
}

// Small things -----------------------------------------------------------------------------------

const BADGES = {
  plain: "bg-sunken text-soft",
  accent: "bg-tint text-accent",
  good: "bg-good-tint text-good",
  warn: "bg-warn-tint text-warn",
  bad: "bg-bad-tint text-bad",
};
export type Tone = keyof typeof BADGES;
export function Badge({ tone = "plain", children, tip, icon: Glyph }: { tone?: Tone; children: ReactNode; tip?: string; icon?: Icon }) {
  return (
    <span data-tip={tip} tabIndex={tip ? 0 : undefined} className={cx("inline-flex h-5 shrink-0 items-center gap-1 rounded-md px-1.5 text-[0.75rem] font-medium whitespace-nowrap", BADGES[tone])}>
      {Glyph && <Glyph size={12} aria-hidden />}
      {children}
    </span>
  );
}
export function Dot({ tone, pulse, label }: { tone: Tone; pulse?: boolean; label?: string }) {
  const colour = { plain: "bg-faint", accent: "bg-accent", good: "bg-good", warn: "bg-warn", bad: "bg-bad" }[tone];
  return <span role={label ? "img" : undefined} aria-label={label} data-tip={label} className={cx("inline-block size-2 shrink-0 rounded-full", colour, pulse && "pulse")} />;
}
export const Kbd = ({ children }: { children: ReactNode }) => <kbd className="rounded border border-line bg-sunken px-1 text-[0.72rem] text-soft">{children}</kbd>;

/** How much is left. The number stands next to it, so the colour is never the only sign. */
export function Meter({ left, label, className }: { left: number | null; label: string; className?: string }) {
  const part = left === null ? 0 : Math.max(0, Math.min(1, left));
  return (
    <span role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={left === null ? undefined : Math.round(part * 100)} aria-valuetext={left === null ? "not known" : undefined} className={cx("block h-1.5 overflow-hidden rounded-full bg-sunken", className)}>
      <span className={cx("block h-full rounded-full", part <= 0.1 ? "bg-bad" : part <= 0.3 ? "bg-warn" : "bg-accent")} style={{ width: `${part * 100}%` }} />
    </span>
  );
}

/** How far something is. The number stands beside it. */
export function Bar({ done, all, label, className }: { done: number; all: number; label: string; className?: string }) {
  const part = all > 0 ? Math.max(0, Math.min(1, done / all)) : 0;
  return (
    <span role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(part * 100)} className={cx("block h-1.5 overflow-hidden rounded-full bg-sunken", className)}>
      <span className="block h-full rounded-full bg-accent transition-[width]" style={{ width: `${part * 100}%` }} />
    </span>
  );
}

export function Empty({ icon: Glyph, title, children, action }: { icon?: Icon; title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="mx-auto flex max-w-md flex-col items-center gap-2 px-6 py-14 text-center">
      {Glyph && <Glyph size={28} strokeWidth={1.5} aria-hidden className="mb-1 text-faint" />}
      <h3 className="text-base">{title}</h3>
      {children && <div className="text-sm text-soft">{children}</div>}
      {action && <div className="mt-3 flex flex-wrap justify-center gap-2">{action}</div>}
    </div>
  );
}
export const Loading = ({ label = "Loading" }: { label?: string }) => (
  <div role="status" aria-label={label} className="flex justify-center py-14 text-faint">
    <Rotor size={26} turning />
  </div>
);

export function Card({ children, className }: { children: ReactNode; className?: string }) {
  return <section className={cx("rounded-xl border border-line bg-panel shadow-card", className)}>{children}</section>;
}
/** The frame every page but the chat has. */
export function Page({ title, about, actions, children, wide }: { title: string; about?: ReactNode; actions?: ReactNode; children: ReactNode; wide?: boolean }) {
  return (
    <main className="min-w-0 flex-1 overflow-y-auto">
      <div className={cx("mx-auto flex flex-col gap-5 px-4 pt-5 pb-14 sm:px-7 sm:pt-6", wide ? "max-w-[92rem]" : "max-w-5xl")}>
        <header className="flex flex-wrap items-end gap-x-6 gap-y-3">
          <div className="min-w-0 shrink grow basis-60">
            <h1 className="text-2xl">{title}</h1>
            {about && <p className="mt-1 max-w-2xl text-sm text-soft">{about}</p>}
          </div>
          {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
        </header>
        {children}
      </div>
    </main>
  );
}

export function Fold({ title, children, open = false, note }: { title: ReactNode; note?: ReactNode; children: ReactNode; open?: boolean }) {
  return (
    <details open={open} className="group">
      <summary className="-mx-1.5 flex items-center gap-1.5 rounded-md px-1.5 py-1 text-sm font-medium hover:bg-sunken">
        <ChevronRight size={14} aria-hidden className="text-faint transition-transform group-open:rotate-90" />
        <span className="min-w-0 flex-1 truncate">{title}</span>
        {note && <span className="text-[0.8125rem] font-normal text-faint">{note}</span>}
      </summary>
      <div className="pt-1 pb-2 pl-5">{children}</div>
    </details>
  );
}

export function Tabs<T extends string>({ value, options, onPick }: { value: T; options: [T, string][]; onPick: (v: T) => void }) {
  const row = useRef<HTMLDivElement>(null);
  // On a phone the row can be longer than the screen. The chosen one is always in sight.
  useLayoutEffect(() => {
    const chosen = row.current?.querySelector<HTMLElement>("[aria-selected=true]");
    if (chosen) row.current!.scrollLeft = chosen.offsetLeft - (row.current!.clientWidth - chosen.offsetWidth) / 2;
  }, [value]);
  return (
    <div ref={row} role="tablist" className="relative flex gap-5 overflow-x-auto shadow-[inset_0_-1px_var(--line)] [scrollbar-width:none]">
      {options.map(([id, text]) => (
        <button
          key={id}
          type="button"
          role="tab"
          aria-selected={id === value}
          onClick={() => onPick(id)}
          className={cx("h-9 shrink-0 border-b-2 text-sm whitespace-nowrap transition-colors", id === value ? "border-accent font-medium" : "border-transparent text-soft hover:text-text")}
        >
          {text}
        </button>
      ))}
    </div>
  );
}

/** One small box with a word of help, for everything that has a data-tip. */
export function TipHost() {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const tip = box.current!;
    let timer = 0;
    let on: Element | null = null;
    const hide = () => {
      clearTimeout(timer);
      watch.disconnect();
      on = null;
      if (tip.matches(":popover-open")) tip.hidePopover();
    };
    const put = () => {
      const text = on?.getAttribute("data-tip");
      if (!on?.isConnected || !text) return hide();
      tip.textContent = text;
      if (!tip.matches(":popover-open")) tip.showPopover();
      const r = on.getBoundingClientRect();
      const top = r.bottom + 6 + tip.offsetHeight < innerHeight ? r.bottom + 6 : r.top - 6 - tip.offsetHeight;
      tip.style.top = `${top}px`;
      tip.style.left = `${Math.max(6, Math.min(r.left + r.width / 2 - tip.offsetWidth / 2, innerWidth - tip.offsetWidth - 6))}px`;
    };
    // What a button does may change while the mouse rests on it.
    const watch = new MutationObserver(() => tip.matches(":popover-open") && put());
    const show = (target: EventTarget | null, wait: number) => {
      const el = target instanceof Element ? target.closest("[data-tip]") : null;
      if (el === on) return;
      hide();
      if (!el) return;
      on = el;
      watch.observe(el, { attributeFilter: ["data-tip"] });
      timer = window.setTimeout(put, wait);
    };
    const over = (e: PointerEvent) => e.pointerType !== "touch" && show(e.target, 450);
    // A finger cannot rest on something. It taps, and what does nothing else then says its word.
    const tap = (e: PointerEvent) => e.pointerType === "touch" && e.target instanceof Element && !e.target.closest("button, a, label, summary") && show(e.target, 0);
    const focus = (e: Event) => e.target instanceof Element && e.target.matches(":focus-visible") && show(e.target, 100);
    const key = (e: globalThis.KeyboardEvent) => e.key === "Escape" && hide();
    document.addEventListener("pointerover", over);
    document.addEventListener("pointerup", tap);
    document.addEventListener("focusin", focus);
    document.addEventListener("focusout", hide);
    document.addEventListener("pointerdown", hide, true);
    document.addEventListener("keydown", key);
    addEventListener("scroll", hide, true);
    return () => {
      hide();
      document.removeEventListener("pointerover", over);
      document.removeEventListener("pointerup", tap);
      document.removeEventListener("focusin", focus);
      document.removeEventListener("focusout", hide);
      document.removeEventListener("pointerdown", hide, true);
      document.removeEventListener("keydown", key);
      removeEventListener("scroll", hide, true);
    };
  }, []);
  return <div ref={box} popover="manual" role="tooltip" className="tip" />;
}
