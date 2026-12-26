// Ctrl+K: to every page, conversation and project, and through everything that was ever written.

import { CalendarClock, GraduationCap, MessageSquare, Search as Glass } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { PAGES } from "./app";
import { useData } from "./lib/data";
import { when } from "./lib/format";
import { go } from "./lib/route";
import { useProjects } from "./lib/state";
import type { Conversation } from "./lib/types";
import { type Icon, cx } from "./ui";

interface Hit {
  id: string;
  title: string;
  updated_at: number;
  n: number | null;
  piece: string;
}
interface Row {
  key: string;
  icon: Icon;
  title: string;
  note: string;
  to: string;
}

/** Every page, and what has a name of its own on one of them. */
const places = () => [
  ...PAGES.map((p) => ({ ...p, to: `/${p.id}` })),
  { id: "planned", name: "Planned jobs", icon: CalendarClock, to: "/runs/planned" },
  { id: "skills", name: "Skills", icon: GraduationCap, to: "/tools/skills" },
];

/** The engine marks the words it found with « and ». */
export function Found({ text }: { text: string }) {
  return text.split(/([«»])/).reduce<{ out: React.ReactNode[]; on: boolean }>(
    (a, part, i) => {
      if (part === "«") a.on = true;
      else if (part === "»") a.on = false;
      else a.out.push(a.on ? <mark key={i} className="rounded-sm bg-tint text-accent">{part}</mark> : part);
      return a;
    },
    { out: [], on: false },
  ).out;
}

export function Palette() {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setOpen((o) => !o);
      }
    };
    const show = () => setOpen(true);
    addEventListener("keydown", key);
    addEventListener("palette", show);
    return () => {
      removeEventListener("keydown", key);
      removeEventListener("palette", show);
    };
  }, []);
  return open ? <Box onClose={() => setOpen(false)} /> : null;
}

function Box({ onClose }: { onClose: () => void }) {
  const box = useRef<HTMLDialogElement>(null);
  const [text, setText] = useState("");
  const [asked, setAsked] = useState("");
  const [at, setAt] = useState(0);
  useEffect(() => {
    box.current?.showModal();
  }, []);
  useEffect(() => {
    const t = setTimeout(() => setAsked(text.trim()), 120);
    return () => clearTimeout(t);
  }, [text]);
  const recent = useData<Conversation[]>("/conversations", "conversations").data ?? [];
  const projects = useProjects().data ?? [];
  const hits = useData<Hit[]>(asked ? `/search?q=${encodeURIComponent(asked)}` : null).data ?? [];
  const w = text.trim().toLowerCase();
  const rows: Row[] = [
    ...places().filter((p) => w && p.name.toLowerCase().includes(w)).map((p) => ({ key: p.id, icon: p.icon, title: p.name, note: "Page", to: p.to })),
    ...projects.filter((p) => w && p.name.toLowerCase().includes(w)).map((p) => ({ key: p.id, icon: PAGES[1].icon, title: p.name, note: p.root, to: `/projects/${p.id}` })),
    ...(asked
      ? hits.map((h) => ({ key: h.id, icon: MessageSquare, title: h.title, note: h.piece || when(h.updated_at), to: `/chat/${h.id}${h.n ? `?at=${h.n}` : ""}` }))
      : recent.slice(0, 12).map((c) => ({ key: c.id, icon: MessageSquare, title: c.title, note: when(c.updated_at), to: `/chat/${c.id}` }))),
  ];
  const pick = (r: Row | undefined) => {
    if (!r) return;
    box.current?.close();
    go(r.to);
  };
  return (
    <dialog ref={box} aria-label="Search" onClose={onClose} onMouseDown={(e) => e.target === box.current && box.current?.close()} className="mx-auto mt-[12vh] w-150 max-w-[94vw] overflow-hidden rounded-2xl bg-raised shadow-pop outline-none">
      <div className="flex items-center gap-3 border-b border-line px-4">
        <Glass size={17} aria-hidden className="text-faint" />
        <input
          autoFocus
          spellCheck={false}
          value={text}
          placeholder="Search in conversations, or go to a page"
          aria-label="Search"
          role="combobox"
          aria-expanded
          aria-controls="palette-list"
          aria-activedescendant={rows[at] && `row-${rows[at].key}`}
          className="h-12 flex-1 bg-transparent text-base outline-none"
          onChange={(e) => {
            setText(e.target.value);
            setAt(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              setAt((a) => (rows.length ? (a + (e.key === "ArrowDown" ? 1 : rows.length - 1)) % rows.length : 0));
            } else if (e.key === "Enter") pick(rows[at]);
          }}
        />
      </div>
      <ul id="palette-list" role="listbox" aria-label="Results" className="max-h-[55vh] overflow-y-auto p-1.5">
        {rows.map((r, i) => (
          <li
            key={r.key}
            id={`row-${r.key}`}
            role="option"
            aria-selected={i === at}
            ref={(e) => {
              if (i === at) e?.scrollIntoView({ block: "nearest" });
            }}
            onMouseMove={() => setAt(i)}
            onClick={() => pick(r)}
            className={cx("flex cursor-pointer items-center gap-3 rounded-lg px-3 py-2", i === at && "bg-sunken")}
          >
            <r.icon size={16} aria-hidden className="shrink-0 text-faint" />
            <span className="min-w-0 flex-1">
              <span className="block truncate text-sm">{r.title}</span>
              <span className="block truncate text-[0.8125rem] text-faint">
                <Found text={r.note} />
              </span>
            </span>
          </li>
        ))}
        {!rows.length && <li className="px-3 py-8 text-center text-sm text-faint">Nothing was found.</li>}
      </ul>
    </dialog>
  );
}
