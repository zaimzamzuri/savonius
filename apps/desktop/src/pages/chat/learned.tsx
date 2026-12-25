// What was written down for later chats, right below the answer it comes from.

import { Brain, Check, ChevronRight, Trash2 } from "lucide-react";
import { useState } from "react";
import { drop, keep, kindOf, learnedText } from "../../lib/brain";
import type { Note } from "../../lib/types";
import { Badge, Button, IconButton, Link, attempt, cx } from "../../ui";

export function Learned({ notes }: { notes: Note[] }) {
  const [open, setOpen] = useState(false);
  if (!notes.length) return null;
  const waiting = notes.some((n) => n.state === "waiting");
  return (
    <div className="-mx-2">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex items-center gap-2 rounded-lg px-2 py-1 text-left text-[0.8375rem] text-soft hover:bg-sunken">
        <Brain size={14} aria-hidden className={cx("shrink-0", waiting ? "text-warn" : "text-faint")} />
        {learnedText(notes)}
        <ChevronRight size={13} aria-hidden className={cx("shrink-0 text-faint transition-transform", open && "rotate-90")} />
      </button>
      {open && (
        <ul className="flex flex-col gap-2 py-1.5 pr-2 pl-8 text-[0.8375rem]">
          {notes.map((n) => (
            <li key={n.id} className="flex flex-wrap items-start gap-x-2.5 gap-y-1">
              <Badge tone={kindOf(n)[1]}>{kindOf(n)[0]}</Badge>
              <div className="min-w-40 flex-1">
                <p className={cx("wrap-anywhere", n.state === "off" && "text-faint")}>{n.text}</p>
                {n.state === "waiting" && n.why && <p className="text-[0.8rem] text-faint">{n.why}</p>}
                {n.state === "off" && <p className="text-[0.8rem] text-faint">Switched off.</p>}
              </div>
              <span className="ml-auto flex items-center gap-1">
                {n.state === "waiting" && (
                  <Button small icon={Check} onClick={() => attempt(() => keep([n.id]))}>
                    Keep
                  </Button>
                )}
                <IconButton small icon={Trash2} label="Delete this note" onClick={() => attempt(() => drop([n.id]), "Deleted.")} />
              </span>
            </li>
          ))}
          <li>
            <Link to="/brain" className="text-[0.8rem]">
              All notes
            </Link>
          </li>
        </ul>
      )}
    </div>
  );
}
