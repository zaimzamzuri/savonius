// The app as a server for the user's other programs: as many addresses' worth of keys as they like, each with its own
// format and its own model, all working at the same time.

import { Cable, Eraser, KeyRound, MoreHorizontal, Pencil, Plus, Trash2 } from "lucide-react";
import { type ReactNode, useState } from "react";
import { type Problem, asProblem, patch, post, remove } from "../lib/api";
import { useByHand } from "../lib/by-hand";
import { touch, useData } from "../lib/data";
import { plural, size, when } from "../lib/format";
import { CodeBlock } from "../lib/markdown";
import { MODES, change, modeName, useModels, useProjects } from "../lib/state";
import type { ApiKey, Mode, Model, Project, State } from "../lib/types";
import { Badge, Button, CopyButton, Dialog, Field, IconButton, Input, Loading, Menu, Notice, Pop, Segments, Select, Switch, Trouble, ask, attempt } from "../ui";
import { ModelPicker, ProjectPicker } from "./chat/pickers";

type Format = ApiKey["scopes"]["format"];
/** Names that stand for a way of the app to choose, not for a model. */
const VIRTUAL = "orchestrator/";
const FORMATS: [Format, string][] = [["openai", "OpenAI's"], ["anthropic", "Anthropic's"]];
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
  const parts = [answers(scopes.model, models)];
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

/** Address, key and model, ready to copy. The key is there only right after it was made. */
function HowTo({ k, state, base, secret, onClose }: { k: Pick<ApiKey, "name" | "scopes" | "hint">; state: State; base: string; secret?: string; onClose: () => void }) {
  const { format, model, by_hand } = k.scopes;
  const l = lines(base, format, model, secret);
  const sites = useByHand(by_hand).data?.websites.filter((w) => !w.off) ?? [];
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
        <p className="text-soft">Choose “{format === "anthropic" ? "Anthropic" : "OpenAI"} compatible” in the other program and give it these:</p>
        <Copied name="Address" text={l.address} note={format === "anthropic" ? "If the program wants it with /v1 at the end, that works too." : "Both of OpenAI's formats are there, Chat Completions and Responses."} />
        {secret ? (
          <Copied name="Key" text={secret} note="It is shown only this once. The app keeps nothing but a fingerprint of it." />
        ) : (
          <p>
            The key that ends with <code>{k.hint}</code>. It cannot be shown again. If it is lost, make a new one.
          </p>
        )}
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
      </div>
    </Dialog>
  );
}

type How = "program" | "app" | "one";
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
  const [byHand, setByHand] = useState(k?.scopes.by_hand ?? false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const model = how === "program" ? null : how === "app" ? VIRTUAL + mode : one;
  const ready = !!name.trim() && (how !== "one" || !!one);
  const save = async () => {
    setBusy(true);
    setError(null);
    const input = { name, scopes: { format, model, project_id: project, by_hand: byHand } };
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
        <Field label="Format the program speaks" note="Both work with every key. This decides which lines you are given to copy.">
          {() => <Segments label="Format the program speaks" value={format} options={FORMATS} onPick={setFormat} />}
        </Field>
        <Field
          label="Which model answers"
          note={
            how === "program"
              ? "The name of a model that the program sends decides."
              : how === "app"
                ? "The app picks a free model for every request, whatever name the program sends."
                : "Always this one, whatever name the program sends. A model on one of your PCs works too, and is loaded when it is needed."
          }
        >
          {() => (
            <div className="flex flex-col gap-2">
              <Segments<How> label="Which model answers" value={how} options={[["program", "The program chooses"], ["app", "The app chooses"], ["one", "One model"]]} onPick={setHow} />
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
    const yes = await ask({ title: `Delete “${k.name}”?`, text: "The program that uses its key can no longer connect.", yes: "Delete", bad: true });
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
          <p className="max-w-xl text-[0.8125rem] text-faint">One for each program, as many as you like. They work at the same time, and each can have its own model.</p>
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
                <Badge>{k.scopes.format === "anthropic" ? "Anthropic's format" : "OpenAI's format"}</Badge>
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
                    { label: "How to connect", icon: Cable, note: "Address and model to copy", pick: () => setShown({ k }) },
                    { label: "Change", icon: Pencil, note: "Name, format, model, project, websites. The key stays.", pick: () => setEditing(k) },
                    { label: "Delete its answers", icon: Eraser, disabled: !k.kept.answers, note: k.kept.answers ? "The program can no longer go on from them." : "None are kept.", pick: () => void empty(k) },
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
