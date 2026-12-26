// Which PC does which kind of work.

import { Cpu, Plus } from "lucide-react";
import type { ReactNode } from "react";
import { HERE, all, away, choices } from "../../lib/pcs";
import { change } from "../../lib/state";
import type { PcsView, State } from "../../lib/types";
import { Button, Card, Empty, Link, Select, attempt } from "../../ui";
import { KINDS } from "../models";

const NOTES: Record<string, string> = {
  chat: "Questions and answers in a chat",
  coding: "Writing, changing and testing programs",
  reasoning: "Thinking something through, step by step",
  writing: "Texts, letters, documentation",
  extraction: "Also the summaries and translations that you ask for",
  vision: "Looking at pictures",
  review: "A second look at what another model has made",
  tool_agent: "Looking things up in files and on the web",
  orchestration: "Splitting a big job into parts",
};
type Work = [id: string, name: string, note: string];
const WORK: Work[] = [...KINDS.map(([id, name]): Work => [id, name, NOTES[id]]), ["small", "Summaries in between", "Of long chats and documents, so that the rest fits in what a model can read"]];
const SPEECH: Work[] = [
  ["listen", "Listening", "Writes down what you say"],
  ["read", "Reading aloud", "Reads answers to you"],
];
const FINDING: Work[] = [["find", "Finding by meaning", "Reads your notes, and the files of projects that want it, so that they are found in other words, too"]];
const WHEN: ["last" | "mixed" | "first" | "never", string][] = [
  ["last", "When the free ones elsewhere are used up"],
  ["mixed", "Like all others"],
  ["first", "Before all others"],
  ["never", "Only when I pick one"],
];

/** Wide enough for the name of a PC and of a model on it. */
const WIDE = "w-80! max-sm:w-full!";

function Line({ label, note, children }: { label: string; note: ReactNode; children: ReactNode }) {
  return (
    <li className="flex flex-wrap items-center gap-x-6 gap-y-2 border-b border-line px-4 py-3 last:border-0">
      <div className="min-w-56 flex-1 text-sm">
        {label}
        <div className="text-[0.8125rem] text-faint">{note}</div>
      </div>
      {children}
    </li>
  );
}

export function Work({ v, state, onAdd }: { v: PcsView; state: State; onAdd: () => void }) {
  const { pcs, routing } = state.settings;
  const give = (work: string, who: string) => attempt(() => change({ pcs: { work: { [work]: who || null } } }));
  const line = ([id, name, note]: Work, options: [string, string][]) => {
    const now = pcs.work[id] ?? "";
    const gone = away(v, now);
    return (
      <Line key={id} label={name} note={gone ? <span className="text-warn">{gone.name} is away. Until it is back, others do this.</span> : note}>
        <Select aria-label={name} className={WIDE} value={now} options={options} onPick={(who) => give(id, who)} />
      </Line>
    );
  };
  if (!all(v).some((pc) => pc.about.models.length))
    return (
      <Card>
        <Empty
          icon={Cpu}
          title="None of your PCs has a model yet"
          action={
            <Button icon={Plus} onClick={onAdd}>
              Add a PC
            </Button>
          }
        >
          Get one for this computer under <Link to="/pcs">PCs and models</Link>, or let another PC of yours help. Then you can say here who does what.
        </Empty>
      </Card>
    );
  return (
    <>
      <p className="max-w-2xl text-sm text-soft">
        Give a kind of work to one of your PCs or to one model there, and it goes there first. Different PCs work at the same time, so one can write code while another one checks it. If a PC is away or cannot do something, another model takes over.
      </p>
      <Card>
        <ul aria-label="Kinds of work">{WORK.map((w) => line(w, choices(v, w[0], pcs.work[w[0]] ?? "")))}</ul>
      </Card>
      {v.helpers.length > 0 && (
        <>
          {([["Voice", SPEECH], ["Brain", FINDING]] as const).map(([title, works]) => (
            <section key={title} aria-label={title} className="flex flex-col gap-3">
              <h2 className="text-base">{title}</h2>
              <Card>
                <ul>{works.map((w) => line(w, [["", HERE.title], ...v.helpers.map((h): [string, string] => [h.id, h.name])]))}</ul>
              </Card>
            </section>
          ))}
        </>
      )}
      <section aria-label="Everything else" className="flex flex-col gap-3">
        <h2 className="text-base">Everything else</h2>
        <Card>
          <ul>
            <Line label="Models on your own PCs answer" note="They cost nothing and need no internet, but your computer does the work. A model that you pick yourself always answers.">
              <Select aria-label="Models on your own PCs answer" className={WIDE} value={routing.own_computers} options={WHEN} onPick={(when) => attempt(() => change({ routing: { own_computers: when } }))} />
            </Line>
          </ul>
        </Card>
      </section>
    </>
  );
}
