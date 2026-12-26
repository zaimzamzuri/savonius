import { ArrowUp, Crosshair, FileText, GraduationCap, Paperclip, Square, X } from "lucide-react";
import { type ReactNode, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { call, fileUrl, query, remove } from "../../lib/api";
import { drafts } from "../../lib/drafts";
import { join } from "../../lib/ear";
import { size } from "../../lib/format";
import { POINTED } from "../../lib/pane";
import { byTouch } from "../../lib/screen";
import { CTRL } from "../../lib/system";
import { type Usable, call as callSkill, fitting, typing, useSkills } from "../../lib/skills";
import type { Artifact, Settings } from "../../lib/types";
import { finish, heard, hold, mic, taken } from "../../lib/voice";
import { Badge, IconButton, Link, TextArea, attempt, cx, toast } from "../../ui";
import { Rotor } from "../../ui/rotor";

export function Picture({ id, alt, className }: { id: string; alt: string; className?: string }) {
  const [url, setUrl] = useState("");
  useEffect(() => {
    let on = true;
    fileUrl(id).then((u) => on && setUrl(u), () => {});
    return () => void (on = false);
  }, [id]);
  return url ? <img src={url} alt={alt} className={className} /> : <span className={cx("inline-block bg-sunken", className)} />;
}

/** Something on a page that the user points at. It goes along with a question like a file, but there is nothing in it to open. */
export function PointedAt({ name, children }: { name: string; children?: ReactNode }) {
  return (
    <span className="inline-flex h-9 max-w-full items-center gap-2 rounded-lg bg-tint pr-1 pl-2.5 text-[0.8125rem]" data-tip="What you point at on the page">
      <Crosshair size={15} aria-hidden className="shrink-0 text-accent" />
      <span className={cx("max-w-72 min-w-0 truncate", !children && "pr-1.5")}>{name}</span>
      {children}
    </span>
  );
}

/** The skill that a message calls, as it was at that moment. */
export function Called({ name }: { name: string }) {
  return (
    <span className="inline-flex h-9 max-w-full items-center gap-2 rounded-lg bg-tint px-2.5 text-[0.8125rem]" data-tip="The skill that was used for this">
      <GraduationCap size={15} aria-hidden className="shrink-0 text-accent" />
      <span className="max-w-72 min-w-0 truncate">{name}</span>
    </span>
  );
}

interface Callable {
  id: string;
  all: Usable[];
  at: number;
  /** So many of the project have no yes yet. */
  waiting: number;
  project: string | null;
  onAt: (at: number) => void;
  onPick: (name: string) => void;
}
/** What a "/" at the beginning of a message can call. */
export function Callable({ id, all, at, waiting, project, onAt, onPick }: Callable) {
  return (
    // The box keeps the focus, or the list would be gone before it is chosen from.
    <div onMouseDown={(e) => e.preventDefault()} className="absolute inset-x-0 bottom-full z-20 mb-2 max-h-64 overflow-y-auto rounded-xl border border-line bg-raised p-1.5 shadow-pop">
      <ul id={id} role="listbox" aria-label="Skills">
        {all.map((s, i) => (
          <li
            key={s.name}
            id={`${id}-${s.name}`}
            role="option"
            aria-selected={i === at}
            ref={(e) => {
              if (i === at) e?.scrollIntoView({ block: "nearest" });
            }}
            onMouseMove={() => onAt(i)}
            onClick={() => onPick(s.name)}
            className={cx("flex cursor-pointer items-center gap-3 rounded-lg px-2.5 py-1.5 text-sm touch:py-2.5", i === at && "bg-sunken")}
          >
            <span className="shrink-0 font-medium">/{s.name}</span>
            <span className="min-w-0 flex-1 truncate text-[0.8375rem] text-faint">{s.about}</span>
            {s.place && <Badge>project</Badge>}
          </li>
        ))}
      </ul>
      {waiting > 0 && (
        <p className="px-2.5 py-1.5 text-[0.8125rem] text-faint">
          {waiting === 1 ? "One skill in this project waits" : `${waiting} skills in this project wait`} for your yes. <Link to={`/projects/${project}`}>Look at {waiting === 1 ? "it" : "them"}</Link>
        </p>
      )}
    </div>
  );
}

interface Props {
  /** The chat it belongs to, or "new". */
  place: string;
  project: string | null;
  busy: boolean;
  look: Settings["look"];
  hint: string;
  /** Gives the chat that it went to. Null: it did not. */
  onSend: (text: string, files: string[]) => Promise<string | null>;
  onStop: () => void;
  /** Stands beside the button that sends. */
  beside?: ReactNode;
  children: ReactNode;
}
export function Composer({ place, project, busy, look, hint, onSend, onStop, beside, children }: Props) {
  const { text, files, came } = drafts.use(place);
  // Words from the microphone stand in the box at once, although they may still change.
  const coming = heard.use();
  const listens = mic.use() === "on";
  const shown = join(text, coming);
  const [sending, setSending] = useState(false);
  const [loading, setLoading] = useState(0);
  const [over, setOver] = useState(false);
  const area = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!byTouch()) area.current?.focus();
  }, [place, came]);
  /** Where the user is writing, if that is not the end. New words at the end must not take them away from there. */
  const caret = useRef<[number, number] | null>(null);
  const remember = (a: HTMLTextAreaElement) => {
    caret.current = a.selectionEnd < a.value.length ? [a.selectionStart, a.selectionEnd] : null;
  };
  useLayoutEffect(() => {
    const a = area.current;
    if (!a) return;
    if (!caret.current) a.scrollTop = a.scrollHeight;
    else if (a === document.activeElement) a.setSelectionRange(...caret.current);
  }, [coming]);

  // A "/" at the beginning calls a skill. While its name is typed, those that fit are shown.
  const [spot, setSpot] = useState(-1);
  const typed = spot < 0 || coming ? null : typing(shown.slice(0, spot));
  const names = typed !== null;
  const known = useSkills<{ skills: Usable[]; waiting: number }>(names ? `/skills/usable${query({ project_id: project })}` : null).data;
  const fits = names ? fitting(known?.skills ?? [], typed) : [];
  const [chosen, setChosen] = useState(0);
  const at = Math.min(chosen, fits.length - 1);
  const [shut, setShut] = useState(false);
  const listed = names && !shut && !!known && (fits.length > 0 || known.waiting > 0);
  const list = useId();
  useEffect(() => {
    if (!names) setShut(false);
  }, [names]);
  const lookAt = (a: HTMLTextAreaElement) => {
    remember(a);
    setSpot(a.selectionStart === a.selectionEnd ? a.selectionStart : -1);
  };
  const jump = useRef<number | null>(null);
  useLayoutEffect(() => {
    if (jump.current !== null) area.current?.setSelectionRange(jump.current, jump.current);
    jump.current = null;
  }, [text]);
  const pick = (name: string) => {
    const now = callSkill(shown, spot, name);
    jump.current = now.spot;
    setSpot(now.spot);
    drafts.write(place, now.text);
  };

  const add = async (list: Iterable<File>) => {
    for (const file of list) {
      if (file.size > 20 * 1024 * 1024) {
        toast(`${file.name} is too large.`, "bad", "A file may have up to 20 MB.");
        continue;
      }
      setLoading((n) => n + 1);
      const kept = await attempt(() => call<Artifact>("POST", `/files?name=${encodeURIComponent(file.name || "picture.png")}`, file));
      setLoading((n) => n - 1);
      if (kept) drafts.add(place, kept);
    }
  };
  const submit = async () => {
    if (busy || sending || loading || (!shown.trim() && !files.length)) return;
    setSending(true);
    // The last words may still have to be written down.
    await finish();
    const now = drafts.of(place);
    const to = now.text.trim() || now.files.length ? await onSend(now.text, now.files.map((f) => f.id)) : null;
    setSending(false);
    if (to) drafts.sent(place, now, to);
  };
  const withCtrl = look.send_with === "ctrl_enter";
  return (
    <div
      className={cx("relative rounded-2xl border bg-raised shadow-card transition-colors focus-within:border-accent", over ? "border-accent bg-tint" : "border-strong")}
      onDragOver={(e) => {
        if (!e.dataTransfer.types.includes("Files")) return;
        e.preventDefault();
        setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        setOver(false);
        void add(e.dataTransfer.files);
      }}
    >
      {listed && <Callable id={list} all={fits} at={at} waiting={known.waiting} project={project} onAt={setChosen} onPick={pick} />}
      {(files.length > 0 || loading > 0) && (
        <ul className="flex flex-wrap gap-2 px-3 pt-3">
          {files.map((f) => {
            const off = (
              <IconButton
                small
                icon={X}
                label={`Take ${f.name} off`}
                onClick={() => {
                  drafts.drop(place, f.id);
                  remove(`/files/${f.id}`).catch(() => {});
                }}
              />
            );
            if (f.mime === POINTED)
              return (
                <li key={f.id} className="flex max-w-full">
                  <PointedAt name={f.name}>{off}</PointedAt>
                </li>
              );
            return (
              <li key={f.id} className="flex items-center gap-2 rounded-lg bg-sunken py-1 pr-1 pl-1.5 text-[0.8125rem]">
                {f.mime.startsWith("image/") && f.mime !== "image/svg+xml" ? <Picture id={f.id} alt="" className="size-8 rounded-md object-cover" /> : <FileText size={16} aria-hidden className="ml-1 text-faint" />}
                <span className="max-w-44 truncate">{f.name}</span>
                <span className="text-faint">{size(f.size)}</span>
                {off}
              </li>
            );
          })}
          {loading > 0 && (
            <li className="flex items-center gap-2 px-2 text-[0.8125rem] text-faint">
              <Rotor size={15} turning /> Reading…
            </li>
          )}
        </ul>
      )}
      <TextArea
        ref={area}
        rows={1}
        most={320}
        aria-label="Message"
        aria-autocomplete="list"
        aria-controls={listed ? list : undefined}
        aria-activedescendant={listed && fits[at] ? `${list}-${fits[at].name}` : undefined}
        placeholder={listens ? "Speak, and your words appear here" : hint}
        spellCheck
        value={shown}
        onChange={(e) => {
          const now = e.target.value;
          lookAt(e.target);
          setChosen(0);
          // Whoever changes the words that were heard last makes them their own.
          const same = now.endsWith(coming);
          if (!same) taken(place);
          drafts.write(place, same ? now.slice(0, now.length - coming.length) : now);
        }}
        onSelect={(e) => lookAt(e.currentTarget)}
        onBlur={() => setSpot(-1)}
        // While somebody puts a sign together with several keys, nothing else may change in the box.
        onCompositionStart={() => {
          if (coming) drafts.write(place, shown);
          taken(place);
          hold(true);
        }}
        onCompositionEnd={() => hold(false)}
        onPaste={(e) => {
          if (!e.clipboardData.files.length) return;
          e.preventDefault();
          void add(e.clipboardData.files);
        }}
        onKeyDown={(e) => {
          if (listed && !e.nativeEvent.isComposing) {
            const step = { ArrowDown: 1, ArrowUp: fits.length - 1 }[e.key];
            // A name that stands there in full is sent as it is.
            const takes = fits[at] && !e.shiftKey && (e.key === "Tab" || (e.key === "Enter" && fits[at].name !== typed));
            if ((step !== undefined && fits.length) || takes || e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              if (takes) pick(fits[at].name);
              else if (step !== undefined) setChosen((at + step) % fits.length);
              else setShut(true);
              return;
            }
          }
          if (e.key !== "Enter" || e.nativeEvent.isComposing || e.shiftKey) return;
          // The keys on a screen have no Shift+Enter, so Enter begins a new line there and the button sends.
          if ((withCtrl || byTouch()) !== (e.ctrlKey || e.metaKey)) return;
          e.preventDefault();
          void submit();
        }}
        className="border-0! bg-transparent! px-4! pt-3! pb-1! text-[0.9375rem]! outline-none!"
      />
      <div className="flex flex-wrap items-center gap-0.5 px-2 pb-2">
        <IconButton small icon={Paperclip} label="Add files or pictures" onClick={() => picker.current?.click()} />
        <input
          ref={picker}
          type="file"
          multiple
          hidden
          onChange={(e) => {
            void add([...(e.target.files ?? [])]);
            e.target.value = "";
          }}
        />
        {children}
        <div className="ml-auto flex items-center gap-1.5">
          {beside}
          {busy ? (
            <button type="button" onClick={onStop} aria-label="Stop" data-tip="Stop" className="grid size-8 place-items-center rounded-full bg-text text-bg hover:opacity-85">
              <Square size={13} fill="currentColor" aria-hidden />
            </button>
          ) : (
            <button
              type="button"
              onClick={submit}
              disabled={sending || loading > 0 || (!shown.trim() && !files.length)}
              aria-label="Send"
              data-tip={withCtrl ? `Send (${CTRL}+Enter)` : "Send (Enter). Shift+Enter starts a new line."}
              className="grid size-8 place-items-center rounded-full bg-accent text-on hover:brightness-110 disabled:bg-sunken disabled:text-faint"
            >
              {sending ? <Rotor size={16} turning /> : <ArrowUp size={17} aria-hidden />}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
