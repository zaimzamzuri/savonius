import { CircleStop, Plus, ShieldCheck, Terminal, Trash2, Wrench } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { get, patch, post, remove } from "../lib/api";
import { useData } from "../lib/data";
import { number, plural, took, until, when } from "../lib/format";
import { CodeBlock } from "../lib/markdown";
import { go, tabOf, usePlace } from "../lib/route";
import { useProjects, useTools } from "../lib/state";
import type { State, Tool } from "../lib/types";
import { Badge, Button, Card, Dialog, Dot, Empty, Field, Fold, IconButton, Input, Loading, Notice, Page, Search, Segments, Select, Switch, Tabs, type Tone, Trouble, attempt } from "../ui";
import { Servers } from "./servers";
import { Skills } from "./skills";

const ACCESS: Record<string, [string, Tone]> = {
  free: ["harmless", "plain"],
  read: ["reads", "plain"],
  write: ["changes files", "warn"],
  delete: ["deletes", "bad"],
  run: ["runs programs", "warn"],
  network: ["goes online", "warn"],
  commit: ["leaves something behind", "warn"],
};

/** What a tool of a server does is not known here, so it asks. */
const OUTSIDE: [string, Tone] = ["asks first", "plain"];
/** The last line of such a description is only for models. */
const about = (t: Tool) => (t.category === "mcp" ? t.description.split("\n[")[0] : t.description);

function ToolDialog({ t, onClose }: { t: Tool; onClose: () => void }) {
  const inputs = Object.entries((t.input as { properties?: Record<string, { type?: string | string[]; description?: string; enum?: unknown[] }> }).properties ?? {});
  const required = (t.input as { required?: string[] }).required ?? [];
  return (
    <Dialog title={t.title} width="38rem" onClose={onClose}>
      <div className="flex flex-col gap-4 text-sm">
        <p className="whitespace-pre-line">{about(t)}</p>
        {t.missing && <Notice tone="warn">{t.missing}</Notice>}
        <dl className="grid grid-cols-[auto_1fr] gap-x-5 gap-y-1 [&>dt]:text-faint">
          <dt>Name for models</dt>
          <dd>
            <code>{t.name}</code>
          </dd>
          <dt>Gives back</dt>
          <dd>{t.returns}</dd>
          <dt>Stops after</dt>
          <dd>{took(t.timeout_ms)}</dd>
          <dt>After a crash</dt>
          <dd>{t.idempotent ? "Can simply run again." : "Never runs twice by itself."}</dd>
          <dt>Used</dt>
          <dd>{t.used ? `${plural(t.used, "time")}, ${number(t.succeeded)} worked` : "not yet"}</dd>
        </dl>
        {inputs.length > 0 && (
          <div>
            <h3 className="mb-1.5 text-[0.8125rem] text-soft">What a model has to give it</h3>
            <ul className="flex flex-col gap-1.5">
              {inputs.map(([name, about]) => (
                <li key={name}>
                  <code>{name}</code> {!required.includes(name) && <span className="text-[0.8125rem] text-faint">can be left out</span>}
                  {about.description && <div className="text-[0.8375rem] text-soft">{about.description}</div>}
                </li>
              ))}
            </ul>
          </div>
        )}
        <Fold title="As the model sees it">
          <CodeBlock lang="json" text={JSON.stringify({ name: t.name, description: t.description, parameters: t.input }, null, 2)} />
        </Fold>
      </div>
    </Dialog>
  );
}

function List() {
  const { data, error, reload } = useTools();
  const [text, setText] = useState("");
  const [shown, setShown] = useState<string | null>(null);
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const groups = useMemo(() => {
    const fits = (t: Tool) => words.every((w) => `${t.name} ${t.title} ${t.description}`.toLowerCase().includes(w));
    const all = (data?.tools ?? []).filter(fits);
    const named = (data?.groups ?? []).map((g) => ({ id: g.id, about: g.about, tools: all.filter((t) => t.group === g.id) }));
    return [...named, { id: "", about: "other tools", tools: all.filter((t) => !t.group) }].filter((g) => g.tools.length);
  }, [data, text]);
  if (error) return <Trouble error={error} retry={reload} />;
  if (!data) return <Loading />;
  const open = data.tools.find((t) => t.name === shown);
  return (
    <>
      <Search value={text} onChange={setText} placeholder="Search tools" className="w-72 max-w-full" />
      {groups.map((g) => (
        <section key={g.id}>
          <h2 className="mb-2 text-[0.95rem] first-letter:uppercase">{g.about}</h2>
          <Card>
            <ul>
              {g.tools.map((t) => {
                const [word, tone] = t.category === "mcp" && t.access === "commit" ? OUTSIDE : (ACCESS[t.access] ?? [t.access.toLowerCase(), "plain"]);
                return (
                  <li key={t.name} className="flex items-center gap-4 border-b border-line px-4 py-2.5 last:border-0">
                    <button type="button" onClick={() => setShown(t.name)} className="min-w-0 flex-1 text-left">
                      <span className="flex flex-wrap items-center gap-2 text-sm font-medium hover:underline">
                        {t.title}
                        <Badge tone={tone}>{word}</Badge>
                        {t.needs_project && <Badge>needs a project</Badge>}
                      </span>
                      <span className="line-clamp-1 text-[0.8375rem] text-soft">{t.missing ?? about(t)}</span>
                    </button>
                    {t.used > 0 && <span className="text-[0.8rem] text-faint tabular-nums">{number(t.used)}×</span>}
                    <Switch hideLabel label={`Use ${t.title}`} on={t.on} onChange={(on) => attempt(() => patch(`/tools/${t.name}`, { on }))} />
                  </li>
                );
              })}
            </ul>
          </Card>
        </section>
      ))}
      {!groups.length && <Empty icon={Wrench} title="No tool has these words" />}
      {open && <ToolDialog t={open} onClose={() => setShown(null)} />}
    </>
  );
}

// What was allowed before ------------------------------------------------------------------------

interface Rule {
  id: string;
  tool: string;
  subject: string | null;
  say: "allow" | "ask" | "deny";
  project_id: string | null;
  project: string | null;
  conversation_id: string | null;
  conversation: string | null;
  expires_at: number | null;
  created_at: number;
}
const SAY: Record<Rule["say"], [string, Tone]> = { allow: ["Allowed", "good"], ask: ["Always ask", "warn"], deny: ["Never", "bad"] };

function Rules() {
  const { data, error, reload } = useData<Rule[]>("/permissions", "permissions", "approvals");
  const tools = useTools().data?.tools ?? [];
  const [adding, setAdding] = useState(false);
  if (error) return <Trouble error={error} retry={reload} />;
  if (!data) return <Loading />;
  const title = (name: string) => tools.find((t) => t.name === name)?.title ?? name;
  return (
    <>
      <div className="flex flex-wrap items-start gap-x-4 gap-y-3">
        <p className="max-w-2xl flex-1 basis-72 text-sm text-soft">
          Your standing answers. A “never” always wins. Some things ask every time, whatever stands here: changes outside a project, or what cannot be taken back.
        </p>
        <Button icon={Plus} className="sm:ml-auto" onClick={() => setAdding(true)}>
          Add a rule
        </Button>
      </div>
      {!data.length && <Empty icon={ShieldCheck} title="No rules yet">When a model asks for something, you can say “always” there. It is then listed here.</Empty>}
      {data.length > 0 && (
        <Card>
          <ul>
            {data.map((r) => (
              <li key={r.id} className="flex items-center gap-3 border-b border-line px-4 py-2.5 text-sm last:border-0">
                <span className="w-24 shrink-0">
                  <Badge tone={SAY[r.say]?.[1] ?? "plain"}>{SAY[r.say]?.[0] ?? r.say}</Badge>
                </span>
                <span className="min-w-0 flex-1">
                  <span className="font-medium">{title(r.tool)}</span> {r.subject && <code className="wrap-anywhere">{r.subject}</code>}
                  <span className="block text-[0.8125rem] text-faint">
                    {r.project ? `in ${r.project}` : r.conversation_id ? `in the chat “${r.conversation ?? ""}”` : "everywhere"}
                    {r.expires_at ? `, ends ${until(r.expires_at)}` : ""}, since {when(r.created_at)}
                  </span>
                </span>
                <IconButton small icon={Trash2} label="Remove this rule" onClick={() => attempt(() => remove(`/permissions/${r.id}`), "Removed.")} />
              </li>
            ))}
          </ul>
        </Card>
      )}
      {adding && <NewRule tools={tools} onClose={() => setAdding(false)} />}
    </>
  );
}
function NewRule({ tools, onClose }: { tools: Tool[]; onClose: () => void }) {
  const projects = useProjects().data ?? [];
  const [tool, setTool] = useState(tools[0]?.name ?? "");
  const [subject, setSubject] = useState("");
  const [say, setSay] = useState<Rule["say"]>("allow");
  const [project, setProject] = useState("");
  const add = async () => {
    if (await attempt(() => post("/permissions", { tool, subject, say, project_id: project }).then(() => true))) onClose();
  };
  return (
    <Dialog
      title="Add a rule"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" disabled={!tool} onClick={add}>
            Add
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label="Tool">{(id) => <Select id={id} value={tool} options={tools.map((t) => [t.name, t.title] as [string, string])} onPick={setTool} />}</Field>
        <Field
          label="Only for"
          note="A command such as “npm test”, a web host, or a file or folder such as “src/”. A star stands for anything: “npm run *”. Empty: for every use of the tool."
        >
          {(id) => <Input id={id} value={subject} onChange={(e) => setSubject(e.target.value)} />}
        </Field>
        <Field label="Where">{(id) => <Select id={id} value={project} options={[["", "Everywhere"], ...projects.map((p) => [p.id, `In ${p.name}`] as [string, string])]} onPick={setProject} />}</Field>
        <Segments label="Answer" value={say} onPick={setSay} options={[["allow", "Allow"], ["ask", "Always ask"], ["deny", "Never"]]} />
      </div>
    </Dialog>
  );
}

// Programs in the background ---------------------------------------------------------------------

interface Background {
  id: string;
  title: string;
  owner: string;
  seconds: number;
  running: boolean;
  exit_code: number | null;
  output: string;
}
function Programs() {
  const { data, error, reload } = useData<Background[]>("/processes", "processes", "runs");
  const [open, setOpen] = useState<string | null>(null);
  const [text, setText] = useState("");
  // Programs write whenever they like and tell nobody, so the page looks again while it is open.
  useEffect(() => {
    const t = setInterval(reload, 3000);
    return () => clearInterval(t);
  }, [reload]);
  useEffect(() => {
    if (!open) return;
    const look = () => get<Background | null>(`/processes?id=${open}`).then((p) => setText(p?.output ?? ""), () => {});
    look();
    const t = setInterval(look, 1500);
    return () => clearInterval(t);
  }, [open]);
  if (error) return <Trouble error={error} retry={reload} />;
  if (!data) return <Loading />;
  if (!data.length)
    return (
      <Empty icon={Terminal} title="Nothing runs in the background">
        When an agent starts something that keeps running, such as a web server for a test, you see it here and can stop it.
      </Empty>
    );
  return (
    <ul className="flex flex-col gap-3">
      {data.map((p) => (
        <li key={p.id}>
          <Card className="p-3.5">
            <div className="flex items-center gap-3">
              <Dot tone={p.running ? "good" : p.exit_code === 0 ? "plain" : "bad"} pulse={p.running} label={p.running ? "running" : "ended"} />
              <code className="min-w-0 flex-1 truncate">{p.title}</code>
              <span className="text-[0.8125rem] text-faint">{p.running ? `for ${took(p.seconds * 1000)}` : `ended (${p.exit_code ?? "?"})`}</span>
              <Button small kind="quiet" onClick={() => (setText(""), setOpen(open === p.id ? null : p.id))}>
                {open === p.id ? "Hide" : "Output"}
              </Button>
              {p.running && (
                <Button small kind="bad" icon={CircleStop} onClick={() => attempt(() => post(`/processes/${p.id}/stop`), "Stopped.")}>
                  Stop
                </Button>
              )}
            </div>
            {open === p.id && <pre className="mt-3 max-h-80 overflow-auto rounded-lg bg-sunken p-3 text-[0.78rem] whitespace-pre-wrap">{text || "No output yet."}</pre>}
          </Card>
        </li>
      ))}
    </ul>
  );
}

type Tab = "" | "skills" | "servers" | "rules" | "programs";
const TABS: [Tab, string][] = [["", "Tools"], ["skills", "Skills"], ["servers", "Tool servers"], ["rules", "What is allowed"], ["programs", "Running programs"]];
export default function Tools({ state }: { state: State }) {
  const tab = tabOf(usePlace().parts[1], TABS);
  return (
    <Page title="Tools" about="What models can do on this computer besides writing: read files, change them, run programs, open web pages. Nothing dangerous happens without your yes.">
      <Tabs<Tab> value={tab} onPick={(t) => go(`/tools${t ? `/${t}` : ""}`)} options={TABS} />
      {tab === "" && <List />}
      {tab === "skills" && <Skills />}
      {tab === "servers" && <Servers state={state} />}
      {tab === "rules" && <Rules />}
      {tab === "programs" && <Programs />}
    </Page>
  );
}
