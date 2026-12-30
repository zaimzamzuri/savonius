// One model that is on a PC of the user.

import { Brain, CircleStop, Eye, FileText, Gauge, ListChecks, MessageSquare, MoreHorizontal, Play, SlidersHorizontal, Trash2, Wrench, Zap } from "lucide-react";
import { useState } from "react";
import { get, post, query } from "../../lib/api";
import { brief, percent, size, when } from "../../lib/format";
import { TITLES, engineOf, fitOf, gain, lies, oneMemory, runnerOf, speeds } from "../../lib/local";
import { type At, routeOf, useAt } from "../../lib/pcs";
import { go } from "../../lib/route";
import type { Facts, LocalModel, LocalView } from "../../lib/types";
import { Badge, Button, Card, Dialog, Dot, IconButton, Link, Menu, Notice, Pop, type Tone, ask, attempt } from "../../ui";
import { Wrong } from "./engine";
import { FoundDialog, OptimizeDialog } from "./optimize";
import { TuningDialog } from "./tuning";

export function Abilities({ facts, sees }: { facts: Pick<Facts, "tools" | "thinks">; sees: boolean }) {
  return (
    <span className="inline-flex items-center gap-1.5 text-faint">
      {sees && <Eye size={14} role="img" aria-label="Sees pictures" data-tip="Sees pictures" />}
      {facts.tools && <Wrench size={13} role="img" aria-label="Uses tools" data-tip="Uses tools" />}
      {facts.thinks && <Brain size={14} role="img" aria-label="Thinks before it answers" data-tip="Thinks before it answers" />}
    </span>
  );
}

const STATES: Record<LocalModel["state"], [Tone, string]> = {
  off: ["plain", "not in memory"],
  loading: ["accent", "is being loaded"],
  ready: ["good", "in memory"],
  busy: ["good", "is answering"],
  leaving: ["plain", "is leaving the memory"],
};

/** With the files that help it, except for those that another model needs as well. All of these leave the drive together. */
const whole = (m: LocalModel, all: LocalModel[]) => {
  const others = new Set(all.flatMap((o) => (o.id === m.id ? [] : [...o.eyes, ...o.helpers].map((f) => f.path))));
  return [...m.eyes, ...m.helpers].reduce((n, f) => (others.has(f.path) ? n : n + f.size), m.size);
};
/** `what`: how it is called. */
export async function forget(at: At, id: string, what: string, bytes: number, more = "") {
  const yes = await ask({ title: `Delete ${what}?`, text: `Its files are deleted from ${at.id ? `the drive of ${at.name}` : "the drive"}, ${size(bytes)}.${more}`, yes: "Delete", bad: true });
  if (yes !== null) await attempt(() => post(`${at.base}/models/delete`, { id }), "Deleted.");
}

/** What the small ones do, and where they are set up. */
export const SMALL: Partial<Record<LocalModel["facts"]["part"], [does: string, name: string, to: string]>> = {
  listener: ["Writes down what you say", "Settings, Voice", "/settings/voice"],
  reader: ["Reads answers aloud", "Settings, Voice", "/settings/voice"],
  embedding: ["Finds notes and places in files by what they mean", "the page Brain", "/brain"],
};
/** One that helps the app. It starts by itself, so there is nothing to load or to set here. */
export function SmallCard({ m, all }: { m: LocalModel; all: LocalModel[] }) {
  const at = useAt();
  const [does, name, to] = SMALL[m.facts.part]!;
  const bytes = whole(m, all);
  return (
    <Card className="flex flex-wrap items-center gap-3 p-4">
      <div className="min-w-64 flex-1">
        <h3 className="text-[0.95rem]">{m.title}</h3>
        <p className="mt-0.5 text-[0.8375rem] text-soft">
          {m.coming ? "Its files are still on their way" : does} · {size(bytes)} · set up in <Link to={to}>{name}</Link>
        </p>
      </div>
      {!m.coming && <IconButton small icon={Trash2} label={`Delete ${m.title}`} onClick={() => forget(at, m.id, m.title, bytes)} />}
    </Card>
  );
}

type Open = "settings" | "optimize" | "found" | null;
export function ModelCard({ m, v, idle, minutes }: { m: LocalModel; v: LocalView; idle: number; minutes: number }) {
  const at = useAt();
  const [open, setOpen] = useState<Open>(null);
  const [log, setLog] = useState<string | null>(null);
  const close = () => setOpen(null);
  const [tone, word] = STATES[m.state];
  const [fitTone, fit, fitNote] = fitOf(m.fit, v.machine, m.runs);
  const one = oneMemory(v.machine);
  const here = m.state === "ready" || m.state === "busy";
  const runner = runnerOf(m);
  const able = engineOf(v, runner)?.state === "ready" && !v.optimizing && !m.coming;
  // Optimize tries out the settings of llama.cpp. The others have none of them.
  const tunes = !(runner in TITLES) || runner === "llama";
  const program = TITLES[runner] ?? TITLES.llama;
  const load = (anyway = false) => attempt(() => post(`${at.base}/models/start`, { id: m.id, anyway }));
  const leave = () => attempt(() => post(`${at.base}/models/stop`, { id: m.id }));
  // The numbers of Optimize belong to the settings it found. With others they say nothing.
  const o = m.outcome;
  const measured = o && JSON.stringify(o.after.tuning) === JSON.stringify(m.tuning) ? o : null;
  const faster = measured ? gain(measured) : 0;
  const where = m.ran ? lies(m.ran.taken, m.tuning.eyes_in_ram, one) : "";
  return (
    <Card className="flex flex-col gap-2.5 p-4">
      <div className="flex flex-wrap items-start gap-3">
        <div className="min-w-64 flex-1">
          <h3 className="flex flex-wrap items-center gap-2 text-[0.95rem]">
            <Dot tone={tone} pulse={m.state === "loading" || m.state === "busy"} />
            {m.title}
            <Badge tone={fitTone} tip={fitNote}>
              {fit}
            </Badge>
            {runner !== m.runs && <Badge tip="It runs this model in the place of llama.cpp. You change that in the settings.">{program}</Badge>}
            <Abilities facts={m.facts} sees={!!m.facts.sees || (m.eyes.length > 0 && m.tuning.eyes !== "")} />
          </h3>
          <p className="mt-0.5 text-[0.8375rem] text-soft">
            {m.coming ? "Its files are still on their way" : word} · {size(m.size)} · remembers {brief(m.context)} tokens · {where || `needs about ${size(m.need.all)} of memory`}
          </p>
          {measured && (
            <p className="text-[0.8375rem] text-soft">
              {speeds(measured.after)}
              {faster >= 0.01 && <span className="text-good">, {percent(faster)} faster since Optimize</span>}
              {m.tuned_at && <span className="text-faint"> (measured {when(m.tuned_at)})</span>}
            </p>
          )}
          {!o && able && tunes && !m.problem && <p className="text-[0.8375rem] text-faint">Runs with the usual settings. Optimize finds the best ones for {at.name}.</p>}
        </div>
        <div className="flex items-center gap-1.5">
          {m.state === "loading" || here ? (
            <Button small icon={CircleStop} tip={here ? "Gives its memory back. The next question loads it again." : undefined} onClick={leave}>
              {here ? "Take it out" : "Stop"}
            </Button>
          ) : (
            <Button small icon={Play} tip="The first question does this by itself" disabled={!able || m.state === "leaving"} onClick={() => load()}>
              Load it
            </Button>
          )}
          {tunes && (
            <Button small kind={o && m.tuned_here !== false ? "plain" : "main"} icon={Gauge} disabled={!able} onClick={() => setOpen("optimize")}>
              Optimize
            </Button>
          )}
          <Pop role="menu" align="end" label={`More for ${m.title}`} trigger={(p) => <IconButton {...p} small icon={MoreHorizontal} label={`More for ${m.title}`} />}>
            {(shut) => (
              <Menu
                close={shut}
                items={[
                  { label: "Use in a chat", icon: MessageSquare, pick: () => go(`/chat?model=${encodeURIComponent(routeOf(at, m.id))}`) },
                  { label: "Settings", icon: SlidersHorizontal, note: m.runs === "llama" || tunes ? "Memory, graphics, threads and more, by hand" : "Memory, and answers at the same time", disabled: !!v.optimizing, pick: () => setOpen("settings") },
                  o && { label: "What Optimize found", icon: ListChecks, pick: () => setOpen("found") },
                  !here && able && { label: "Load it anyway", icon: Zap, note: "Also when the free memory looks too small", pick: () => void load(true) },
                  here && { label: `What ${program} wrote`, icon: FileText, pick: () => void attempt(() => get<{ text: string }>(`${at.base}/log${query({ id: m.id })}`).then((l) => setLog(l.text))) },
                  { label: "Delete", icon: Trash2, bad: true, line: true, disabled: !!v.optimizing, pick: () => void forget(at, m.id, m.title, whole(m, v.models), " The chats with it stay.") },
                ]}
              />
            )}
          </Pop>
        </div>
      </div>
      {m.problem && !m.coming && <Wrong text={m.problem} />}
      {m.tuned_here === false && able && (
        <Notice
          action={
            <Button small icon={Gauge} onClick={() => setOpen("optimize")}>
              Optimize again
            </Button>
          }
        >
          The graphics, their driver or llama.cpp have changed since Optimize ran. Other settings may be better now.
        </Notice>
      )}
      {open === "optimize" && <OptimizeDialog m={m} minutes={minutes} onClose={close} />}
      {open === "found" && o && <FoundDialog m={m} one={one} onClose={close} />}
      {open === "settings" && <TuningDialog m={m} one={one} idle={idle} choice={engineOf(v, "betelgeuse")?.state === "ready"} onClose={close} />}
      {log !== null && (
        <Dialog title={`What ${program} wrote about ${m.title}`} width="52rem" onClose={() => setLog(null)}>
          <pre className="max-h-[60vh] overflow-auto rounded-lg bg-sunken p-3 text-[0.78rem] whitespace-pre-wrap">{log || "Nothing so far."}</pre>
        </Dialog>
      )}
    </Card>
  );
}
