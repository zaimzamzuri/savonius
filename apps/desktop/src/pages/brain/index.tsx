// The Brain: everything the app keeps for later chats, and how it gets there. The models themselves never learn.

import { Download as Get, FileDown, FileUp } from "lucide-react";
import { useState } from "react";
import { post } from "../../lib/api";
import { sumOf, useFinder } from "../../lib/brain";
import { useData } from "../../lib/data";
import { plural, size } from "../../lib/format";
import { Outside } from "../../lib/markdown";
import { HERE, OnPc, there } from "../../lib/pcs";
import { change } from "../../lib/state";
import type { BrainPage, Finder, State } from "../../lib/types";
import { Badge, Bar, Button, Card, Link, Page, attempt } from "../../ui";
import { Download } from "../local/download";
import { Export, Import } from "./move";
import { NoteList } from "./notes";

const LEARNS = {
  all: "After a chat or a job has come to rest, a free model writes down the facts, decisions and lessons in it.",
  jobs: "After a job with tools or in a project has come to rest, a free model writes down the facts, decisions and lessons in it. Other chats are left alone.",
  off: "Nothing is written down by itself. Your own notes, and what you tell a model to remember, still count.",
};

function Learning({ state }: { state: State }) {
  const { brain } = state.settings;
  return (
    <Card className="p-4 text-sm">
      <h2 className="mb-1.5 text-[0.95rem]">{brain.learn === "off" ? "It does not learn by itself" : "It learns by itself"}</h2>
      <p className="text-[0.8375rem] text-soft">{LEARNS[brain.learn]}</p>
      <p className="mt-1.5 text-[0.8375rem] text-soft">
        {brain.ask === "all" ? "Everything it learns waits for your OK." : "What comes from chats with web pages, files from elsewhere or a messenger waits for your OK."}
      </p>
      <Link to="/settings/brain" className="mt-2 inline-block text-[0.8375rem] touch:py-2">
        Change
      </Link>
    </Card>
  );
}

/** The small model that finds by meaning: what it does, how far it is, and one click to get it. */
export function FindingCard({ state, v }: { state: State; v: Finder }) {
  const model = v.models[0];
  const pc = v.places.find;
  const { all, ready } = v.notes;
  const wanted = state.settings.brain.meaning;
  const engine = pc?.engine ?? v.engine;
  const missing = !model?.here;
  const coming = model?.coming;
  const waits = engine.state !== "ready";
  // The program that runs it is being fetched.
  const comes = "work" in engine && !!engine.work;
  return (
    <Card className="p-4 text-sm">
      <h2 className="mb-1.5 flex items-center gap-2 text-[0.95rem]">
        Finding by meaning {v.works && <Badge tone="good">On</Badge>}
      </h2>
      <p className="text-[0.8375rem] text-soft">
        Notes are found by their words. With a small model on {pc ? pc.name : "this PC"} they are also found when you say it in other words or in another language, and so are places in the files of a project.
      </p>
      {!wanted ? (
        <Button small className="mt-2.5" onClick={() => attempt(() => change({ brain: { meaning: true } }))}>
          Switch it on
        </Button>
      ) : coming ? (
        <div className="mt-2.5">
          <OnPc value={pc ? there(pc) : HERE}>
            <Download d={coming} name={model.name} />
          </OnPc>
        </div>
      ) : comes ? (
        <p className="mt-2.5 text-[0.8125rem] text-faint">llama.cpp, which runs it, is on its way.</p>
      ) : missing || waits ? (
        <>
          <Button small icon={Get} className="mt-2.5" onClick={() => attempt(() => post("/brain/meaning"))}>
            {missing ? `Get it, ${size(model?.size ?? 0)}` : "Install llama.cpp"}
          </Button>
          {model && (
            <p className="mt-1.5 text-[0.8125rem] text-faint">
              {model.name}, licence {model.licence}, <Outside href={model.page}>its page</Outside>. It works on the processor, only when nothing else is going on.
            </p>
          )}
        </>
      ) : (
        all > 0 && (
          <div className="mt-2.5 text-[0.8125rem] text-faint">
            {ready < all ? (
              <>
                <Bar done={ready} all={all} label="Notes that are ready" />
                <p className="mt-1.5">
                  {ready} of {plural(all, "note")} are ready. The rest follows when nothing else is going on.
                </p>
              </>
            ) : (
              `All ${plural(all, "note")} are ready.`
            )}
          </div>
        )
      )}
      <p className="mt-2 text-[0.8125rem] text-faint">For the files of a project there is a switch in its settings.</p>
    </Card>
  );
}

export default function Brain({ state }: { state: State }) {
  const [moving, setMoving] = useState<"in" | "out" | null>(null);
  const finder = useFinder().data;
  const counts = useData<BrainPage>("/brain?limit=1", "notes").data?.counts ?? [];
  const all = sumOf(counts, "notes");
  return (
    <Page
      title="Brain"
      about="What the app remembers for later chats. The models themselves never learn: this notebook grows beside them, and whichever model answers gets the notes that fit."
    >
      <div className="grid gap-5 lg:grid-cols-[minmax(0,1fr)_19rem]">
        <NoteList />
        <div className="flex flex-col gap-5">
          <Learning state={state} />
          {finder && <FindingCard state={state} v={finder} />}
          <Card className="p-4 text-sm">
            <h2 className="mb-1.5 text-[0.95rem]">To another PC and back</h2>
            <p className="text-[0.8375rem] text-soft">One file takes your notes along. Coming in, they join what is there, and nothing is doubled.</p>
            <div className="mt-2.5 flex flex-wrap gap-2">
              <Button small icon={FileDown} disabled={!all} onClick={() => setMoving("out")}>
                Export
              </Button>
              <Button small icon={FileUp} onClick={() => setMoving("in")}>
                Import
              </Button>
            </div>
          </Card>
        </div>
      </div>
      {moving === "out" && <Export counts={counts} brand={state.brand} onClose={() => setMoving(null)} />}
      {moving === "in" && <Import onClose={() => setMoving(null)} />}
    </Page>
  );
}
