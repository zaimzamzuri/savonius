// Skills: the user's own ones, the form to write one, what comes in from elsewhere, and those that lie in projects.

import { Download, Ellipsis, FileUp, FolderOpen, GraduationCap, Pencil, Plus, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { call, far, patch, post, put, query, remove, save } from "../lib/api";
import { plural, size } from "../lib/format";
import { go, usePlace } from "../lib/route";
import { type SkillForm, asName, atFirst, changesOf, formOf, unsaved, useOnce, useSkills } from "../lib/skills";
import type { Artifact, FoundSkill, Skill, WholeSkill } from "../lib/types";
import { Badge, Button, Card, Dialog, Empty, Field, Fold, IconButton, Input, Link, Loading, Menu, Notice, Pop, Switch, TextArea, type Tone, Trouble, ask, attempt, toast } from "../ui";
import { Browse } from "../ui/folder";

/** The address of one of the user's own. Somebody may have put a folder there whose name is no good one. */
const at = (name: string) => `/skills/own/${encodeURIComponent(name)}`;
const show = (what: "skill" | "skills", id = "") => attempt(() => post("/system/open", { what, id }));

// The list ---------------------------------------------------------------------------------------

export function SkillLine({ skill, onEdit }: { skill: Skill; onEdit: () => void }) {
  const { name, files } = skill;
  const facts = [files.length > 0 && plural(files.length, "other file"), skill.needs].filter(Boolean);
  const gone = files.length > 0 ? `Its instructions and ${plural(files.length, "other file")} are deleted from this computer.` : "Its instructions are deleted from this computer.";
  return (
    <li className="flex items-start gap-3.5 border-b border-line px-4 py-3 last:border-0">
      <span className="mt-0.5">
        <Switch hideLabel label={`Use ${name}`} on={skill.on} disabled={!!skill.problem} onChange={(on) => attempt(() => patch(at(name), { on }))} />
      </span>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <button type="button" onClick={onEdit} className="min-w-0 text-left text-sm font-medium wrap-anywhere hover:underline">
            {name}
          </button>
          {skill.by_hand && <Badge tip="No model is told about it.">only when you call it</Badge>}
          {skill.problem && <Badge tone="bad">cannot be used</Badge>}
        </div>
        {skill.problem ? <p className="text-[0.8375rem] text-soft">{skill.problem}</p> : <p className="line-clamp-2 text-[0.8375rem] text-soft">{skill.about}</p>}
        {facts.length > 0 && <p className="text-[0.8125rem] text-faint">{facts.join(" · ")}</p>}
      </div>
      <Pop role="menu" align="end" label={name} trigger={(p) => <IconButton small icon={Ellipsis} label="More" {...p} />}>
        {(close) => (
          <Menu
            close={close}
            items={[
              { label: "Change", icon: Pencil, pick: onEdit },
              !far && { label: "Show its folder", icon: FolderOpen, pick: () => show("skill", name) },
              { label: "Save as a file", icon: Download, pick: () => attempt(() => save(`/skills/export${query({ names: name })}`, `${name}.zip`)) },
              {
                label: "Delete",
                icon: Trash2,
                bad: true,
                pick: async () => {
                  if ((await ask({ title: `Delete the skill ${name}?`, text: gone, yes: "Delete", bad: true })) !== null) await attempt(() => remove(at(name)));
                },
              },
            ]}
          />
        )}
      </Pop>
    </li>
  );
}

export function Skills() {
  const { data, error, reload } = useSkills<{ skills: Skill[]; folder: string }>("/skills");
  const place = usePlace();
  const [edit, setEdit] = useState<string | null>(null);
  const [bringing, setBringing] = useState(false);
  if (error) return <Trouble error={error} retry={reload} />;
  if (!data) return <Loading />;
  const add = () => go("/tools/skills?new");
  const buttons = (
    <>
      <Button icon={FileUp} onClick={() => setBringing(true)}>
        Bring in
      </Button>
      <Button kind={data.skills.length ? "plain" : "main"} icon={Plus} onClick={add}>
        New skill
      </Button>
    </>
  );
  return (
    <>
      <div className="flex flex-wrap items-start gap-x-4 gap-y-3">
        <p className="max-w-2xl flex-1 basis-72 text-sm text-soft">
          Instructions for one kind of work, written down once. Models know what each skill is for and read it when it fits. To call one yourself, begin a message with “/” and its name. Claude Code and other programs use the same format.
        </p>
        {data.skills.length > 0 && <div className="flex flex-wrap gap-2 sm:ml-auto">{buttons}</div>}
      </div>
      <Card>
        {data.skills.length ? (
          <ul>
            {data.skills.map((s) => (
              <SkillLine key={s.name} skill={s} onEdit={() => setEdit(s.name)} />
            ))}
          </ul>
        ) : (
          <Empty icon={GraduationCap} title="No skills yet" action={buttons}>
            For example: how your release notes are written, how a report has to look, or the steps for a task that comes back every month.
          </Empty>
        )}
      </Card>
      <div className="flex flex-wrap gap-1">
        {data.skills.length > 1 && (
          <Button small kind="quiet" icon={Download} onClick={() => attempt(() => save("/skills/export", "skills.zip"))}>
            Save all in one file
          </Button>
        )}
        {!far && (
          <Button small kind="quiet" icon={FolderOpen} tip={data.folder} onClick={() => show("skills")}>
            Show the folder
          </Button>
        )}
      </div>
      {place.query.has("new") && <SkillDialog onClose={() => go("/tools/skills", true)} />}
      {edit !== null && <SkillDialog key={edit} name={edit} onClose={() => setEdit(null)} />}
      {bringing && <BringIn onClose={() => setBringing(false)} />}
    </>
  );
}

// The form ---------------------------------------------------------------------------------------

/** `name`: the one to change. Without it a new one is written. */
function SkillDialog({ name, onClose }: { name?: string; onClose: () => void }) {
  const { data, error } = useOnce<WholeSkill>(name === undefined ? null : at(name));
  if (name === undefined || data) return <SkillFields was={data} onClose={onClose} />;
  return (
    <Dialog title={name} width="44rem" onClose={onClose}>
      {error ? <Trouble error={error} /> : <Loading />}
    </Dialog>
  );
}

export function SkillFields({ was, onClose }: { was?: WholeSkill; onClose: () => void }) {
  const place = was?.name ?? "";
  const [form, setForm] = useState<SkillForm>(() => unsaved.get(place) ?? formOf(was));
  const [again] = useState(() => unsaved.has(place));
  const [busy, setBusy] = useState(false);
  const change = (some: Partial<SkillForm>) => {
    const now = { ...form, ...some };
    unsaved.set(place, now);
    setForm(now);
  };
  const forget = () => {
    unsaved.delete(place);
    onClose();
  };
  const changes = changesOf(form, was);
  const store = async () => {
    setBusy(true);
    const saved = await attempt(() => (was ? patch<WholeSkill>(at(was.name), changes) : post<WholeSkill>("/skills", changes)), "Saved.");
    setBusy(false);
    if (saved) forget();
  };
  const name = changesOf(form).name;
  return (
    <Dialog
      title={was ? `Change ${was.name}` : "New skill"}
      width="44rem"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={forget}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} disabled={!name || !form.about.trim() || !form.text.trim() || !Object.keys(changes).length} onClick={store}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {was?.problem && <Notice tone="warn">{was.problem}</Notice>}
        {again && <Notice>This is what you had typed before. “Cancel” throws it away.</Notice>}
        <Field label="Name" note={name ? `You call it with /${name}` : "Small letters, digits and hyphens."}>
          {(id) => <Input id={id} value={form.name} placeholder="release-notes" onChange={(e) => change({ name: asName(e.target.value) })} />}
        </Field>
        <Field label="What is it for?" note="At first models only read this. Say what it does and when it is the right one.">
          {(id) => <TextArea id={id} rows={2} value={form.about} maxLength={1024} placeholder="Writes the release notes of a version. For every question about what is new." onChange={(e) => change({ about: e.target.value })} />}
        </Field>
        <Field label="Instructions" note="As you would explain it to somebody who has never done it. Markdown works.">
          {(id) => (
            <TextArea
              id={id}
              rows={10}
              most={520}
              value={form.text}
              placeholder={"1. Read the changes since the last version.\n2. Leave out what users do not notice.\n3. Write one line for each of the others, the most important first."}
              onChange={(e) => change({ text: e.target.value })}
            />
          )}
        </Field>
        <Switch on={form.by_hand} onChange={(by_hand) => change({ by_hand })} label="Only when I call it" note="Models are not told about it. It is used when you begin a message with its name." />
        {was && was.files.length > 0 && <Its files={was.files} />}
      </div>
    </Dialog>
  );
}

/** The files of a skill besides its instructions. `to`: where one of them can be read. */
function Its({ files, to }: { files: Skill["files"]; to?: (path: string) => string }) {
  return (
    <Fold title={plural(files.length, "other file")} note={size(files.reduce((sum, f) => sum + f.size, 0))}>
      <ul className="max-h-60 overflow-y-auto text-[0.8125rem]">
        {files.map((f) => (
          <li key={f.path} className="flex gap-3 py-0.5">
            <span className="min-w-0 flex-1 font-mono wrap-anywhere">{to ? <Link to={to(f.path)}>{f.path}</Link> : f.path}</span>
            <span className="text-faint">{size(f.size)}</span>
          </li>
        ))}
      </ul>
    </Fold>
  );
}

/** Everything the user should see before they say yes to somebody else's skill. */
function Content({ skill, open, to }: { skill: WholeSkill; open?: boolean; to?: (path: string) => string }) {
  return (
    <>
      {skill.warnings.map((w) => (
        <p key={w} className="text-[0.8125rem] wrap-anywhere text-warn">
          {w}
        </p>
      ))}
      <Fold title="What it says" open={open}>
        <pre className="max-h-80 overflow-auto rounded-lg bg-sunken p-3 text-[0.8rem] whitespace-pre-wrap">{skill.text}</pre>
      </Fold>
      {skill.files.length > 0 && <Its files={skill.files} to={to} />}
    </>
  );
}

// Bringing in ------------------------------------------------------------------------------------

type From = { file: string } | { folder: string } | { program: "claude" | "agents" };
const PROGRAMS: ["claude" | "agents", string, string][] = [
  ["claude", "Those of Claude Code", ".claude/skills in your own folder"],
  ["agents", "Those of other programs", ".agents/skills in your own folder"],
];

export function FoundLine({ skill, on, onPick }: { skill: FoundSkill; on: boolean; onPick: (on: boolean) => void }) {
  const [word, tone]: [string, Tone] = skill.problem ? ["cannot come in", "bad"] : skill.same ? ["you have it already", "plain"] : skill.replaces ? ["takes the place of yours", "warn"] : ["", "plain"];
  return (
    <li className="flex items-start gap-3 border-b border-line py-3 last:border-0">
      <input type="checkbox" className="mt-1 accent-accent" aria-label={`Bring in ${skill.name}`} checked={on} disabled={!!skill.problem} onChange={(e) => onPick(e.target.checked)} />
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2 text-sm font-medium">
          {skill.name}
          {word && <Badge tone={tone}>{word}</Badge>}
        </div>
        {skill.problem && <p className="text-[0.8375rem] text-bad">{skill.problem}</p>}
        <p className="text-[0.8375rem] text-soft">{skill.about}</p>
        {skill.needs && <p className="text-[0.8125rem] text-faint">{skill.needs}</p>}
        <Content skill={skill} />
      </div>
    </li>
  );
}

function BringIn({ onClose }: { onClose: () => void }) {
  const picker = useRef<HTMLInputElement>(null);
  const [from, setFrom] = useState<From | null>(null);
  const [found, setFound] = useState<FoundSkill[] | null>(null);
  const [names, setNames] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  // A file is only here for this. It goes when another one is chosen, and with the dialog.
  const kept = from && "file" in from ? from.file : "";
  useEffect(() => (kept ? () => void remove(`/files/${kept}`).catch(() => {}) : undefined), [kept]);
  const look = async (from: From) => {
    setBusy(true);
    setFrom(from);
    const all = await attempt(() => post<FoundSkill[]>("/skills/read", from));
    setBusy(false);
    if (!all) return setFrom(null);
    setFound(all);
    setNames(atFirst(all));
  };
  const send = async (file: File) => {
    if (file.size > 20 * 1024 * 1024) return toast(`${file.name} is too large.`, "bad", "A file may have up to 20 MB. Unpack it and choose the folder instead.");
    setBusy(true);
    const sent = await attempt(() => call<Artifact>("POST", `/files${query({ name: file.name })}`, file));
    setBusy(false);
    if (sent) await look({ file: sent.id });
  };
  const bring = async () => {
    setBusy(true);
    const done = await attempt(() => post<{ names: string[] }>("/skills/bring", { ...from, names }));
    setBusy(false);
    if (!done) return;
    toast(done.names.length === 1 ? `${done.names[0]} is here.` : `${done.names.length} skills are here.`);
    onClose();
  };
  return (
    <Dialog
      title="Bring in skills"
      width="44rem"
      onClose={onClose}
      footer={
        <>
          {found && (
            <Button kind="quiet" className="mr-auto" onClick={() => (setFound(null), setFrom(null))}>
              Back
            </Button>
          )}
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          {found && (
            <Button kind="main" busy={busy} disabled={!names.length} onClick={bring}>
              {names.length === 1 ? "Bring it in" : `Bring in ${plural(names.length, "skill")}`}
            </Button>
          )}
        </>
      }
    >
      <input
        ref={picker}
        type="file"
        accept=".zip,.skill,.md"
        hidden
        onChange={(e) => {
          const file = e.target.files?.[0];
          if (file) void send(file);
          e.target.value = "";
        }}
      />
      {found ? (
        <>
          <Notice tone="warn">A skill tells models what to do, and its programs can run on this computer. Only bring in those you trust.</Notice>
          <ul className="mt-1">
            {found.map((s) => (
              <FoundLine key={s.name} skill={s} on={names.includes(s.name)} onPick={(on) => setNames(on ? [...names, s.name] : names.filter((n) => n !== s.name))} />
            ))}
          </ul>
        </>
      ) : (
        <div className="flex flex-col gap-4 text-sm">
          <p className="text-soft">You see what each of them says before anything comes in.</p>
          <div className="flex flex-wrap items-center gap-2">
            <Button kind="main" data-first="" busy={busy} icon={FileUp} onClick={() => picker.current?.click()}>
              Choose a file
            </Button>
            <span className="text-faint">A zip file with one skill or with many, or a single SKILL.md.</span>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Browse start="" onPick={(folder) => look({ folder })} />
            <span className="text-faint">A folder on the computer, with one skill or with many.</span>
          </div>
          {PROGRAMS.map(([program, title, where]) => (
            <div key={program} className="flex flex-wrap items-center gap-2">
              <Button disabled={busy} onClick={() => look({ program })}>
                {title}
              </Button>
              <span className="text-faint">{where}</span>
            </div>
          ))}
        </div>
      )}
    </Dialog>
  );
}

// Those that lie in a project --------------------------------------------------------------------

/** How it stands with one of a project. */
export const stands = (s: Skill): [string, Tone] =>
  s.problem ? ["cannot be used", "bad"] : s.on ? ["in use", "good"] : s.changed ? ["changed since your yes", "warn"] : ["waits for your yes", "warn"];

/** On the page of a project. Nothing, when there are none in it. */
export function ProjectSkills({ project }: { project: string }) {
  const { data } = useSkills<Skill[]>(`/projects/${project}/skills`);
  const [open, setOpen] = useState<string | null>(null);
  if (!data?.length) return null;
  return (
    <Card className="p-4">
      <h2 className="mb-1 text-[0.95rem]">Skills in this project</h2>
      <p className="text-[0.8375rem] text-soft">They came with the project. Models use one only after you have looked at it and said yes.</p>
      <ul className="mt-2">
        {data.map((s) => {
          const [word, tone] = stands(s);
          return (
            <li key={s.name}>
              <button type="button" onClick={() => setOpen(s.name)} className="-mx-2 flex w-[calc(100%+1rem)] items-center gap-3 rounded-lg px-2 py-1.5 text-left text-sm hover:bg-sunken">
                <span className="min-w-0 flex-1">
                  <span className="block font-medium wrap-anywhere">{s.name}</span>
                  <span className="line-clamp-1 text-[0.8125rem] text-faint">{s.about}</span>
                </span>
                <Badge tone={tone}>{word}</Badge>
              </button>
            </li>
          );
        })}
      </ul>
      {open !== null && <LookAt project={project} name={open} onClose={() => setOpen(null)} />}
    </Card>
  );
}

function LookAt({ project, name, onClose }: { project: string; name: string; onClose: () => void }) {
  const place = `/projects/${project}/skills/${encodeURIComponent(name)}`;
  const { data, error } = useOnce<WholeSkill>(place);
  const say = async (allow: boolean) => {
    if (await attempt(() => put(place, { allow, hash: data!.hash }).then(() => true))) onClose();
  };
  return (
    <Dialog
      title={name}
      width="44rem"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Close
          </Button>
          {data?.on && <Button onClick={() => say(false)}>Stop using it</Button>}
          {data && !data.on && !data.problem && (
            <Button kind="main" onClick={() => say(true)}>
              Use it
            </Button>
          )}
        </>
      }
    >
      {error ? <Trouble error={error} /> : data ? <Seen skill={data} project={project} /> : <Loading />}
    </Dialog>
  );
}

export function Seen({ skill, project }: { skill: WholeSkill; project: string }) {
  const [word, tone] = stands(skill);
  return (
    <div className="flex flex-col gap-3 text-sm">
      <p>{skill.about}</p>
      <p className="flex flex-wrap items-center gap-2 text-[0.8125rem] text-faint">
        <Badge tone={tone}>{word}</Badge>
        <code>{skill.place}</code>
        {skill.needs && <span>{skill.needs}</span>}
      </p>
      {skill.problem && <Notice tone="warn">{skill.problem}</Notice>}
      {!skill.on && !skill.problem && <Notice>Say yes only if you trust whoever wrote it. Your yes is for what is here now. When something in it changes, you are asked again.</Notice>}
      <Content skill={skill} open to={(path) => `/projects/${project}/files${query({ path: `${skill.place}/${path}` })}`} />
    </div>
  );
}
