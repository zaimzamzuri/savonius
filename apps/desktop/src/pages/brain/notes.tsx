// The list of notes: on the page of the Brain, in a project, and those that wait for a yes.

import { Check, Lock, LockOpen, Pencil, Pin, Plus, Power, PowerOff, Trash2 } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { patch, post, query, remove } from "../../lib/api";
import { KIND_LIST, drop, keep, kindOf } from "../../lib/brain";
import { useData } from "../../lib/data";
import { plural, when } from "../../lib/format";
import { useProjects } from "../../lib/state";
import type { BrainPage, Note } from "../../lib/types";
import { Badge, Button, Card, Dialog, Empty, Field, IconButton, Link, Loading, Search, Select, Switch, TextArea, Trouble, ask, attempt, cx } from "../../ui";

type Listed = Note & { talk?: string | null };

/** Who wrote it, and where it comes from. */
function Origin({ n, place }: { n: Listed; place?: ReactNode }) {
  const chat = n.conversation_id && n.talk ? <Link to={`/chat/${n.conversation_id}`}>{n.talk}</Link> : null;
  const who = n.source === "learned" ? <>learned{chat && <> in {chat}</>}</> : n.source === "agent" ? <>written by a model{chat && <> in {chat}</>}</> : "yours";
  return (
    <p className="text-[0.78rem] text-faint">
      {place && <>{place} · </>}
      {who} · {when(n.updated_at)}
    </p>
  );
}

export function NoteLine({ n, place, onEdit }: { n: Listed; place?: ReactNode; onEdit: (n: Listed) => void }) {
  const [word, tone] = kindOf(n);
  const change = (what: Partial<Note>) => attempt(() => patch(`/notes/${n.id}`, what));
  const off = n.state === "off";
  return (
    <Card className="flex flex-wrap items-start gap-x-3 gap-y-1 px-3.5 py-2.5">
      <Badge tone={off ? "plain" : tone}>{word}</Badge>
      <div className="min-w-48 flex-1">
        <p className={cx("text-sm wrap-anywhere whitespace-pre-wrap", off && "text-soft")}>{n.text}</p>
        <Origin n={n} place={place} />
        {n.state === "waiting" && <p className="text-[0.8125rem] text-warn">{n.why ?? "It waits for your OK."}</p>}
        {off && <p className="text-[0.8125rem] text-faint">Switched off. No model gets it, and it is not learned again.</p>}
      </div>
      <span className="ml-auto flex">
        {n.state === "waiting" ? (
          <IconButton small icon={Check} label="Keep it" onClick={() => attempt(() => keep([n.id]))} />
        ) : (
          <>
            <IconButton small icon={Pin} label={n.pinned ? "It goes along with every question. Click to send it only when it fits." : "Send along with every question"} on={n.pinned} disabled={off} onClick={() => change({ pinned: !n.pinned })} />
            <IconButton small icon={n.private ? Lock : LockOpen} label={n.private ? "Private: only models on your own PCs get it. Click to let others have it." : "Make it private: only models on your own PCs get it"} on={n.private} onClick={() => change({ private: !n.private })} />
            <IconButton small icon={off ? Power : PowerOff} label={off ? "Switch it on again" : "Switch it off"} onClick={() => change({ state: off ? "on" : "off" })} />
          </>
        )}
        <IconButton small icon={Pencil} label="Change" onClick={() => onEdit(n)} />
        <IconButton small icon={Trash2} label="Delete" onClick={() => attempt(() => remove(`/notes/${n.id}`), "Deleted.")} />
      </span>
    </Card>
  );
}

/** What was learned from something that others wrote. Nobody gets it before the user has read it. */
export function Waiting({ notes, place }: { notes: Listed[]; place: (n: Listed) => ReactNode }) {
  const [editing, setEditing] = useState<Listed | null>(null);
  if (!notes.length) return null;
  const ids = notes.map((n) => n.id);
  return (
    <section aria-label="Notes that wait for you" className="flex flex-col gap-3 rounded-xl border border-warn/50 bg-warn/6 p-4">
      <div className="flex flex-wrap items-start gap-3">
        <div className="min-w-56 flex-1">
          <h2 className="text-base">{notes.length === 1 ? "1 note waits for your OK" : `${notes.length} notes wait for your OK`}</h2>
          <p className="text-sm text-soft">They come from chats in which something from elsewhere was read, such as a web page. That can hide instructions, so no model gets them before you have looked.</p>
        </div>
        {notes.length > 1 && (
          <span className="flex gap-2">
            <Button small icon={Check} onClick={() => attempt(() => keep(ids), "All of them are kept.")}>
              Keep all
            </Button>
            <Button
              small
              kind="quiet"
              onClick={async () => {
                if ((await ask({ title: `Delete these ${notes.length} notes?`, text: "The chats they come from stay.", yes: "Delete", bad: true })) !== null) await attempt(() => drop(ids), "Deleted.");
              }}
            >
              Delete all
            </Button>
          </span>
        )}
      </div>
      <ul className="flex flex-col gap-2">
        {notes.map((n) => (
          <li key={n.id}>
            <Card className="flex flex-wrap items-start gap-x-3 gap-y-2 px-3.5 py-2.5">
              <Badge tone={kindOf(n)[1]}>{kindOf(n)[0]}</Badge>
              <div className="min-w-48 flex-1">
                <p className="text-sm wrap-anywhere whitespace-pre-wrap">{n.text}</p>
                <Origin n={n} place={place(n)} />
                {n.why && <p className="text-[0.8125rem] text-soft">{n.why}</p>}
                {n.instead_of && <p className="text-[0.8125rem] text-soft">It takes the place of an older note that says something else.</p>}
              </div>
              <span className="ml-auto flex items-center gap-1.5">
                <Button small icon={Check} onClick={() => attempt(() => keep([n.id]))}>
                  Keep
                </Button>
                <IconButton small icon={Pencil} label="Change and keep" onClick={() => setEditing(n)} />
                <IconButton small icon={Trash2} label="Delete" onClick={() => attempt(() => drop([n.id]))} />
              </span>
            </Card>
          </li>
        ))}
      </ul>
      {editing && <EditNote note={editing} onClose={() => setEditing(null)} />}
    </section>
  );
}

const EVERYWHERE = "";
/** A new note, or one that is changed. What the user has worded is their own, so it counts at once. */
export function EditNote({ note, project, onClose }: { note?: Listed; project?: string | null; onClose: () => void }) {
  const projects = useProjects().data ?? [];
  const [text, setText] = useState(note?.text ?? "");
  const [kind, setKind] = useState(note?.kind ?? "note");
  const [where, setWhere] = useState(note ? (note.project_id ?? EVERYWHERE) : (project ?? EVERYWHERE));
  const [secret, setSecret] = useState(note?.private ?? false);
  const [pinned, setPinned] = useState(note?.pinned ?? false);
  const save = async () => {
    const what = { text, kind, project_id: where, private: secret, pinned };
    const state = note?.state === "waiting" ? { state: "on" } : {};
    const done = await attempt(() => (note ? patch(`/notes/${note.id}`, { ...what, ...state }) : post("/notes", what)).then(() => true));
    if (done) onClose();
  };
  return (
    <Dialog
      title={note ? "Change the note" : "New note"}
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" disabled={!text.trim()} onClick={save}>
            {note?.state === "waiting" ? "Keep it like this" : "Save"}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label="What to remember" note="One or two sentences. Longer texts belong in a file of a project.">
          {(id) => <TextArea id={id} data-first="" rows={3} maxLength={2_000} value={text} placeholder="For example: Prices are always shown with tax." onChange={(e) => setText(e.target.value)} />}
        </Field>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="Where it holds">
            {(id) => <Select id={id} value={where} options={[[EVERYWHERE, "Everywhere"], ...projects.filter((p) => !p.archived || p.id === where).map((p): [string, string] => [p.id, p.name])]} onPick={setWhere} />}
          </Field>
          <Field label="Kind">{(id) => <Select id={id} value={kind} options={KIND_LIST} onPick={setKind} />}</Field>
        </div>
        <Switch on={pinned} onChange={setPinned} label="Send it along with every question" note="Otherwise it goes along when it fits." />
        <Switch on={secret} onChange={setSecret} label="Private" note="Only models on your own PCs get it. A chat that uses it stays with them." />
      </div>
    </Dialog>
  );
}

const SHOW: [string, string][] = [
  ["", "All notes"],
  ["learned", "Learned by itself"],
  ["agent", "Written by models"],
  ["you", "Written by you"],
  ["private", "Private"],
  ["off", "Switched off"],
];
const STEP = 100;

/** `project`: only the notes of this one. Left out: all of them, with a choice. */
export function NoteList({ project }: { project?: string }) {
  const projects = useProjects().data ?? [];
  const [words, setWords] = useState("");
  const [typed, setTyped] = useState("");
  const [place, setPlace] = useState("all");
  const [show, setShow] = useState("");
  const [most, setMost] = useState(STEP);
  const [editing, setEditing] = useState<Listed | "new" | null>(null);
  useEffect(() => {
    const t = setTimeout(() => setWords(typed.trim()), 200);
    return () => clearTimeout(t);
  }, [typed]);
  const where = project ?? (place === "all" ? null : place === "none" ? "" : place);
  const only = show === "private" ? { private: true } : show === "off" ? { state: "off" } : { source: show || null };
  const { data, error, reload } = useData<BrainPage>(`/brain${query({ project_id: where, words: words || null, limit: most, settled: true, ...only })}`, "notes");
  const waiting = useData<BrainPage>(`/brain${query({ project_id: project, state: "waiting", limit: 200 })}`, "notes").data?.notes ?? [];
  const names = new Map(projects.map((p) => [p.id, p.name]));
  const placeOf = (n: Listed) => (project ? null : n.project_id ? <Link to={`/projects/${n.project_id}/notes`}>{names.get(n.project_id) ?? "A project"}</Link> : "Everywhere");
  const notes = data?.notes ?? [];
  const of = (id: string | null) => data?.counts.find((c) => c.project_id === id)?.notes ?? 0;
  const places: [string, string][] = [
    ["all", "All places"],
    ["none", `Everywhere (${of(null)})`],
    ...projects.filter((p) => of(p.id) > 0).map((p): [string, string] => [p.id, `${p.name} (${of(p.id)})`]),
  ];
  return (
    <div className="flex min-w-0 flex-col gap-4">
      <Waiting notes={waiting} place={placeOf} />
      <div className="flex flex-wrap items-center gap-2">
        <Search className="min-w-40 flex-1" value={typed} onChange={setTyped} placeholder="Search in the notes" />
        {!project && <Select aria-label="Where they hold" className="w-auto!" value={place} options={places} onPick={setPlace} />}
        <Select aria-label="Which ones" className="w-auto!" value={show} options={SHOW} onPick={setShow} />
        <Button kind="main" icon={Plus} onClick={() => setEditing("new")}>
          New note
        </Button>
      </div>
      {error && <Trouble error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && !notes.length && (
        <Empty title={words || show || (where && !project) ? "No note fits" : "Nothing yet"}>
          {!words && !show && "Write something down, or just work: the app notes facts, decisions and lessons when a chat has come to rest."}
        </Empty>
      )}
      <ul className="flex flex-col gap-2">
        {notes.map((n) => (
          <li key={n.id}>
            <NoteLine n={n} place={placeOf(n)} onEdit={setEditing} />
          </li>
        ))}
      </ul>
      {data?.more && (
        <Button className="self-center" onClick={() => setMost(most + STEP)}>
          Show more
        </Button>
      )}
      {!data?.more && notes.length > 20 && <p className="text-center text-[0.8125rem] text-faint">{plural(notes.length, "note")}</p>}
      {editing && <EditNote note={editing === "new" ? undefined : editing} project={project} onClose={() => setEditing(null)} />}
    </div>
  );
}
