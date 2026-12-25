import { ChevronRight, File as FileIcon, Folder, FolderOpen, FolderPlus, MessageSquare, Pencil, Pin, PinOff, Plus, RefreshCw, Trash2 } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { type Problem, asProblem, far, get, patch, post, query, remove } from "../lib/api";
import { useData } from "../lib/data";
import { plural, size, when } from "../lib/format";
import { Code } from "../lib/highlight";
import { go, tabOf, usePlace } from "../lib/route";
import { useModels, useProjects, useTools } from "../lib/state";
import type { Conversation, Project } from "../lib/types";
import { Badge, Button, Card, Dialog, Empty, Field, IconButton, Input, Link, Loading, Notice, Page, Search, Select, Switch, Tabs, TextArea, type Tone, Trouble, ask, attempt, cx } from "../ui";
import { Browse, FolderField } from "../ui/folder";
import { RunList } from "./runs";

type Permission = Project["permission_mode"];
export const PERMISSIONS: [Permission, string, string][] = [
  ["READ_ONLY", "Look only", "Models can read the files and change nothing."],
  ["ASK_BEFORE_WRITE", "Ask me first", "Reading is free. Every change and every command waits for your yes."],
  ["WORKSPACE_WRITE", "May change files", "Changes inside the folder happen by themselves. Commands still ask, unless you have allowed them."],
  ["APPROVED_AUTOMATION", "May work alone", "Changes and the project's own tests, checks and builds happen by themselves. Deleting, other programs and the web still ask."],
];
const SENSITIVITY: [Project["sensitivity"], string, string][] = [
  ["normal", "Normal", "Every free provider may get text from here."],
  ["no_training", "Not for training", "Only providers that say they do not learn from your text. The web is searched only through a server of your own."],
  ["private", "Private", "Only providers that say they neither learn from it nor keep it, and models on your own PCs. The web is searched only through a server of your own."],
];
const permissionName = (id: Permission) => PERMISSIONS.find((p) => p[0] === id)?.[1] ?? id;

function Cards<T extends string>({ name, value, options, onPick }: { name: string; value: T; options: [T, string, string][]; onPick: (v: T) => void }) {
  return (
    <div className="flex flex-col gap-2" role="radiogroup" aria-label={name}>
      {options.map(([id, title, note]) => (
        <label key={id} className={cx("flex items-start gap-3 rounded-xl border px-3 py-2.5 transition-colors", value === id ? "border-accent bg-tint" : "border-line hover:bg-sunken")}>
          <input type="radio" name={name} className="mt-1 accent-accent" checked={value === id} onChange={() => onPick(id)} />
          <span>
            <span className="block text-sm font-medium">{title}</span>
            <span className="block text-[0.8125rem] text-soft">{note}</span>
          </span>
        </label>
      ))}
    </div>
  );
}

// Adding a folder --------------------------------------------------------------------------------

function Add({ onClose }: { onClose: () => void }) {
  const [root, setRoot] = useState("");
  const [name, setName] = useState("");
  const [mode, setMode] = useState<Permission>("ASK_BEFORE_WRITE");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const usual = root.split(/[\\/]/).filter(Boolean).at(-1) ?? "";
  const add = async () => {
    setBusy(true);
    try {
      const made = await post<Project>("/projects", { root: root.trim(), name: name.trim() || usual, permission_mode: mode });
      go(`/projects/${made.id}`, true);
    } catch (e) {
      setError(asProblem(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Add a project"
      width="36rem"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} disabled={!root.trim()} onClick={add}>
            Add
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label="Folder" note="Models can only see and change what is inside it.">
          {(id) => <FolderField id={id} value={root} onChange={setRoot} />}
        </Field>
        <Field label="Name">{(id) => <Input id={id} value={name} placeholder={usual || "As the folder"} onChange={(e) => setName(e.target.value)} />}</Field>
        <div>
          <div className="mb-1.5 text-[0.8125rem] font-medium">What may models do here?</div>
          <Cards name="permission" value={mode} options={PERMISSIONS} onPick={setMode} />
        </div>
        {error && <Trouble error={error} />}
      </div>
    </Dialog>
  );
}

// One project ------------------------------------------------------------------------------------

interface Open {
  project: Project;
  problem: string | null;
  indexed: number;
  pieces: number;
  detected: Record<"run_tests" | "lint_code" | "compile_project", string[] | null>;
  overview: string;
}
const JOBS = [
  ["test", "run_tests", "Tests"],
  ["lint", "lint_code", "Checks"],
  ["build", "compile_project", "Build"],
] as const;
const line = (words: string[]) => words.map((w) => (/[\s"]/.test(w) ? `"${w.replaceAll('"', '\\"')}"` : w)).join(" ");
/** The words of a command. Quotes keep a word with spaces together; there is no shell behind it. */
export const words = (text: string): string[] => (text.match(/"(?:\\.|[^"\\])*"|\S+/g) ?? []).map((w) => (w.startsWith('"') ? w.slice(1, w.endsWith('"') && w.length > 1 ? -1 : undefined).replaceAll('\\"', '"') : w));

function Overview({ open }: { open: Open }) {
  const p = open.project;
  const chats = useData<Conversation[]>(`/conversations?limit=8&project=${p.id}`, "conversations").data;
  const commands = p.settings.commands;
  return (
    <div className="grid gap-5 lg:grid-cols-[1fr_20rem]">
      <div className="flex min-w-0 flex-col gap-5">
        <Card className="p-4">
          <h2 className="mb-2 text-[0.95rem]">Chats</h2>
          {chats?.length ? (
            <ul>
              {chats.map((c) => (
                <li key={c.id}>
                  <Link to={`/chat/${c.id}`} className="-mx-2 flex items-center gap-3 rounded-lg px-2 py-1.5 text-sm text-text no-underline hover:bg-sunken">
                    <MessageSquare size={14} aria-hidden className="shrink-0 text-faint" />
                    <span className="min-w-0 flex-1 truncate">{c.title}</span>
                    <span className="text-[0.8rem] text-faint">{when(c.updated_at)}</span>
                  </Link>
                </li>
              ))}
            </ul>
          ) : (
            <p className="text-sm text-faint">None yet. Ask something about this project, or give it a job.</p>
          )}
        </Card>
        <Card className="p-4">
          <h2 className="mb-2 text-[0.95rem]">What is in it</h2>
          <pre className="max-h-80 overflow-auto text-[0.8rem] leading-relaxed text-soft">{open.overview || (open.project.confirmed ? "Nothing yet." : "Not opened yet.")}</pre>
        </Card>
      </div>
      <div className="flex flex-col gap-5">
        <Card className="p-4 text-sm">
          <h2 className="mb-1.5 text-[0.95rem]">{permissionName(p.permission_mode)}</h2>
          <p className="text-[0.8375rem] text-soft">{PERMISSIONS.find((x) => x[0] === p.permission_mode)?.[2]}</p>
          <Link to={`/projects/${p.id}/settings`} className="mt-2 inline-block text-[0.8375rem] touch:py-2">
            Change
          </Link>
        </Card>
        <Card className="p-4 text-sm">
          <h2 className="mb-1.5 text-[0.95rem]">Commands</h2>
          <dl className="flex flex-col gap-1.5">
            {JOBS.map(([key, tool, name]) => {
              const own = commands[key];
              const found = own?.length ? own : open.detected[tool];
              return (
                <div key={key} className="flex justify-between gap-4">
                  <dt className="text-soft">{name}</dt>
                  <dd className="min-w-0 truncate font-mono text-[0.8rem]">{found?.length ? line(found) : <span className="font-sans text-faint">none found</span>}</dd>
                </div>
              );
            })}
          </dl>
        </Card>
        <Card className="p-4 text-sm">
          <h2 className="mb-1.5 text-[0.95rem]">Search index</h2>
          {p.settings.no_index ? (
            <p className="text-[0.8375rem] text-soft">Switched off for this project.</p>
          ) : (
            <p className="text-[0.8375rem] text-soft">
              {plural(open.indexed, "file")} read, in {plural(open.pieces, "piece")}. It stays on this computer and helps models find the right place without reading everything.
            </p>
          )}
          {!p.settings.no_index && (
            <Button small icon={RefreshCw} className="mt-2.5" onClick={() => attempt(() => post(`/projects/${p.id}/index`), "The files are being read again.")}>
              Read again
            </Button>
          )}
        </Card>
      </div>
    </div>
  );
}

// Files ------------------------------------------------------------------------------------------

interface Entry {
  name: string;
  path: string;
  folder: boolean;
  size: number;
}
function Level({ project, path, depth, chosen, onPick }: { project: string; path: string; depth: number; chosen: string; onPick: (path: string) => void }) {
  const { data, error } = useData<Entry[]>(`/projects/${project}/files${query({ path })}`, "projects");
  // The folders above an open file start open.
  const [open, setOpen] = useState<string[]>(() => chosen.split("/").map((_, i, all) => all.slice(0, i).join("/")).filter(Boolean));
  if (error) return <p className="px-3 py-1 text-[0.8125rem] text-bad">{error.message}</p>;
  return (
    <ul>
      {data?.map((f) => {
        const shown = open.includes(f.path);
        return (
          <li key={f.path}>
            <button
              type="button"
              aria-expanded={f.folder ? shown : undefined}
              aria-current={chosen === f.path || undefined}
              onClick={() => (f.folder ? setOpen(shown ? open.filter((o) => o !== f.path) : [...open, f.path]) : onPick(f.path))}
              className={cx("flex w-full items-center gap-1.5 rounded-md py-0.5 pr-2 text-left text-[0.8375rem]", chosen === f.path ? "bg-tint text-accent" : "hover:bg-sunken")}
              style={{ paddingLeft: depth * 14 + 6 }}
            >
              {f.folder ? <ChevronRight size={13} aria-hidden className={cx("shrink-0 text-faint transition-transform", shown && "rotate-90")} /> : <FileIcon size={13} aria-hidden className="shrink-0 text-faint" />}
              <span className="truncate">{f.name}</span>
            </button>
            {f.folder && shown && <Level project={project} path={f.path} depth={depth + 1} chosen={chosen} onPick={onPick} />}
          </li>
        );
      })}
      {data?.length === 0 && (
        <li className="py-0.5 text-[0.8125rem] text-faint" style={{ paddingLeft: depth * 14 + 24 }}>
          empty
        </li>
      )}
    </ul>
  );
}
interface Hit {
  path: string;
  first_line: number;
  last_line: number;
  text: string;
}
function Files({ project }: { project: Project }) {
  const place = usePlace();
  const path = place.query.get("path") ?? "";
  const line = Number(place.query.get("line")) || 0;
  const pick = (p: string, line?: number) => go(`/projects/${project.id}/files${query({ path: p, line })}`);
  const view = useRef<HTMLDivElement>(null);
  const [text, setText] = useState("");
  const [hits, setHits] = useState<Hit[] | null>(null);
  useEffect(() => {
    if (!text.trim()) return setHits(null);
    const t = setTimeout(() => get<Hit[]>(`/projects/${project.id}/find${query({ q: text })}`).then(setHits, () => setHits([])), 200);
    return () => clearTimeout(t);
  }, [text, project.id]);
  const { data: file, error } = useData<{ path: string; size: number; text: string | null }>(path ? `/projects/${project.id}/file${query({ path })}` : null, "projects");
  useEffect(() => {
    const code = view.current?.querySelector("pre");
    if (!code || !file) return;
    const one = Number.parseFloat(getComputedStyle(code).lineHeight) || 20;
    view.current!.scrollTo({ top: line ? Math.max(0, (line - 3) * one) : 0 });
  }, [file, line]);
  return (
    <div className="grid gap-4 lg:h-[calc(100vh-12.5rem)] lg:min-h-96 lg:grid-cols-[17rem_1fr]">
      <Card className="flex min-h-0 flex-col max-lg:max-h-[50vh]">
        <Search className="p-2" value={text} onChange={setText} placeholder="Search in the files" />
        <div className="min-h-0 flex-1 overflow-auto px-1.5 pb-2">
          {hits ? (
            hits.length ? (
              <ul>
                {hits.map((h) => (
                  <li key={`${h.path}:${h.first_line}`}>
                    <button type="button" onClick={() => pick(h.path, h.first_line)} className="w-full rounded-md px-2 py-1 text-left hover:bg-sunken">
                      <span className="block truncate text-[0.8375rem]">
                        {h.path} <span className="text-faint">{h.first_line}</span>
                      </span>
                      <span className="line-clamp-2 font-mono text-[0.72rem] text-faint">{h.text}</span>
                    </button>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="px-2 py-3 text-[0.8375rem] text-faint">Nothing found.</p>
            )
          ) : (
            <Level project={project.id} path="" depth={0} chosen={path} onPick={pick} />
          )}
        </div>
      </Card>
      <Card className="min-h-0 min-w-0 overflow-hidden">
        <div ref={view} className="h-full overflow-auto">
        {!path && <Empty icon={FileIcon} title="Pick a file to look at it" />}
        {error && <Trouble error={error} />}
        {file && (
          <>
            <header className="sticky top-0 flex items-center gap-3 border-b border-line bg-panel px-4 py-2 text-[0.8375rem]">
              <code className="min-w-0 flex-1 truncate">{file.path}</code>
              <span className="text-faint">{size(file.size)}</span>
            </header>
            {file.text === null ? <p className="px-4 py-6 text-sm text-faint">This is not a text file.</p> : <Code text={file.text} lang={file.path.split(".").pop() ?? ""} className="px-4 py-3 text-[0.8rem] leading-relaxed" />}
          </>
        )}
        </div>
      </Card>
    </div>
  );
}

// Notes ------------------------------------------------------------------------------------------

interface Note {
  id: string;
  kind: string;
  text: string;
  source: string | null;
  pinned: boolean;
  updated_at: number;
}
const KINDS: Record<string, [string, Tone]> = {
  decision: ["Decision", "accent"],
  requirement: ["Must", "good"],
  constraint: ["Must not", "bad"],
  convention: ["Habit", "plain"],
  file: ["File", "plain"],
  bug: ["Fault", "warn"],
  note: ["Note", "plain"],
};
export function Notes({ project }: { project: string | null }) {
  const { data, error, reload } = useData<Note[]>(`/notes${query({ project_id: project })}`, "notes");
  const [text, setText] = useState("");
  const [kind, setKind] = useState("note");
  const [editing, setEditing] = useState<Note | null>(null);
  const add = async () => {
    if ((await attempt(() => post("/notes", { project_id: project, kind, text }).then(() => true))) === true) setText("");
  };
  if (error) return <Trouble error={error} retry={reload} />;
  return (
    <div className="flex max-w-3xl flex-col gap-4">
      <p className="text-sm text-soft">Short facts that hold for longer than one chat. Agents write some down themselves. Pinned ones go along with every question here, the others when they fit.</p>
      <Card className="flex flex-col gap-2 p-3">
        <TextArea aria-label="New note" value={text} placeholder="For example: Prices are always shown with tax." onChange={(e) => setText(e.target.value)} />
        <div className="flex gap-2">
          <Select aria-label="Kind" className="w-auto!" value={kind} options={Object.entries(KINDS).map(([k, v]) => [k, v[0]] as [string, string])} onPick={setKind} />
          <Button kind="main" icon={Plus} disabled={!text.trim()} onClick={add}>
            Add
          </Button>
        </div>
      </Card>
      {data?.length === 0 && <p className="text-sm text-faint">No notes yet.</p>}
      <ul className="flex flex-col gap-2">
        {data?.map((n) => (
          <li key={n.id}>
            <Card className="flex items-start gap-3 px-3.5 py-2.5">
              <Badge tone={KINDS[n.kind]?.[1] ?? "plain"}>{KINDS[n.kind]?.[0] ?? n.kind}</Badge>
              <div className="min-w-0 flex-1">
                <p className="text-sm whitespace-pre-wrap">{n.text}</p>
                <p className="text-[0.78rem] text-faint">
                  {n.source && n.source !== "you" ? "written by an agent, " : ""}
                  {when(n.updated_at)}
                </p>
              </div>
              <span className="flex">
                <IconButton small icon={n.pinned ? PinOff : Pin} label={n.pinned ? "Unpin" : "Send along with every question"} on={n.pinned} onClick={() => attempt(() => patch(`/notes/${n.id}`, { pinned: !n.pinned }))} />
                <IconButton small icon={Pencil} label="Change" onClick={() => setEditing(n)} />
                <IconButton small icon={Trash2} label="Delete" onClick={() => attempt(() => remove(`/notes/${n.id}`), "Deleted.")} />
              </span>
            </Card>
          </li>
        ))}
      </ul>
      {editing && <EditNote note={editing} onClose={() => setEditing(null)} />}
    </div>
  );
}
function EditNote({ note, onClose }: { note: Note; onClose: () => void }) {
  const [text, setText] = useState(note.text);
  const [kind, setKind] = useState(note.kind);
  return (
    <Dialog
      title="Change the note"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" disabled={!text.trim()} onClick={async () => (await attempt(() => patch(`/notes/${note.id}`, { text, kind }).then(() => true))) && onClose()}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Select aria-label="Kind" className="w-auto! self-start" value={kind} options={Object.entries(KINDS).map(([k, v]) => [k, v[0]] as [string, string])} onPick={setKind} />
        <TextArea aria-label="Text" value={text} onChange={(e) => setText(e.target.value)} />
      </div>
    </Dialog>
  );
}

// Settings of one project ------------------------------------------------------------------------

function Change({ open }: { open: Open }) {
  const p = open.project;
  const [name, setName] = useState(p.name);
  const [root, setRoot] = useState(p.root);
  const [description, setDescription] = useState(p.description);
  const [instructions, setInstructions] = useState(p.instructions);
  const commands = p.settings.commands;
  const [own, setOwn] = useState(() => Object.fromEntries(JOBS.map(([k]) => [k, line(commands[k] ?? [])])) as Record<string, string>);
  const [env, setEnv] = useState(p.settings.env.join(" "));
  const [most, setMost] = useState(String(p.settings.run_requests));
  const tools = useTools().data?.tools ?? [];
  const models = useModels().data ?? [];
  const lines = useMemo(() => {
    const providers = [...new Map(models.map((m) => [m.provider_id, m.provider]))] as [string, string][];
    return [...providers, ...[...new Set(models.map((m) => m.lineage))].sort().map((l) => [l, l] as [string, string])];
  }, [models]);
  const save = (what: Record<string, unknown>, done?: string) => attempt(() => patch(`/projects/${p.id}`, what), done);
  // Only what changes: the rest may have been changed a moment ago, and this page does not know it yet.
  const settings = (what: Record<string, unknown>, done?: string) => save({ settings: what }, done);
  const texts = { name: name.trim(), root: root.trim(), description, instructions };
  const more = {
    commands: Object.fromEntries(JOBS.map(([k]) => [k, words(own[k])])),
    env: env.split(/[\s,]+/).filter(Boolean),
    run_requests: Math.max(0, Math.round(Number(most)) || 0),
  };
  const changed =
    texts.name !== p.name || texts.root !== p.root || description !== p.description || instructions !== p.instructions || JSON.stringify(more) !== JSON.stringify({ commands: Object.fromEntries(JOBS.map(([k]) => [k, commands[k] ?? []])), env: p.settings.env, run_requests: p.settings.run_requests });
  const some = p.settings.avoid;
  return (
    <div className="flex max-w-3xl flex-col gap-5">
      <Card className="flex flex-col gap-4 p-4">
        <Field label="Name">{(id) => <Input id={id} value={name} onChange={(e) => setName(e.target.value)} />}</Field>
        <Field label="Folder">{(id) => <FolderField id={id} value={root} onChange={setRoot} />}</Field>
        <Field label="What it is" note="One or two sentences. Models read them with every question.">
          {(id) => <TextArea id={id} value={description} onChange={(e) => setDescription(e.target.value)} />}
        </Field>
        <Field label="Rules for this project" note="For example the style, the libraries to use, what must never be touched.">
          {(id) => <TextArea id={id} value={instructions} style={{ minHeight: "6em" }} onChange={(e) => setInstructions(e.target.value)} />}
        </Field>
        <div className="grid gap-4 sm:grid-cols-3">
          {JOBS.map(([key, tool, label]) => (
            <Field key={key} label={label}>
              {(id) => <Input id={id} className="font-mono text-[0.82rem]" value={own[key]} placeholder={open.detected[tool] ? line(open.detected[tool]) : "none found"} onChange={(e) => setOwn({ ...own, [key]: e.target.value })} />}
            </Field>
          ))}
        </div>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="Environment variables that programs may see" note="Names only. Keys and passwords are hidden from programs unless you name them here.">
            {(id) => <Input id={id} className="font-mono text-[0.82rem]" value={env} placeholder="DATABASE_URL" onChange={(e) => setEnv(e.target.value)} />}
          </Field>
          <Field label="Requests for one job, at most" note="0: as in the general settings.">
            {(id) => <Input id={id} inputMode="numeric" value={most} onChange={(e) => setMost(e.target.value)} />}
          </Field>
        </div>
        <div>
          <Button kind="main" disabled={!changed || !texts.name || !texts.root} onClick={() => save({ ...texts, root: texts.root === p.root ? undefined : texts.root, settings: more }, "Saved.")}>
            Save
          </Button>
        </div>
      </Card>
      <Card className="p-4">
        <h2 className="mb-2.5 text-[0.95rem]">What may models do here?</h2>
        <Cards name="permission" value={p.permission_mode} options={PERMISSIONS} onPick={(permission_mode) => save({ permission_mode })} />
      </Card>
      <Card className="p-4">
        <h2 className="mb-2.5 text-[0.95rem]">Who may read from here?</h2>
        <Cards name="sensitivity" value={p.sensitivity} options={SENSITIVITY} onPick={(sensitivity) => save({ sensitivity })} />
      </Card>
      <Card className="flex flex-col gap-4 p-4">
        <Switch on={!p.settings.no_index} onChange={(on) => settings({ no_index: !on })} label="Read the files into the search index" note="Only on this computer. Without it, models still find files by name and by searching." />
        <div>
          <div className="mb-1.5 text-sm">Leave out these providers and model lines</div>
          <div className="flex flex-wrap items-center gap-1.5">
            {some.map((a) => (
              <Badge key={a}>
                {lines.find((l) => l[0] === a)?.[1] ?? a}
                <button type="button" aria-label={`Remove ${a}`} className="ml-1" onClick={() => settings({ avoid: some.filter((x) => x !== a) })}>
                  ✕
                </button>
              </Badge>
            ))}
            <Select aria-label="Leave out" className="h-8 w-auto! py-0" value="" options={[["", "Add"], ...lines.filter((l) => !some.includes(l[0]))]} onPick={(a) => a && settings({ avoid: [...some, a] })} />
          </div>
        </div>
        <div>
          <div className="mb-1.5 text-sm">Tools that are off here</div>
          <div className="flex flex-wrap items-center gap-1.5">
            {p.settings.off.map((t) => (
              <Badge key={t}>
                {tools.find((x) => x.name === t)?.title ?? t}
                <button type="button" aria-label={`Switch ${t} on again`} className="ml-1" onClick={() => settings({ off: p.settings.off.filter((x) => x !== t) })}>
                  ✕
                </button>
              </Badge>
            ))}
            <Select aria-label="Switch a tool off here" className="h-8 w-auto! py-0" value="" options={[["", "Add"], ...tools.filter((t) => !p.settings.off.includes(t.name)).map((t) => [t.name, t.title] as [string, string])]} onPick={(t) => t && settings({ off: [...p.settings.off, t] })} />
          </div>
        </div>
      </Card>
      <Card className="flex flex-wrap items-center gap-3 p-4">
        <p className="min-w-56 flex-1 text-sm text-soft">The folder and its files stay as they are, whatever you do here.</p>
        <Button onClick={() => save({ archived: !p.archived })}>{p.archived ? "Take out of the archive" : "Archive"}</Button>
        <Button
          kind="bad"
          icon={Trash2}
          onClick={async () => {
            const yes = await ask({ title: `Remove ${p.name}?`, text: "Its chats, notes and jobs are deleted from the app. The folder on your computer is not touched.", yes: "Remove", bad: true });
            if (yes !== null && (await attempt(() => remove(`/projects/${p.id}`).then(() => true)))) go("/projects", true);
          }}
        >
          Remove
        </Button>
      </Card>
    </div>
  );
}

/** A backup from another computer can name any folder, so the user says which one it is. */
function FindFolder({ p }: { p: Project }) {
  const take = (root: string) => attempt(() => patch(`/projects/${p.id}`, { root }), "The project can go on.");
  return (
    <Notice
      tone="warn"
      action={
        <span className="flex shrink-0 flex-wrap justify-end gap-2">
          <Button small kind="main" onClick={() => take(p.root)}>
            It is this one
          </Button>
          <Browse small start="" onPick={take} />
        </span>
      }
    >
      This project came with a backup from another computer. There its folder was <code className="text-[0.82rem]">{p.root}</code>. Models can read everything in it, so say which folder it is here.
    </Notice>
  );
}

type Tab = "" | "files" | "notes" | "runs" | "settings";
const TABS: [Tab, string][] = [["", "Overview"], ["files", "Files"], ["notes", "Notes"], ["runs", "Jobs"], ["settings", "Settings"]];
function One({ id, tab }: { id: string; tab: Tab }) {
  const { data, error, reload } = useData<Open>(`/projects/${id}`, "projects");
  if (error)
    return (
      <Page title="Projects">
        <Trouble error={error} retry={reload} />
        <Link to="/projects">All projects</Link>
      </Page>
    );
  if (!data) return <main className="flex-1"><Loading /></main>;
  const p = data.project;
  return (
    <Page
      wide={tab === "files"}
      title={p.name}
      about={<code className="text-[0.82rem]">{p.root}</code>}
      actions={
        <>
          {!far && (
            <Button icon={FolderOpen} onClick={() => attempt(() => post("/system/open", { what: "project", id }))}>
              Open the folder
            </Button>
          )}
          <Button kind="main" icon={MessageSquare} onClick={() => go(`/chat?project=${id}`)}>
            New chat
          </Button>
        </>
      }
    >
      {!p.confirmed ? <FindFolder p={p} /> : data.problem && <Notice tone="bad">{data.problem}</Notice>}
      <Tabs<Tab> value={tab} onPick={(t) => go(`/projects/${id}${t ? `/${t}` : ""}`)} options={TABS} />
      {tab === "" && <Overview open={data} />}
      {tab === "files" && <Files project={p} />}
      {tab === "notes" && <Notes project={id} />}
      {tab === "runs" && (
        <Card>
          <RunList project={id} />
        </Card>
      )}
      {tab === "settings" && <Change key={p.id} open={data} />}
    </Page>
  );
}

export default function Projects() {
  const place = usePlace();
  const { data, error, reload } = useProjects();
  const [archived, setArchived] = useState(false);
  const adding = place.query.has("new");
  if (place.parts[1]) return <One key={place.parts[1]} id={place.parts[1]} tab={tabOf(place.parts[2], TABS)} />;
  const list = (data ?? []).filter((p) => p.archived === archived);
  const some = data?.some((p) => p.archived);
  return (
    <Page
      title="Projects"
      about="A project is a folder on your computer that models may work in, with your rules for it."
      actions={
        <>
          {some && <Switch on={archived} onChange={setArchived} label="Archive" />}
          <Button kind="main" icon={FolderPlus} onClick={() => go("/projects?new")}>
            Add a project
          </Button>
        </>
      }
    >
      {error && <Trouble error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && !list.length && (
        <Empty icon={FolderOpen} title={archived ? "The archive is empty" : "No project yet"}>
          {!archived && "Add a folder, for example with code or documents. Then ask about it, or give a team of agents a job in it."}
        </Empty>
      )}
      <ul className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
        {list.map((p) => (
          <li key={p.id} className="min-w-0">
            <Link to={`/projects/${p.id}`} className="block text-text no-underline">
              <Card className="h-full p-4 transition-colors hover:border-strong">
                <h2 className="flex items-center gap-2 text-[0.95rem]">
                  <Folder size={16} aria-hidden className="text-accent" />
                  <span className="truncate">{p.name}</span>
                </h2>
                <p className="mt-0.5 truncate font-mono text-[0.78rem] text-faint" title={p.root}>
                  {p.root}
                </p>
                {p.description && <Shown>{p.description}</Shown>}
                <p className="mt-2.5 flex flex-wrap gap-1.5">
                  {!p.confirmed && <Badge tone="warn">Folder not chosen yet</Badge>}
                  <Badge>{permissionName(p.permission_mode)}</Badge>
                  {p.sensitivity !== "normal" && <Badge tone="good">{SENSITIVITY.find((s) => s[0] === p.sensitivity)![1]}</Badge>}
                </p>
              </Card>
            </Link>
          </li>
        ))}
      </ul>
      {adding && <Add onClose={() => go("/projects", true)} />}
    </Page>
  );
}
const Shown = ({ children }: { children: ReactNode }) => <p className="mt-2 line-clamp-2 text-[0.8375rem] text-soft">{children}</p>;
