// Tool servers: programs and addresses outside the app that bring more tools (Model Context Protocol). Adding one starts
// nothing. The user sees exactly what would run and says yes to that.

import { CircleStop, FileText, MoreHorizontal, Pencil, Plug, Plus, RefreshCw, ShieldQuestion, Trash2, X } from "lucide-react";
import { useState } from "react";
import { type Problem, asProblem, get, patch, post, remove } from "../lib/api";
import { useData } from "../lib/data";
import { plural, when } from "../lib/format";
import { Outside } from "../lib/markdown";
import { useProjects } from "../lib/state";
import type { State, ToolServer, ToolServerConfig } from "../lib/types";
import {
  Badge, Button, Card, Dialog, Dot, Empty, Field, Fold, IconButton, Input, Loading, Menu, Notice, Pop, Segments, Select, Switch, TextArea, type Tone, Trouble, ask, attempt,
} from "../ui";
import { FolderField } from "../ui/folder";

type Ask = "usual" | "always" | "never";
interface Draft {
  name: string;
  config: ToolServerConfig;
  secrets: { env: Record<string, string>; headers: Record<string, string> };
}

const EMPTY: ToolServerConfig = {
  command: "", args: [], folder: "", env: {}, pass_env: [], secret_env: [], url: "", headers: {}, secret_headers: [], about: "", always: false, free: false, trust: false, seconds: 0, ask: {},
};

/** A command as people write it, only to be read. */
const line = (c: ToolServerConfig) => c.url || [c.command, ...c.args].map((a) => (/\s/.test(a) || !a ? `"${a}"` : a)).join(" ");

// Names and values -------------------------------------------------------------------------------

interface Row {
  name: string;
  value: string;
  secret: boolean;
  /** The value is in the credential manager. It never comes back into the window. */
  kept: boolean;
}
function rows(plain: Record<string, string>, secret: string[], given: Record<string, string>, stored: boolean): Row[] {
  return [
    ...Object.entries(plain).map(([name, value]) => ({ name, value, secret: false, kept: false })),
    ...secret.map((name) => ({ name, value: given[name] ?? "", secret: true, kept: stored })),
  ];
}
function apart(all: Row[]) {
  const good = all.map((r) => ({ ...r, name: r.name.trim() })).filter((r) => r.name);
  return {
    plain: Object.fromEntries(good.filter((r) => !r.secret).map((r) => [r.name, r.value])),
    secret: good.filter((r) => r.secret).map((r) => r.name),
    values: Object.fromEntries(good.filter((r) => r.secret && r.value).map((r) => [r.name, r.value])),
  };
}
const lacking = (all: Row[]) => all.find((r) => r.secret && r.name.trim() && !r.value && !r.kept);

function Values({ label, note, all, onChange, name }: { label: string; note: string; all: Row[]; onChange: (all: Row[]) => void; name: string }) {
  const put = (i: number, what: Partial<Row>) => onChange(all.map((r, n) => (n === i ? { ...r, ...what } : r)));
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="mb-1 text-sm font-medium">{label}</legend>
      <p className="-mt-1 text-[0.8125rem] text-faint">{note}</p>
      {all.map((r, i) => (
        <div key={i} className="flex items-center gap-2">
          <Input aria-label="Name" placeholder={name} value={r.name} onChange={(e) => put(i, { name: e.target.value, kept: false })} className="w-2/5 shrink-0 font-mono text-[0.82rem]" />
          <Input
            aria-label={`Value of ${r.name || "it"}`}
            type={r.secret ? "password" : "text"}
            autoComplete="off"
            placeholder={r.kept ? "is kept, write to replace it" : r.secret ? "needed" : ""}
            value={r.value}
            onChange={(e) => put(i, { value: e.target.value })}
            className="min-w-0 flex-1 font-mono text-[0.82rem]"
          />
          <Switch label="Secret" on={r.secret} onChange={(secret) => put(i, { secret, kept: false })} />
          <IconButton small icon={X} label="Remove" onClick={() => onChange(all.filter((_, n) => n !== i))} />
        </div>
      ))}
      <Button small icon={Plus} className="self-start" onClick={() => onChange([...all, { name: "", value: "", secret: false, kept: false }])}>
        Add one
      </Button>
    </fieldset>
  );
}

// The form ---------------------------------------------------------------------------------------

function Form({ start, old, onClose, onDone }: { start: Draft; old?: ToolServer; onClose: () => void; onDone: () => void }) {
  const projects = useProjects().data ?? [];
  const [name, setName] = useState(start.name);
  const [kind, setKind] = useState<"program" | "web">(start.config.url ? "web" : "program");
  const [c, setAll] = useState(start.config);
  const set = (what: Partial<ToolServerConfig>) => setAll((now) => ({ ...now, ...what }));
  const [args, setArgs] = useState(start.config.args.join("\n"));
  const [env, setEnv] = useState(() => rows(start.config.env, start.config.secret_env, start.secrets.env, !!old));
  const [headers, setHeaders] = useState(() => rows(start.config.headers, start.config.secret_headers, start.secrets.headers, !!old));
  const [pass, setPass] = useState(start.config.pass_env.join(" "));
  const [project, setProject] = useState(old?.project_id ?? "");
  const [cost, setCost] = useState<"" | "no" | "yes">(old ? (start.config.free ? "no" : "yes") : "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const web = kind === "web";
  const missing = lacking(web ? headers : env);
  const save = async () => {
    const [e, h] = [apart(web ? [] : env), apart(web ? headers : [])];
    const config: ToolServerConfig = {
      ...c,
      command: web ? "" : c.command.trim(),
      args: web ? [] : args.split("\n").map((a) => a.trimEnd()).filter(Boolean),
      folder: web ? "" : c.folder.trim(),
      env: e.plain,
      secret_env: e.secret,
      pass_env: web ? [] : pass.split(/[\s,;]+/).filter(Boolean),
      url: web ? c.url.trim() : "",
      headers: h.plain,
      secret_headers: h.secret,
      free: cost === "no",
    };
    setBusy(true);
    setError(null);
    try {
      const input = { name, project_id: project, config, secrets: { env: e.values, headers: h.values } };
      await (old ? patch(`/servers/${old.id}`, input) : post("/servers", input));
      onDone();
    } catch (e) {
      setError(asProblem(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={old ? `Change ${old.name}` : "Add a tool server"}
      width="42rem"
      onClose={onClose}
      footer={
        <>
          <span className="mr-auto text-[0.8125rem] text-faint">{missing ? `The value of ${missing.name} is still missing.` : "Nothing is started yet."}</span>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} disabled={!name.trim() || !cost || !!missing || !(web ? c.url : c.command).trim()} onClick={save}>
            {old ? "Save" : "Add"}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-5">
        <Field label="Name" note="Models see it. Say it in a question, and its tools come along.">
          {(id) => <Input id={id} value={name} maxLength={40} onChange={(e) => setName(e.target.value)} />}
        </Field>
        <Segments<"program" | "web"> label="Kind" value={kind} onPick={setKind} options={[["program", "A program on this computer"], ["web", "A web address"]]} />
        {web ? (
          <>
            <Field label="Address">{(id) => <Input id={id} value={c.url} placeholder="https://…" onChange={(e) => set({ url: e.target.value })} className="font-mono text-[0.85rem]" />}</Field>
            <Values label="Headers" note="Many servers want a key here, as in Authorization: Bearer … Signing in through a web page does not work yet." name="Authorization" all={headers} onChange={setHeaders} />
          </>
        ) : (
          <>
            <Field label="Program">{(id) => <Input id={id} value={c.command} placeholder="npx" onChange={(e) => set({ command: e.target.value })} className="font-mono text-[0.85rem]" />}</Field>
            <Field label="What it is started with" note="One on each line.">
              {(id) => <TextArea id={id} rows={3} value={args} onChange={(e) => setArgs(e.target.value)} className="font-mono text-[0.85rem]" />}
            </Field>
            <Values label="Variables" note="Settings the program reads when it starts. It sees no other variables of this computer that could hold a secret." name="API_KEY" all={env} onChange={setEnv} />
          </>
        )}
        <fieldset>
          <legend className="mb-1.5 text-sm font-medium">Can using it cost money?</legend>
          <Segments<"" | "no" | "yes"> label="Can using it cost money?" value={cost} onPick={setCost} options={[["no", "No, it is free"], ["yes", "Yes, or I am not sure"]]} />
          <p className="mt-1.5 text-[0.8125rem] text-faint">The app cannot see that by itself. In strict free mode it uses only servers that are free.</p>
        </fieldset>
        <Fold title="More" note="folder, project, how it is used" open={!!old}>
          <div className="flex flex-col gap-4 pt-1">
            {projects.length > 0 && (
              <Field label="Where it can be used">
                {(id) => <Select id={id} value={project} options={[["", "Everywhere"], ...projects.map((p) => [p.id, `Only in ${p.name}`] as [string, string])]} onPick={setProject} />}
              </Field>
            )}
            {!web && (
              <>
                <Field label="Folder it runs in" note="Empty: the folder of its project, or else a folder of its own.">
                  {(id) => <FolderField id={id} value={c.folder} onChange={(folder) => set({ folder })} />}
                </Field>
                <Field label="Variables of this computer it may see" note="Names only, such as GITHUB_TOKEN. The harmless ones it gets in any case.">
                  {(id) => <Input id={id} value={pass} onChange={(e) => setPass(e.target.value)} className="font-mono text-[0.85rem]" />}
                </Field>
              </>
            )}
            <Field label="Longest time for one call, in seconds">
              {(id) => <Input id={id} type="number" min={1} max={3600} placeholder="60" value={c.seconds || ""} onChange={(e) => set({ seconds: Math.max(0, Math.round(Number(e.target.value)) || 0) })} className="w-28" />}
            </Field>
            <Switch on={c.always} onChange={(always) => set({ always })} label="Its tools go along with every question" note="Otherwise a model gets them when you say the server's name, or when it asks for them. Each tool makes every request a little longer." />
            <Switch on={c.trust} onChange={(trust) => set({ trust })} label="Believe it when it says that a tool only reads" note="Such tools then run without a question." />
          </div>
        </Fold>
        {error && <Trouble error={error} />}
      </div>
    </Dialog>
  );
}

/** The usual way: take what the server's own page shows. */
function Add({ onClose }: { onClose: () => void }) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [open, setOpen] = useState<Draft | null>(null);
  const read = async () => {
    setBusy(true);
    setError(null);
    try {
      const found = await post<Draft[]>("/servers/read", { text });
      setDrafts(found);
      if (found.length === 1) setOpen(found[0]);
    } catch (e) {
      setError(asProblem(e));
    }
    setBusy(false);
  };
  if (open)
    return (
      <Form
        key={open.name}
        start={open}
        onClose={onClose}
        onDone={() => {
          const left = drafts.filter((d) => d !== open);
          setDrafts(left);
          setOpen(null);
          if (!left.length) onClose();
        }}
      />
    );
  if (drafts.length)
    return (
      <Dialog
        title={drafts.length === 1 ? "One more server" : `${drafts.length} servers`}
        onClose={onClose}
        footer={
          <Button kind="quiet" onClick={onClose}>
            Done
          </Button>
        }
      >
        <ul className="flex flex-col gap-2">
          {drafts.map((d) => (
            <li key={d.name} className="flex items-center gap-3 rounded-xl border border-line px-3.5 py-2.5">
              <span className="min-w-0 flex-1">
                <span className="block text-sm font-medium">{d.name}</span>
                <code className="block truncate text-[0.8rem] text-soft">{line(d.config)}</code>
              </span>
              <Button small onClick={() => setOpen(d)}>
                Look and add
              </Button>
            </li>
          ))}
        </ul>
      </Dialog>
    );
  return (
    <Dialog
      title="Add a tool server"
      width="38rem"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" className="mr-auto" onClick={() => setOpen({ name: "", config: EMPTY, secrets: { env: {}, headers: {} } })}>
            Fill it in by hand
          </Button>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} disabled={!text.trim()} onClick={read}>
            Next
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label="Paste what the server's page shows" note="Its settings for another program (the text with mcpServers), a command, or a web address. This only reads the text.">
          {(id) => <TextArea id={id} rows={7} value={text} placeholder={"npx -y @modelcontextprotocol/server-everything"} onChange={(e) => setText(e.target.value)} className="font-mono text-[0.82rem]" />}
        </Field>
        {error && <Trouble error={error} />}
        <p className="text-[0.8125rem] text-faint">
          A list of servers to choose from is on <Outside href="https://github.com/modelcontextprotocol/servers">the protocol's own page</Outside>. Take only those you trust: a program runs with your rights.
        </p>
      </div>
    </Dialog>
  );
}

// One server -------------------------------------------------------------------------------------

/** Exactly what a yes would allow. */
function Question({ s, onEdit }: { s: ToolServer; onEdit: () => void }) {
  const [busy, setBusy] = useState(false);
  const c = s.config;
  const yes = async () => {
    setBusy(true);
    const now = await attempt(() => post<ToolServer>(`/servers/${s.id}/approve`, { hash: s.hash }));
    if (now?.status === "failed") await attempt(() => Promise.reject(new Error(now.note)));
    setBusy(false);
  };
  const values = [...Object.entries(c.env), ...Object.entries(c.headers)];
  const secrets = [...c.secret_env, ...c.secret_headers];
  return (
    <section aria-label={`May ${s.name} be used?`} className="flex flex-col gap-3 rounded-xl border border-warn/50 p-3.5">
      <h3 className="flex items-center gap-2 text-[0.95rem]">
        <ShieldQuestion size={18} aria-hidden className="text-warn" />
        {c.url ? "May the app talk to this server?" : "May this program run on your computer?"}
      </h3>
      <dl className="grid grid-cols-[auto_1fr] gap-x-5 gap-y-1.5 text-sm [&>dd]:wrap-anywhere [&>dt]:text-faint">
        {c.url ? (
          <>
            <dt>Address</dt>
            <dd className="font-mono text-[0.85rem]">{c.url}</dd>
          </>
        ) : (
          <>
            <dt>Program</dt>
            <dd className="font-mono text-[0.85rem]">{s.program ?? c.command}</dd>
            <dt>Started with</dt>
            <dd className="font-mono text-[0.85rem]">{c.args.length ? c.args.map((a, i) => <div key={i}>{a}</div>) : "nothing"}</dd>
            <dt>Folder</dt>
            <dd>{c.folder ? <code>{c.folder}</code> : s.project_id ? "the folder of its project" : "one of its own"}</dd>
          </>
        )}
        {values.length > 0 && (
          <>
            <dt>Gets</dt>
            <dd className="font-mono text-[0.85rem]">
              {values.map(([k, v]) => (
                <div key={k}>
                  {k}: {v}
                </div>
              ))}
            </dd>
          </>
        )}
        {secrets.length > 0 && (
          <>
            <dt>Secrets</dt>
            <dd>
              {secrets.join(", ")} <span className="text-faint">(only this server gets them)</span>
            </dd>
          </>
        )}
        {c.pass_env.length > 0 && (
          <>
            <dt>Sees</dt>
            <dd>
              the variables {c.pass_env.join(", ")} <span className="text-faint">of this computer</span>
            </dd>
          </>
        )}
      </dl>
      {s.problem && <Notice tone="bad">{s.problem}</Notice>}
      {s.warnings.map((w) => (
        <Notice key={w} tone="warn">
          {w}
        </Notice>
      ))}
      <p className="text-[0.8125rem] text-soft">
        {c.url
          ? "It gets what models give to its tools. You are asked before each use, unless you say otherwise."
          : "It runs with your rights: it could read and change your files and go online, whatever its tools say. Allow only what you trust. If any of this changes, you are asked again."}
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <Button kind="main" small busy={busy} disabled={!!s.problem} onClick={yes}>
          {c.url ? "Allow" : "Allow and start"}
        </Button>
        <Button small onClick={onEdit}>
          Change
        </Button>
        {busy && <span className="text-[0.8125rem] text-faint">The first start can take a minute or two, when the program downloads itself.</span>}
      </div>
    </section>
  );
}

function Its({ s, off }: { s: ToolServer; off: string[] }) {
  const fresh = s.found.tools.filter((t) => !t.seen);
  const say = (tool: string, how: Ask) => attempt(() => patch(`/servers/${s.id}`, { config: { ...s.config, ask: { ...s.config.ask, [tool]: how } } }));
  const list = (
    <ul className="-ml-5">
      {s.found.tools.map((t) => (
        <li key={t.name} className="flex flex-wrap items-center gap-x-4 gap-y-1.5 border-t border-line px-1 py-2.5 first:border-0">
          <div className="min-w-60 flex-1">
            <div className="flex flex-wrap items-center gap-2 text-sm font-medium">
              {t.title}
              {!t.seen && <Badge tone="warn">new or changed</Badge>}
              {t.read_only && <Badge tip="The server says so.">only reads</Badge>}
              {t.destructive === true && !t.read_only && (
                <Badge tone="bad" tip="The server says so.">
                  can delete
                </Badge>
              )}
            </div>
            <p className="line-clamp-3 text-[0.8375rem] whitespace-pre-line text-soft" data-tip={t.offered_as}>
              {t.description || t.name}
            </p>
          </div>
          <Select<Ask>
            aria-label={`When does ${t.title} ask?`}
            value={(s.config.ask[t.name] as Ask) ?? "usual"}
            options={[["usual", "Asks as usual"], ["always", "Always asks"], ["never", "Never asks"]]}
            onPick={(how) => say(t.name, how)}
            className="h-8 w-auto! py-0 text-[0.8125rem]"
          />
          <Switch hideLabel label={`Use ${t.title}`} on={!off.includes(t.offered_as)} onChange={(on) => attempt(() => patch(`/tools/${t.offered_as}`, { on }))} />
        </li>
      ))}
    </ul>
  );
  return (
    <>
      {fresh.length > 0 && (
        <Notice
          tone="warn"
          action={
            <Button small onClick={() => attempt(() => post(`/servers/${s.id}/accept`), "They can be used now.")}>
              Use {fresh.length === 1 ? "it" : "them"}
            </Button>
          }
        >
          {plural(fresh.length, "tool")} of this server {fresh.length === 1 ? "is" : "are"} new or changed: {fresh.map((t) => t.title).join(", ")}. Read what {fresh.length === 1 ? "it says" : "they say"} below. Models do not see {fresh.length === 1 ? "it" : "them"} before you agree.
        </Notice>
      )}
      {s.found.left_out.length > 0 && <Notice tone="warn">Left out: {s.found.left_out.join(" ")}</Notice>}
      {s.found.tools.length > 0 && (
        <Fold key={fresh.length ? "open" : "closed"} title={plural(s.found.tools.length, "tool")} open={fresh.length > 0}>
          {list}
        </Fold>
      )}
    </>
  );
}

const stands = (s: ToolServer): [Tone, string] => {
  if (s.busy) return ["accent", "is starting"];
  if (s.needs === "approval") return ["warn", "waits for your yes"];
  if (!s.enabled) return ["plain", "switched off"];
  if (s.needs === "free") return ["warn", "not used in strict free mode"];
  if (s.status === "failed") return ["bad", "does not work"];
  return s.running ? ["good", s.config.url ? "connected" : "running"] : ["good", "ready, starts when it is needed"];
};

function One({ s, off, onEdit }: { s: ToolServer; off: string[]; onEdit: () => void }) {
  const projects = useProjects().data ?? [];
  const [log, setLog] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [tone, word] = stands(s);
  const again = async () => {
    setBusy(true);
    await attempt(() => post(`/servers/${s.id}/refresh`));
    setBusy(false);
  };
  const forget = async () => {
    const yes = await ask({ title: `Remove ${s.name}?`, text: "Its settings, its secrets and the folder the app made for it are deleted.", yes: "Remove", bad: true });
    if (yes !== null) await attempt(() => remove(`/servers/${s.id}`), "Removed.");
  };
  return (
    <Card className="flex flex-col gap-3 p-4">
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h2 className="flex flex-wrap items-center gap-2 text-[0.98rem]">
            {s.name}
            {s.project_id && <Badge>only in {projects.find((p) => p.id === s.project_id)?.name ?? "one project"}</Badge>}
            {s.config.always && <Badge>goes along with every question</Badge>}
          </h2>
          <code className="block truncate text-[0.8rem] text-soft" data-tip={line(s.config)}>
            {line(s.config)}
          </code>
          <p className="mt-1 flex items-center gap-2 text-[0.8125rem] text-faint">
            <Dot tone={tone} pulse={s.busy} />
            {word}
            {s.found.at > 0 && !s.needs && `, looked at ${when(s.found.at)}`}
          </p>
        </div>
        {!s.needs || s.needs === "free" ? <Switch hideLabel label={`Use ${s.name}`} on={s.enabled} onChange={(enabled) => attempt(() => patch(`/servers/${s.id}`, { enabled }))} /> : null}
        <Pop role="menu" align="end" label={`More for ${s.name}`} trigger={(p) => <IconButton {...p} small icon={MoreHorizontal} label={`More for ${s.name}`} />}>
          {(close) => (
            <Menu
              close={close}
              items={[
                { label: "Change", icon: Pencil, pick: onEdit },
                !s.needs && s.enabled && { label: "Check again", icon: RefreshCw, pick: () => void again() },
                s.running && { label: s.config.url ? "Disconnect" : "Stop now", icon: CircleStop, note: "The next use starts it again.", pick: () => void attempt(() => post(`/servers/${s.id}/stop`)) },
                s.running && !s.config.url && { label: "What it wrote", icon: FileText, pick: () => void attempt(() => get<{ text: string }>(`/servers/${s.id}/log`).then((l) => setLog(l.text))) },
                { label: "Remove", icon: Trash2, bad: true, line: true, pick: () => void forget() },
              ]}
            />
          )}
        </Pop>
      </div>
      {s.needs === "approval" && <Question s={s} onEdit={onEdit} />}
      {s.needs === "free" && (
        <Notice
          tone="warn"
          action={
            <Button small onClick={() => attempt(() => patch(`/servers/${s.id}`, { config: { ...s.config, free: true } }).then(again))}>
              It is free
            </Button>
          }
        >
          Strict free mode is on, and you said that this server may cost something. So it is not used.
        </Notice>
      )}
      {!s.needs && s.enabled && s.status === "failed" && (
        <Notice
          tone="bad"
          action={
            <Button small busy={busy || s.busy} onClick={again}>
              Try again
            </Button>
          }
        >
          <span className="whitespace-pre-line">{s.note}</span>
        </Notice>
      )}
      {!s.needs && <Its s={s} off={off} />}
      {s.found.hello.instructions && !s.needs && (
        <Fold title="What the server says about itself">
          <p className="text-[0.8375rem] whitespace-pre-line text-soft">{s.found.hello.instructions}</p>
        </Fold>
      )}
      {log !== null && (
        <Dialog title={`What ${s.name} wrote`} width="46rem" onClose={() => setLog(null)}>
          <pre className="max-h-[60vh] overflow-auto rounded-lg bg-sunken p-3 text-[0.78rem] whitespace-pre-wrap">{log || "Nothing so far."}</pre>
        </Dialog>
      )}
    </Card>
  );
}

export function Servers({ state }: { state: State }) {
  const { data, error, reload } = useData<ToolServer[]>("/servers", "servers", "settings");
  const [adding, setAdding] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  if (error) return <Trouble error={error} retry={reload} />;
  if (!data) return <Loading />;
  const old = data.find((s) => s.id === editing);
  return (
    <>
      <div className="flex flex-wrap items-start gap-x-4 gap-y-3">
        <p className="max-w-2xl flex-1 basis-72 text-sm text-soft">
          They bring tools from outside: a calendar, a database, a design program. They speak the Model Context Protocol (MCP), which many programs offer. None is started before you have seen what it is and said yes.
        </p>
        <Button kind="main" icon={Plus} className="sm:ml-auto" onClick={() => setAdding(true)}>
          Add a server
        </Button>
      </div>
      {!data.length && (
        <Empty icon={Plug} title="No tool servers yet">
          Copy the settings from the page of a server, paste them here and look at what would run.
        </Empty>
      )}
      {data.map((s) => (
        <One key={s.id} s={s} off={state.settings.tools.off} onEdit={() => setEditing(s.id)} />
      ))}
      {adding && <Add onClose={() => setAdding(false)} />}
      {old && <Form start={{ name: old.name, config: old.config, secrets: { env: {}, headers: {} } }} old={old} onClose={() => setEditing(null)} onDone={() => setEditing(null)} />}
    </>
  );
}
