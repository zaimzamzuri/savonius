// Jobs that start by themselves: what is planned, what came of it, and the form to plan one.

import { CalendarClock, Ellipsis, History, Pencil, Play, Plus, Trash2, X } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { patch, post, remove } from "../lib/api";
import { useData } from "../lib/data";
import { DAYS, type Form, KINDS, formOf, isElsewhere, pcTime, startText, usePlanned, whenOf, whenText } from "../lib/planned";
import { go, usePlace } from "../lib/route";
import { change, modeName, useAppState, useProjects } from "../lib/state";
import type { Mode, PlannedJob, Provider, Run, State } from "../lib/types";
import { isActive, runWord } from "../lib/words";
import { Badge, Button, Card, Dialog, Dot, Empty, Field, Fold, IconButton, Input, Link, Loading, Menu, Notice, Pop, Select, Switch, TextArea, Trouble, ask, attempt, cx, toast } from "../ui";
import { ModePicker, ModelPicker, ProjectPicker } from "./chat/pickers";
import { PERMISSIONS } from "./projects";

/** The connected services, each account of them by its name. The practice one and the user's own PCs have no allowance. */
function useServices(): [string, string][] {
  const all = useData<Provider[]>("/providers", "providers").data ?? [];
  const real = all.filter((p) => !p.simulated && p.class !== "OWN_COMPUTER");
  return real.flatMap((p) => p.accounts.map((a): [string, string] => [a.id, p.accounts.length > 1 ? `${p.name}, ${a.label}` : p.name]));
}

// The list ---------------------------------------------------------------------------------------

interface Line {
  job: PlannedJob;
  zone: string | null;
  project?: string;
  service: (account: string) => string | undefined;
  onEdit: () => void;
}
export function JobLine({ job, zone, project, service, onEdit }: Line) {
  const { last } = job;
  const [word, tone] = last ? runWord(last.status) : ["", "plain" as const];
  const byClock = job.when.kind !== "files" && job.when.kind !== "allowance";
  const next = !job.is_on ? "Switched off" : !byClock ? "Waiting for it" : job.next.length ? `Next: ${startText(job.next[0], zone)}` : "No other start";
  return (
    <li className="flex items-start gap-3.5 border-b border-line px-4 py-3 last:border-0">
      <span className="mt-0.5">
        <Switch hideLabel label={`${job.name} starts by itself`} on={job.is_on} onChange={(is_on) => attempt(() => patch(`/planned/${job.id}`, { is_on }))} />
      </span>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <button type="button" onClick={onEdit} className="min-w-0 text-left text-sm font-medium wrap-anywhere hover:underline">
            {job.name}
          </button>
          {!job.look_only && (
            <Badge tone="warn" tip="It may change files and run programs, as far as the rules allow.">
              may change things
            </Badge>
          )}
        </div>
        <p className="text-[0.8375rem] text-soft">
          {whenText(job.when, service)}
          {project && ` · ${project}`} · {modeName(job.mode)}
        </p>
        <p className="flex flex-wrap items-center gap-x-3 text-[0.8125rem] text-faint">
          <span>{next}</span>
          {last && (
            <span className="inline-flex items-center gap-1.5">
              Last: <Dot tone={tone} pulse={isActive(last.status)} />
              <Link to={last.conversation_id ? `/chat/${last.conversation_id}` : `/runs/${last.id}`} className="touch:py-1.5">
                {word}, {pcTime(last.created_at, zone)}
              </Link>
            </span>
          )}
        </p>
        {job.note && <p className="mt-0.5 text-[0.8125rem] text-warn">{job.note}</p>}
      </div>
      <IconButton
        small
        icon={Play}
        label="Start it now"
        disabled={!!last && isActive(last.status)}
        onClick={async () => {
          const run = await attempt(() => post<Run>(`/planned/${job.id}/run`));
          if (run) go(`/chat/${run.conversation_id}`);
        }}
      />
      <Pop role="menu" align="end" label={job.name} trigger={(p) => <IconButton small icon={Ellipsis} label="More" {...p} />}>
        {(close) => (
          <Menu
            close={close}
            items={[
              { label: "Change", icon: Pencil, pick: onEdit },
              !!last && { label: "All its runs", icon: History, pick: () => go(`/runs?planned=${job.id}`) },
              {
                label: "Delete",
                icon: Trash2,
                bad: true,
                pick: async () => {
                  const yes = await ask({ title: `Delete ${job.name}?`, text: "It does not start any more. What it has done so far stays, with its chats.", yes: "Delete", bad: true });
                  if (yes !== null) await attempt(() => remove(`/planned/${job.id}`));
                },
              },
            ]}
          />
        )}
      </Pop>
    </li>
  );
}

/** What would keep them from starting. */
export function Needs({ state }: { state: State }) {
  const { stay, autostart } = state.settings.desktop;
  if (!state.desktop || !state.planned || (stay && autostart)) return null;
  return (
    <Notice
      action={
        <span className="flex flex-wrap gap-2">
          {!stay && (
            <Button small onClick={() => attempt(() => change({ desktop: { stay: true } }), "Closing the window leaves the app open from now on.")}>
              Keep going in the background
            </Button>
          )}
          {!autostart && (
            <Button small onClick={() => attempt(() => change({ desktop: { autostart: true } }), "The app starts when you sign in from now on.")}>
              Start when I sign in
            </Button>
          )}
        </span>
      }
    >
      Planned jobs need the app. {!stay && "When you close its window, it ends, and nothing starts any more. "}
      {!autostart && "After a restart of the computer nothing starts until you open the app."}
    </Notice>
  );
}

export function Plans() {
  const { data, error, reload } = usePlanned();
  const { data: state } = useAppState();
  const projects = useProjects().data ?? [];
  const services = new Map(useServices());
  const place = usePlace();
  const [edit, setEdit] = useState<PlannedJob | null>(null);
  if (error) return <Trouble error={error} retry={reload} />;
  if (!data) return <Loading />;
  const close = () => {
    setEdit(null);
    go("/runs/planned", true);
  };
  return (
    <>
      {state && <Needs state={state} />}
      <Card>
        {data.jobs.length ? (
          <ul>
            {data.jobs.map((job) => (
              <JobLine key={job.id} job={job} zone={data.zone} project={projects.find((p) => p.id === job.project_id)?.name} service={(id) => services.get(id)} onEdit={() => setEdit(job)} />
            ))}
          </ul>
        ) : (
          <Empty
            icon={CalendarClock}
            title="Nothing is planned"
            action={
              <Button kind="main" icon={Plus} onClick={() => go("/runs/planned?new")}>
                Plan a job
              </Button>
            }
          >
            For example: a summary every morning, a look at your project after every change, or a long job as soon as a free allowance is back.
          </Empty>
        )}
      </Card>
      <p className="text-[0.8125rem] text-faint">
        They start while this computer is on and awake, and the app is open. They never cost money, whatever is allowed elsewhere.
        {isElsewhere(data.zone) && ` All times here are those of the computer (${data.zone}).`}
      </p>
      {(edit || place.query.has("new")) && <PlanDialog key={edit?.id} job={edit} zone={data.zone} onClose={close} />}
    </>
  );
}

// The form ---------------------------------------------------------------------------------------

function Times({ times, onChange }: { times: string[]; onChange: (t: string[]) => void }) {
  return (
    <div role="group" aria-label="Times" className="flex flex-wrap items-center gap-1.5">
      {times.map((t, i) => (
        <span key={i} className="inline-flex items-center">
          <Input type="time" aria-label="Time" className="w-32! touch:w-38!" value={t} onChange={(e) => onChange(times.map((old, at) => (at === i ? e.target.value : old)))} />
          {times.length > 1 && <IconButton small icon={X} label="Take this time away" onClick={() => onChange(times.filter((_, at) => at !== i))} />}
        </span>
      ))}
      <Button small kind="quiet" icon={Plus} onClick={() => onChange([...times, "17:00"])}>
        Another time
      </Button>
    </div>
  );
}

function Days({ days, onChange }: { days: number[]; onChange: (d: number[]) => void }) {
  const all = !days.length || days.length === 7;
  const chip = (on: boolean) => cx("h-8 rounded-lg border px-2.5 text-[0.8125rem] transition-colors touch:h-10", on ? "border-accent bg-tint font-medium text-accent" : "border-strong text-soft hover:bg-sunken hover:text-text");
  return (
    <div role="group" aria-label="Days" className="flex flex-wrap gap-1.5">
      <button type="button" aria-pressed={all} className={chip(all)} onClick={() => onChange([])}>
        Every day
      </button>
      {DAYS.map((name, i) => {
        const on = !all && days.includes(i + 1);
        return (
          <button key={name} type="button" aria-label={name} aria-pressed={on} className={chip(on)} onClick={() => onChange(all ? [i + 1] : on ? days.filter((d) => d !== i + 1) : [...days, i + 1])}>
            {name.slice(0, 3)}
          </button>
        );
      })}
    </div>
  );
}

/** When it would start, as the engine sees it. */
function useNext(form: Form) {
  const [next, setNext] = useState<{ next: number[]; problem: string | null }>({ next: [], problem: null });
  const text = JSON.stringify(whenOf(form));
  useEffect(() => {
    let here = true;
    const t = setTimeout(() => {
      post<typeof next>("/planned/next", { when: JSON.parse(text) }).then(
        (n) => here && setNext(n),
        () => {},
      );
    }, 200);
    return () => {
      here = false;
      clearTimeout(t);
    };
  }, [text]);
  return next;
}

function WhenFields({ form, onChange, services, zone }: { form: Form; onChange: (f: Partial<Form>) => void; services: [string, string][]; zone: string | null }) {
  const { next, problem } = useNext(form);
  const row = (children: ReactNode) => <div className="flex flex-wrap items-end gap-3">{children}</div>;
  return (
    <div className="flex flex-col gap-3">
      <Field label="When does it start?">{(id) => <Select id={id} value={form.kind} options={KINDS} onPick={(kind) => onChange({ kind })} />}</Field>
      {form.kind === "week" && (
        <>
          <Days days={form.days} onChange={(days) => onChange({ days })} />
          <Times times={form.times} onChange={(times) => onChange({ times })} />
        </>
      )}
      {form.kind === "month" && (
        <>
          <Field label="Day of the month" note="A shorter month has its last day instead.">
            {(id) => <Input id={id} className="w-20!" inputMode="numeric" value={form.day} onChange={(e) => onChange({ day: e.target.value })} />}
          </Field>
          <Times times={form.times} onChange={(times) => onChange({ times })} />
        </>
      )}
      {form.kind === "every" &&
        row(
          <>
            <Field label="Every">{(id) => <Input id={id} className="w-20!" inputMode="decimal" value={form.amount} onChange={(e) => onChange({ amount: e.target.value })} />}</Field>
            <Select aria-label="Unit" className="w-auto!" value={form.unit} options={[["1", "minutes"], ["60", "hours"], ["1440", "days"]]} onPick={(unit) => onChange({ unit })} />
          </>,
        )}
      {form.kind === "once" && <Field label="Day and time">{(id) => <Input id={id} type="datetime-local" className="w-60!" value={form.at} onChange={(e) => onChange({ at: e.target.value })} />}</Field>}
      {form.kind === "files" &&
        row(
          <>
            <Field label="Which files" note="Empty: all of the project. Or a pattern, such as *.md or src/**/*.ts.">
              {(id) => <Input id={id} className="font-mono" value={form.pattern} placeholder="All" onChange={(e) => onChange({ pattern: e.target.value })} />}
            </Field>
            <Field label="Seconds without a change" note="So that it does not start while you are still working.">
              {(id) => <Input id={id} className="w-24!" inputMode="numeric" value={form.calm} onChange={(e) => onChange({ calm: e.target.value })} />}
            </Field>
          </>,
        )}
      {form.kind === "allowance" && (
        <Field label="Of which service" note="It starts when an allowance was used up and at least half of it is there again.">
          {(id) => <Select id={id} value={form.account} options={[["", "Any of them"], ...services]} onPick={(account) => onChange({ account })} />}
        </Field>
      )}
      {problem ? (
        <p className="text-[0.8125rem] text-bad">{problem}</p>
      ) : (
        next.length > 0 && (
          <p className="text-[0.8125rem] text-soft">
            It starts {next.map((t) => startText(t, zone)).join("; ")}
            {next.length > 2 && " and so on"}.
          </p>
        )
      )}
    </div>
  );
}

/** `job`: the one to change. Without it a new one is planned. */
export function PlanDialog({ job, zone, onClose }: { job: PlannedJob | null; zone: string | null; onClose: () => void }) {
  const { data: state } = useAppState();
  const projects = useProjects().data ?? [];
  const services = useServices();
  const [text, setText] = useState(job?.text ?? "");
  const [name, setName] = useState(job?.name ?? "");
  const [form, setForm] = useState(() => formOf(job?.when));
  const [mode, setMode] = useState<Mode>(job?.mode ?? "smart");
  const [project, setProject] = useState(job?.project_id ?? null);
  const [route, setRoute] = useState(job?.route_id ?? null);
  const [lookOnly, setLookOnly] = useState(job?.look_only ?? true);
  const [makeUp, setMakeUp] = useState(job?.make_up ?? true);
  const [sameChat, setSameChat] = useState(job?.same_chat ?? false);
  const [most, setMost] = useState(job?.requests ? String(job.requests) : "");
  const [busy, setBusy] = useState(false);
  const rights = PERMISSIONS.find(([id]) => id === projects.find((p) => p.id === project)?.permission_mode);
  const folderless = form.kind === "files" && !project;
  const save = async () => {
    setBusy(true);
    const begins = whenOf(form);
    // Whoever gives another moment to a job that was only for once wants it to start then.
    const again = job && !job.is_on && begins.kind === "once" && JSON.stringify(begins) !== JSON.stringify(job.when);
    const body = {
      text,
      name,
      mode,
      when: begins,
      project_id: project ?? "",
      route_id: route ?? "",
      look_only: lookOnly,
      make_up: makeUp,
      same_chat: sameChat,
      requests: Math.max(Math.round(Number(most)) || 0, 0),
      is_on: again ? true : undefined,
    };
    const saved = await attempt(() => (job ? patch<PlannedJob>(`/planned/${job.id}`, body) : post<PlannedJob>("/planned", body)));
    setBusy(false);
    if (!saved) return;
    toast(saved.next.length ? `Planned. It starts ${startText(saved.next[0], zone)}.` : "Saved.");
    onClose();
  };
  return (
    <Dialog
      title={job ? "Change this job" : "Plan a job"}
      width="40rem"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" busy={busy} disabled={!text.trim() || folderless} onClick={save}>
            {job ? "Save" : "Plan it"}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label="What should be done?" note="Say it so that it can be done without you. Nobody may be there to ask.">
          {(id) => <TextArea id={id} autoFocus={!job} value={text} rows={3} placeholder="For example: Read the folder “feedback” and tell me in five lines what is new since yesterday." onChange={(e) => setText(e.target.value)} />}
        </Field>
        <WhenFields form={form} onChange={(f) => setForm({ ...form, ...f })} services={services} zone={zone} />
        <div>
          <div className="mb-1 text-[0.8125rem] font-medium">How, where and with what</div>
          <div className="-ml-2 flex flex-wrap items-center gap-1">
            <ModePicker mode={mode} onPick={setMode} />
            <ProjectPicker project={project} onPick={setProject} />
            <ModelPicker route={route} onPick={setRoute} />
          </div>
          {folderless && <p className="mt-1 text-[0.8125rem] text-bad">Choose the project whose files start it.</p>}
        </div>
        <Switch
          on={lookOnly}
          onChange={setLookOnly}
          label="It may only look"
          note={
            lookOnly
              ? "It reads and searches and changes nothing. Its answer says what it would change."
              : `It may change files and run programs${rights ? `, as far as the project allows (“${rights[1]}”)` : ""}. What needs your OK waits until you are back.`
          }
        />
        <Field label="Name" note="It stands above its chats.">
          {(id) => <Input id={id} value={name} placeholder="The beginning of the text" onChange={(e) => setName(e.target.value)} />}
        </Field>
        <Fold title="More" open={!!job && (!job.make_up || job.same_chat || job.requests > 0)}>
          <div className="flex flex-col gap-3.5 pt-1">
            <Switch on={makeUp} onChange={setMakeUp} label="Make up for a missed start" note="If the app was not running then, the job starts as soon as it is back. Only once, however many starts were missed." />
            <Switch on={sameChat} onChange={setSameChat} label="Always the same chat" note="The answers then stand below each other, and models can read the earlier ones. Otherwise every start begins a new chat, and the one before goes to the archive." />
            <Field label="Requests, at most" note="So that one start cannot use up all your free allowances.">
              {(id) => <Input id={id} className="w-28!" inputMode="numeric" value={most} placeholder={String(state?.settings.agents.run_requests || "no limit")} onChange={(e) => setMost(e.target.value)} />}
            </Field>
          </div>
        </Fold>
      </div>
    </Dialog>
  );
}
