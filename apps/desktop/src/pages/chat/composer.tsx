import { ArrowUp, Crosshair, FileText, Paperclip, Square, X } from "lucide-react";
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { call, fileUrl, remove } from "../../lib/api";
import { drafts } from "../../lib/drafts";
import { join } from "../../lib/ear";
import { size } from "../../lib/format";
import { POINTED } from "../../lib/pane";
import { byTouch } from "../../lib/screen";
import type { Artifact, Settings } from "../../lib/types";
import { finish, heard, hold, mic, taken } from "../../lib/voice";
import { IconButton, TextArea, attempt, cx, toast } from "../../ui";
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

interface Props {
  /** The chat it belongs to, or "new". */
  place: string;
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
export function Composer({ place, busy, look, hint, onSend, onStop, beside, children }: Props) {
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
      className={cx("rounded-2xl border bg-raised shadow-card transition-colors focus-within:border-accent", over ? "border-accent bg-tint" : "border-strong")}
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
        placeholder={listens ? "Speak, and your words appear here" : hint}
        spellCheck
        value={shown}
        onChange={(e) => {
          const now = e.target.value;
          remember(e.target);
          // Whoever changes the words that were heard last makes them their own.
          const same = now.endsWith(coming);
          if (!same) taken(place);
          drafts.write(place, same ? now.slice(0, now.length - coming.length) : now);
        }}
        onSelect={(e) => remember(e.currentTarget)}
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
              data-tip={withCtrl ? "Send (Ctrl+Enter)" : "Send (Enter). Shift+Enter starts a new line."}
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
