// For the settings: the models that listen and read aloud, the voices they have, and the microphones of this computer.
// The models may be on another PC of the user, and then all of it is asked and changed there.

import { Download as Get, Trash2, Volume2, VolumeX } from "lucide-react";
import { useEffect, useState } from "react";
import { post } from "../lib/api";
import { size } from "../lib/format";
import { Outside } from "../lib/markdown";
import { OnPc, useAt } from "../lib/pcs";
import { change } from "../lib/state";
import type { VoiceModel, VoiceView } from "../lib/types";
import { askForIt, doer, engines, microphones, quiet, read, reading, ready } from "../lib/voice";
import { Badge, Button, IconButton, Link, Notice, Select, attempt } from "../ui";
import { Download } from "./local/download";
import { forget } from "./local/model";

export function Model({ m, used }: { m: VoiceModel; used: boolean }) {
  const at = useAt();
  const use = () => change({ voice: m.does === "listen" ? { listens: m.id } : { reads: m.id } });
  // Until it is here, the one that is used now goes on.
  const get = () => attempt(() => use().then(() => post("/voice/setup", { models: [m.id] })));
  if (m.coming)
    return (
      <li>
        <Download d={m.coming} name={m.name} />
      </li>
    );
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-1.5">
      <div className="min-w-56 flex-1">
        <div className="flex items-center gap-2 text-sm font-medium">
          {m.name} {used && <Badge tone="good">In use</Badge>}
        </div>
        <div className="max-w-xl text-[0.8125rem] text-faint">
          {m.about} {size(m.size)}, licence {m.licence}, <Outside href={m.page}>its page</Outside>.
        </div>
        {!m.fits && <div className="text-[0.8125rem] text-warn">{at.title} does not have enough graphics memory to spare.</div>}
      </div>
      {!m.here ? (
        <Button small icon={Get} disabled={!m.fits} onClick={get}>
          Get it
        </Button>
      ) : (
        <span className="flex items-center gap-1.5">
          {!used && (
            <Button small onClick={() => attempt(use)}>
              Use it
            </Button>
          )}
          {m.file && <IconButton small icon={Trash2} label={`Delete ${m.name}`} onClick={() => forget(at, m.file!, m.name, m.size)} />}
        </span>
      )}
    </li>
  );
}

/** What is there, what is used, and what can be brought. */
export function VoiceModels({ v }: { v: VoiceView }) {
  const kinds = [["listen", "Writes down what you say"], ["read", "Reads answers aloud"]] as const;
  return (
    <>
      {kinds.map(([does, title]) => (
        <section key={does} aria-label={title} className="border-b border-line px-4 py-3">
          <h3 className="mb-2.5 text-sm">
            {title}
            {doer(v, does).id && (
              <span className="font-normal text-soft">
                , on <Link to="/pcs/work">{doer(v, does).name}</Link>
              </span>
            )}
          </h3>
          <OnPc value={doer(v, does)}>
            <ul className="flex flex-col gap-3">
              {v.models
                .filter((m) => m.does === does)
                .map((m) => (
                  <Model key={m.id} m={m} used={m.here && (m.id === v.listens || m.id === v.reads)} />
                ))}
            </ul>
          </OnPc>
        </section>
      ))}
      {v.models.some((m) => m.here) &&
        engines(v).map(({ at, engine }) => (
          <div key={at.id} className="border-b border-line px-4 py-3">
            {engine.work ? (
              <Notice>llama.cpp, which runs these models, is on its way to {at.name}.</Notice>
            ) : (
              <Notice tone="warn" action={<Button small icon={Get} onClick={() => attempt(() => post("/voice/setup", { models: [] }))}>Install it</Button>}>
                llama.cpp, which runs these models, is not on {at.name}.
              </Notice>
            )}
          </div>
        ))}
    </>
  );
}

const SAMPLE = "Hello. This is how I read your answers aloud.";

export function Speakers({ v, value, onPick }: { v: VoiceView; value: string; onPick: (id: string) => void }) {
  const m = v.models.find((m) => m.id === v.reads)!;
  const on = reading.use()?.run === SAMPLE;
  // Nobody can stop it from another page.
  useEffect(() => quiet, []);
  return (
    <span className="flex items-center gap-1.5">
      <Select aria-label="Voice" className="w-auto!" value={m.speakers.some((s) => s.id === value) ? value : (m.speakers[0]?.id ?? "")} options={m.speakers.map((s) => [s.id, s.name])} onPick={onPick} />
      <IconButton icon={on ? VolumeX : Volume2} label={on ? "Stop" : "Listen to it"} disabled={!ready(v, m.id)} onClick={() => (on ? quiet() : read(SAMPLE, "settings", SAMPLE, v))} />
    </span>
  );
}

export function Microphones({ value, desktop, onPick }: { value: string; desktop: boolean; onPick: (name: string) => void }) {
  const [names, setNames] = useState<string[]>([]);
  const look = () => void microphones().then((all) => setNames([...new Set(all.map((d) => d.label))]), () => {});
  useEffect(() => {
    const { mediaDevices } = navigator;
    look();
    mediaDevices?.addEventListener("devicechange", look);
    return () => mediaDevices?.removeEventListener("devicechange", look);
  }, []);
  if (!names.length)
    return (
      <Button small onClick={() => attempt(() => askForIt(desktop)).then(look)}>
        {value || "Choose another one"}
      </Button>
    );
  const gone: [string, string][] = value && !names.includes(value) ? [[value, `${value} (not there now)`]] : [];
  return <Select aria-label="Microphone" className="w-72!" value={value} options={[["", "The one that the system uses"], ...names.map((n): [string, string] => [n, n]), ...gone]} onPick={onPick} />;
}
