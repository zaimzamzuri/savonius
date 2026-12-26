// The app as a server for the user's other programs: as many keys as they like, each with its own format and its own
// model, all working at the same time. Some programs ask models, and other AIs hand in whole jobs over MCP.

import { Cable, Eraser, KeyRound, MoreHorizontal, Pencil, Plus, Trash2 } from "lucide-react";
import { type ReactNode, useState } from "react";
import { type Problem, asProblem, patch, post, remove } from "../lib/api";
import { useByHand } from "../lib/by-hand";
import { touch, useData } from "../lib/data";
import { plural, size, when } from "../lib/format";
import { CodeBlock } from "../lib/markdown";
import { MODES, change, modeName, useModels, useProjects } from "../lib/state";
import type { ApiKey, Mode, Model, Project, State } from "../lib/types";
import { Badge, Button, CopyButton, Dialog, Field, IconButton, Input, Link, Loading, Menu, Notice, Pop, Segments, Select, Switch, Trouble, ask, attempt } from "../ui";
import { ModelPicker, ProjectPicker } from "./chat/pickers";

type Format = ApiKey["scopes"]["format"];
/** Names that stand for a way of the app to choose, not for a model. */
const VIRTUAL = "orchestrator/";
const FORMATS: [Format, string][] = [["openai", "OpenAI's format"], ["anthropic", "Anthropic's format"], ["mcp", "MCP"]];
/** Where the app is for other programs. The engine says it with "/v1", and libraries for Anthropic's format add that themselves. */
export const baseOf = ({ api, settings }: Pick<State, "api" | "settings">) => (api.address ?? `http://127.0.0.1:${settings.api.port}`).replace(/\/v1$/, "");

/** The name a model has for other programs. */
export const outside = (m: Pick<Model, "provider_id" | "upstream_id">) => `${m.provider_id}/${m.upstream_id}`;

type Named = Pick<Model, "provider_id" | "upstream_id" | "name" | "provider">;
/** Who answers, in words. */
export function answers(model: string | null, models: Named[]): string {
  if (!model) return "The program chooses the model";
  if (model.startsWith(VIRTUAL)) return `The app chooses (${modeName(model.slice(VIRTUAL.length))})`;
  const m = models.find((x) => outside(x) === model);
  return m ? `${m.name} at ${m.provider}` : model;
}

/** What a key is for, and what is kept for it. */
export function about({ scopes, kept }: Pick<ApiKey, "scopes" | "kept">, models: Named[], projects: Pick<Project, "id" | "name">[]): string {
  const jobs = scopes.format === "mcp";
  const parts = [jobs && !scopes.model ? "The app chooses the models" : answers(scopes.model, models)];
  const places = scopes.projects.map((id) => projects.find((p) => p.id === id)?.name).filter(Boolean);
  if (jobs) parts.push(places.length ? `may work in ${places.join(", ")}` : "only answers questions");
  if (scopes.project_id) parts.push(`may work in ${projects.find((p) => p.id === scopes.project_id)?.name ?? "a project"}`);
  if (scopes.by_hand) parts.push("may hand you questions for websites");
  if (kept.answers) parts.push(`${plural(kept.answers, "answer")} kept (${size(kept.bytes)})`);
  return parts.join(" · ");
}

const WINDOWS = navigator.userAgent.includes("Windows");
/** What to type into the other program, and a first question for the terminal: PowerShell's on Windows, curl elsewhere. */
export function lines(base: string, format: Format, model: string | null, key = "YOUR-KEY", windows = WINDOWS) {
  const name = model ?? `${VIRTUAL}smart`;
  const claude = format === "anthropic";
  const address = claude ? base : `${base}/v1`;
  const to = `${base}/v1/${claude ? "messages" : "chat/completions"}`;
  const headers = claude ? { "x-api-key": key, "anthropic-version": "2023-06-01" } : { Authorization: `Bearer ${key}` };
  const body = JSON.stringify({ model: name, ...(claude && { max_tokens: 1000 }), messages: [{ role: "user", content: "Hello" }] });
  // Names come from providers. A quote in one of them must not end the text for the terminal, and PowerShell knows five kinds.
  const example = windows
    ? [
        "$ask = @{",
        `  Uri = "${to}"`,
        `  Method = "Post"`,
        `  ContentType = "application/json"`,
        `  Headers = @{ ${Object.entries(headers).map(([k, v]) => `"${k}" = "${v}"`).join("; ")} }`,
        `  Body = '${body.replace(/['\u2018-\u201b]/g, "$&$&")}'`,
        "}",
        `(irm @ask).${claude ? "content.text" : "choices.message.content"}`,
      ].join("\n")
    : [`curl ${to}`, ...Object.entries({ ...headers, "Content-Type": "application/json" }).map(([k, v]) => `-H "${k}: ${v}"`), `-d '${body.replaceAll("'", `'\\''`)}'`].join(" \\\n  ");
  return { address, name, example, lang: windows ? "powershell" : "bash" };
}

type Program = "claude" | "codex" | "gemini" | "other";
const PROGRAMS: [Program, string][] = [["claude", "Claude Code"], ["codex", "Codex"], ["gemini", "Gemini CLI"], ["other", "Another"]];
/** What another AI has to be told, so that it can hand in jobs here. `name` is what it calls this app. */
export function mcpLines(base: string, name: string, program: Program, key = "YOUR-KEY") {
  const [url, auth] = [`${base}/mcp`, `Bearer ${key}`];
  if (program === "claude") return { lang: "terminal", text: `claude mcp add --transport http ${name} --scope user ${url} --header "Authorization: ${auth}"` };
  if (program === "codex") return { lang: "toml", text: `[mcp_servers.${name}]\nurl = "${url}"\nhttp_headers = { "Authorization" = "${auth}" }` };
  if (program === "gemini") return { lang: "terminal", text: `gemini mcp add --transport http --scope user --header "Authorization: ${auth}" ${name} ${url}` };
  return { lang: "json", text: JSON.stringify({ mcpServers: { [name]: { type: "http", url, headers: { Authorization: auth } } } }, null, 2) };
}

const Copied = ({ name, text, note }: { name: string; text: string; note?: ReactNode }) => (
  <div>
    <div className="mb-1 text-[0.8125rem] font-medium">{name}</div>
    <div className="flex items-center gap-2 rounded-lg bg-sunken py-1 pr-1 pl-3">
      <code className="min-w-0 flex-1 text-[0.85rem] break-all select-all">{text}</code>
      <CopyButton text={text} label={`Copy: ${name.toLowerCase()}`} />
    </div>
    {note && <p className="mt-1 text-[0.8125rem] text-faint">{note}</p>}
  </div>
);

const Secret = ({ secret, hint }: { secret?: string; hint: string }) =>
  secret ? (
    <Copied name="Key" text={secret} note="It is shown only this once. The app keeps nothing but a fingerprint of it." />
  ) : (
    <p>
      The key that ends with <code>{hint}</code>. It cannot be shown again. If it is lost, make a new one.
    </p>
  );

const WHERE: Record<Program, ReactNode> = {
  claude: "Type this in a terminal. Then it is there in all your projects.",
  codex: <>This goes into the file <code>.codex/config.toml</code> in your own folder.</>,
  gemini: "Type this in a terminal. Then it is there in all your projects.",
  other: "This goes into the file where the program keeps its MCP servers. Some have a form for it that asks for the address and a header.",
};
/** For another AI: the lines that make this app one of its tool servers. */
export function ForJobs({ app, base, secret, hint, first = "claude" }: { app: State["brand"]; base: string; secret?: string; hint: string; first?: Program }) {
  const [program, setProgram] = useState(first);
  const l = mcpLines(base, app.slug, program, secret);
  return (
    <>
      <Field label="Which program">{() => <Segments label="Which program" value={program} options={PROGRAMS} onPick={setProgram} />}</Field>
      <div>
        <CodeBlock lang={l.lang} text={l.text} />
        <p className="mt-1 text-[0.8125rem] text-faint">
          {WHERE[program]}
          {!secret && " Put the key in the place of YOUR-KEY."}
        </p>
      </div>
      <Copied name="Address" text={`${base}/mcp`} />
      <Secret secret={secret} hint={hint} />
      <p className="text-soft">Then ask that AI for it, for example: “Let {app.name} look for mistakes in the documents, and tell me what it found.” You see each job here under Agent runs.</p>
    </>
  );
}

/** Address, key and model, ready to copy. The key is there only right after it was made. */
function ForModels({ k, base, secret }: { k: Pick<ApiKey, "scopes" | "hint">; base: string; secret?: string }) {
  const { format, model, by_hand } = k.scopes;
  const l = lines(base, format, model, secret);
  const sites = useByHand(by_hand).data?.websites.filter((w) => !w.off) ?? [];
  return (
    <>
      <p className="text-soft">Choose “{format === "anthropic" ? "Anthropic" : "OpenAI"} compatible” in the other program and give it these:</p>
      <Copied name="Address" text={l.address} note={format === "anthropic" ? "If the program wants it with /v1 at the end, that works too." : "Both of OpenAI's formats are there, Chat Completions and Responses."} />
      <Secret secret={secret} hint={k.hint} />
      <Copied
        name="Model"
        text={l.name}
        note={
          model ? (
            "Whatever name the program sends, this one answers."
          ) : (
            <>
              Or one of {MODES.filter((m) => m.id !== "smart").map((m) => `${VIRTUAL}${m.id}`).join(", ")}, or any name from <code>{base}/v1/models</code>.
            </>
          )
        }
      />
      <CodeBlock lang={l.lang} text={l.example} />
      {sites.length > 0 && (
        <p className="text-soft">
          For a question that you take to a website yourself, the program sends one of {sites.map((w) => `web/${w.id}`).join(", ")} as the model to <code>{base}/v1/responses</code>, with <code>"background": true</code>. It looks for the answer later.
        </p>
      )}
    </>
  );
}

function HowTo({ k, state, base, secret, onClose }: { k: Pick<ApiKey, "name" | "scopes" | "hint">; state: State; base: string; secret?: string; onClose: () => void }) {
  return (
    <Dialog
      title={secret ? "Copy the key now" : `Connect ${k.name}`}
      width="40rem"
      onClose={onClose}
      footer={
        <Button kind="main" onClick={onClose}>
          Done
        </Button>
      }
    >
      <div className="flex flex-col gap-4 text-sm">
        {!state.settings.api.on ? (
          <Notice
            tone="warn"
            action={
              <Button small kind="main" onClick={() => attempt(() => change({ api: { on: true } }))}>
                Open it
              </Button>
            }
          >
            No program can connect yet, because the app is not open for other programs.
          </Notice>
        ) : (
          state.api.problem && <Notice tone="bad">{state.api.problem}</Notice>
        )}
        {k.scopes.format === "mcp" ? <ForJobs app={state.brand} base={base} secret={secret} hint={k.hint} /> : <ForModels k={k} base={base} secret={secret} />}
      </div>
    </Dialog>
  );
}

/** What a job can do in a project when nobody is there to say yes. */
const ALONE: Record<Project["permission_mode"], string> = {
  READ_ONLY: "Only looks",
  ASK_BEFORE_WRITE: "Only looks, because changes need your yes",
  WORKSPACE_WRITE: "May change files",
  APPROVED_AUTOMATION: "May change files and run tests",
};
/** Several projects to tick. An archived one is there only as long as it is ticked. */
export function Places({ projects, picked, onPick }: { projects: Pick<Project, "id" | "name" | "root" | "permission_mode" | "archived">[]; picked: string[]; onPick: (ids: string[]) => void }) {
  const open = projects.filter((p) => !p.archived || picked.includes(p.id));
  return (
    <div>
      {open.length > 0 && (
        <ul className="mb-1 max-h-52 overflow-y-auto rounded-lg border border-line p-1.5">
          {open.map((p) => (
            <li key={p.id}>
              <label className="flex items-start gap-2.5 rounded-md px-1.5 py-1 text-sm hover:bg-sunken" data-tip={p.root}>
                <input type="checkbox" className="mt-1 accent-accent" checked={picked.includes(p.id)} onChange={(e) => onPick(e.target.checked ? [...picked, p.id] : picked.filter((id) => id !== p.id))} />
                <span className="min-w-0">
                  <span className="block truncate">{p.name}</span>
                  <span className="block text-[0.8125rem] text-faint">{ALONE[p.permission_mode]}</span>
                </span>
              </label>
            </li>
          ))}
        </ul>
      )}
      <Link to="/projects?new" className="inline-block text-[0.8125rem] touch:py-2">
        Add a folder as a project
      </Link>
    </div>
  );
}

type How = "program" | "app" | "one";
const HOWS: [How, string][] = [["program", "The program chooses"], ["app", "The app chooses"], ["one", "One model"]];
/** For jobs, a program says how they are done and never which model does them. */
const HOWS_JOBS: [How, string][] = [["program", "The app chooses"], ["app", "Always one way"], ["one", "One model"]];
const NOTES: Record<How, [string, string]> = {
  program: ["The name of a model that the program sends decides.", "The app picks free models for each job. The program says how they work: one agent, a team, or several opinions."],
  app: ["The app picks a free model for every request, whatever name the program sends.", "Every job is done like this. The app picks free models for it."],
  one: ["Always this one, whatever name the program sends. A model on one of your PCs works too, and is loaded when it is needed.", "This one does every job. A model on one of your PCs works too, and is loaded when it is needed."],
};
const howOf = (model: string | null): How => (!model ? "program" : model.startsWith(VIRTUAL) ? "app" : "one");

function Edit({ k, onClose, onMade }: { k?: ApiKey; onClose: () => void; onMade: (k: ApiKey, secret: string) => void }) {
  const models = useModels().data ?? [];
  const old = k?.scopes.model ?? null;
  const [name, setName] = useState(k?.name ?? "");
  const [format, setFormat] = useState<Format>(k?.scopes.format ?? "openai");
  const [how, setHow] = useState<How>(howOf(old));
  const [mode, setMode] = useState<Mode>(howOf(old) === "app" ? (old!.slice(VIRTUAL.length) as Mode) : "smart");
  const [one, setOne] = useState<string | null>(howOf(old) === "one" ? old : null);
  const [project, setProject] = useState(k?.scopes.project_id ?? null);
  const [places, setPlaces] = useState(k?.scopes.projects ?? []);
  const projects = useProjects().data;
  const [byHand, setByHand] = useState(k?.scopes.by_hand ?? false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const model = how === "program" ? null : how === "app" ? VIRTUAL + mode : one;
  const jobs = format === "mcp";
  const ready = !!name.trim() && (how !== "one" || !!one) && !!projects;
  const save = async () => {
    setBusy(true);
    setError(null);
    // A project that was deleted since is none any more.
    const there = (id: string | null) => !!projects?.some((p) => p.id === id);
    const scopes = jobs ? { projects: places.filter(there) } : { project_id: there(project) ? project : null, by_hand: byHand };
    const input = { name, scopes: { format, model, ...scopes } };
    try {
      if (k) await patch(`/keys/${k.id}`, input);
      else {
        const made = await post<ApiKey & { secret: string }>("/keys", input);
        onMade(made, made.secret);
      }
      touch("keys");
      onClose();
    } catch (e) {
      setError(asProblem(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={k ? `Change ${k.name}` : "New API"}
      width="36rem"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} disabled={!ready} onClick={save}>
            {k ? "Save" : "Make it"}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label="Name" note="So that you know later which program uses it.">
          {(id) => <Input id={id} value={name} maxLength={80} placeholder="For example: my editor" onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && ready && !busy && void save()} />}
        </Field>
        <Field label="What the program speaks" note={jobs ? "For other AIs, such as Claude Code. They hand in jobs here, follow them and read the answers." : "For asking models. The key works with both formats, and this decides which lines you are given to copy."}>
          {() => <Segments label="What the program speaks" value={format} options={FORMATS} onPick={setFormat} />}
        </Field>
        <Field label={jobs ? "Who does the jobs" : "Which model answers"} note={NOTES[how][jobs ? 1 : 0]}>
          {() => (
            <div className="flex flex-col gap-2">
              <Segments<How> label={jobs ? "Who does the jobs" : "Which model answers"} value={how} options={jobs ? HOWS_JOBS : HOWS} onPick={setHow} />
              {how === "app" && <Select<Mode> aria-label="How the app chooses" value={mode} options={MODES.map((m) => [m.id, `${m.name}: ${m.short.toLowerCase()}`] as [Mode, string])} onPick={setMode} />}
              {how === "one" && (
                <ModelPicker
                  wide
                  side="bottom"
                  route={one && (models.find((m) => outside(m) === one)?.id ?? one)}
                  onPick={(id) => {
                    const m = models.find((x) => x.id === id);
                    if (m) setOne(outside(m));
                  }}
                />
              )}
            </div>
          )}
        </Field>
        {jobs ? (
          <Field label="In which projects may it work?" note="Whatever would need your yes is refused, because nobody is there to answer. Without a project it only answers questions.">
            {() => <Places projects={projects ?? []} picked={places} onPick={setPlaces} />}
          </Field>
        ) : (
          <>
            <Field label="May it work in a project?" note="Then models that this program asks can use the app's tools there. Whatever would need your yes is refused, because nobody is there to answer.">
              {() => (
                <div>
                  <ProjectPicker project={project} onPick={setProject} empty="No, only answers" />
                </div>
              )}
            </Field>
            <Switch
              on={byHand}
              onChange={setByHand}
              label="It may hand you questions for chat websites"
              note="They wait on the page By hand until you have taken them there and brought the answer back. The program looks for it later."
            />
          </>
        )}
        {error && <Trouble error={error} />}
      </div>
    </Dialog>
  );
}

export function Apis({ state }: { state: State }) {
  const { data: keys, error, reload } = useData<ApiKey[]>("/keys", "keys");
  const models = useModels().data ?? [];
  const projects = useProjects().data ?? [];
  const [editing, setEditing] = useState<ApiKey | "new" | null>(null);
  const [shown, setShown] = useState<{ k: ApiKey; secret?: string } | null>(null);
  const base = baseOf(state);
  const forget = async (k: ApiKey) => {
    const text = k.scopes.format === "mcp" ? "The program that uses its key can no longer connect, and its jobs that are still open are stopped." : "The program that uses its key can no longer connect.";
    const yes = await ask({ title: `Delete “${k.name}”?`, text, yes: "Delete", bad: true });
    if (yes === null) return;
    await attempt(() => remove(`/keys/${k.id}`), "Deleted.");
    touch("keys");
  };
  const empty = async (k: ApiKey) => {
    const yes = await ask({ title: `Delete the answers kept for “${k.name}”?`, text: "The program can no longer go on from them. It can still ask new questions.", yes: "Delete", bad: true });
    if (yes === null) return;
    await attempt(() => remove(`/keys/${k.id}/answers`), "Deleted.");
    touch("keys");
  };
  return (
    <div className="border-b border-line px-4 py-3">
      <div className="mb-2 flex items-start gap-4">
        <div className="flex-1">
          <h3 className="text-sm">Your APIs</h3>
          <p className="max-w-xl text-[0.8125rem] text-faint">One for each program, as many as you like. They work at the same time, and each can have its own model and its own projects.</p>
        </div>
        <Button small icon={Plus} onClick={() => setEditing("new")}>
          New API
        </Button>
      </div>
      {error && <Trouble error={error} retry={reload} />}
      {!keys && !error && <Loading />}
      {keys && !keys.length && <p className="text-[0.8125rem] text-faint">None yet. A program cannot connect without one.</p>}
      <ul>
        {keys?.map((k) => (
          <li key={k.id} className="flex items-center gap-3 border-t border-line py-2 text-sm first:border-0">
            <KeyRound size={15} aria-hidden className="text-faint" />
            <span className="min-w-0 flex-1">
              <span className="flex flex-wrap items-center gap-2">
                <span className="font-medium">{k.name}</span>
                <span className="text-faint">…{k.hint}</span>
                <Badge>{FORMATS.find(([id]) => id === k.scopes.format)![1]}</Badge>
              </span>
              <span className="block text-[0.8125rem] text-soft">
                {about(k, models, projects)}
                <span className="text-faint"> · {k.last_used_at ? `last used ${when(k.last_used_at)}` : "never used"}</span>
              </span>
            </span>
            <Pop role="menu" align="end" label={`More for ${k.name}`} trigger={(p) => <IconButton {...p} small icon={MoreHorizontal} label={`More for ${k.name}`} />}>
              {(close) => (
                <Menu
                  close={close}
                  items={[
                    { label: "How to connect", icon: Cable, note: "What to copy into the other program", pick: () => setShown({ k }) },
                    { label: "Change", icon: Pencil, note: k.scopes.format === "mcp" ? "Name, models, projects. The key stays." : "Name, format, model, project, websites. The key stays.", pick: () => setEditing(k) },
                    (k.scopes.format !== "mcp" || k.kept.answers > 0) && { label: "Delete its answers", icon: Eraser, disabled: !k.kept.answers, note: k.kept.answers ? "The program can no longer go on from them." : "None are kept.", pick: () => void empty(k) },
                    { label: "Delete", icon: Trash2, bad: true, line: true, pick: () => void forget(k) },
                  ]}
                />
              )}
            </Pop>
          </li>
        ))}
      </ul>
      {editing && <Edit k={editing === "new" ? undefined : editing} onClose={() => setEditing(null)} onMade={(k, secret) => setShown({ k, secret })} />}
      {shown && <HowTo k={shown.k} state={state} secret={shown.secret} base={base} onClose={() => setShown(null)} />}
    </div>
  );
}
