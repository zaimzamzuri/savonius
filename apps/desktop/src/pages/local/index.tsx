// The models on one PC of the user: what it has, llama.cpp and what runs beside it, the models that are there, and where to get more.

import { Cpu, FolderOpen, Gpu, HardDrive, type LucideIcon, MemoryStick, Plug } from "lucide-react";
import { useEffect, useState } from "react";
import { far, post } from "../../lib/api";
import { useData } from "../../lib/data";
import { plural, size } from "../../lib/format";
import { TITLES, builtIn, engineOf, known, oneMemory } from "../../lib/local";
import { type Local, changeLocal, topicOf, useAt } from "../../lib/pcs";
import { go } from "../../lib/route";
import type { LocalView } from "../../lib/types";
import { Button, Card, Empty, Input, Loading, Notice, Trouble, attempt, toast } from "../../ui";
import { Browse } from "../../ui/folder";
import { Download } from "./download";
import { EngineCard, beside } from "./engine";
import { type Bring, Find, Recommended } from "./find";
import { ModelCard, SMALL, SmallCard } from "./model";
import { Optimizing } from "./optimize";
import { ForStrata } from "./strata";

const KINDS = { ssd: "SSD", disk: "hard disk, slow to load from", unknown: "" };

/** What matters of it, in four numbers. */
function Computer({ v }: { v: LocalView }) {
  const { cards, memory, processor } = v.machine;
  const [card] = cards;
  const inside = builtIn(v);
  // The longest one: on a Mac every other drive lies in a folder of the first.
  const drive = v.drives.filter((d) => v.folder.path.toLowerCase().startsWith(d.path.toLowerCase())).sort((a, b) => b.path.length - a.path.length)[0];
  const tiles: [LucideIcon, string, string, string, string?][] = [
    [
      Gpu,
      card?.shared || inside ? "Graphics part" : "Graphics card",
      card ? known(card.name) : inside ? known(inside.name) : "None for models",
      card?.shared ? `Works in the RAM, with up to ${size(card.memory)} of it` : card ? [size(card.memory), card.free !== null && `${size(card.free)} free`, cards.length > 1 && plural(cards.length - 1, "more card")].filter(Boolean).join(", ") : inside ? "In the processor. OpenVINO works with it" : "The processor does the work",
      inside?.name ?? (card && [`${card.name}${card.driver && `, driver ${card.driver}`}`, ...cards.slice(1).map((c) => c.name)].join("\n")),
    ],
    [MemoryStick, "RAM", size(memory.total), `${size(memory.free)} free`],
    [Cpu, "Processor", known(processor.name) || "Not known", plural(processor.cores, "core"), processor.name],
    [HardDrive, "Drive for models", drive?.name || drive?.path || v.folder.path, [v.folder.room !== null && `${size(v.folder.room)} free`, drive && KINDS[drive.kind]].filter(Boolean).join(", ")],
  ];
  return (
    <dl className="grid grid-cols-2 gap-3 lg:grid-cols-4">
      {tiles.map(([Glyph, name, what, more, tip]) => (
        <Card key={name} className="flex items-start gap-3 px-4 py-3">
          <Glyph size={18} strokeWidth={1.7} aria-hidden className="mt-0.5 shrink-0 text-accent" />
          <div className="min-w-0">
            <dt className="text-[0.78rem] text-faint">{name}</dt>
            <dd className="text-sm">
              <span className="block truncate font-medium" data-tip={tip || what}>
                {what}
              </span>
              <span className="block text-[0.8125rem] text-soft">{more}</span>
            </dd>
          </div>
        </Card>
      ))}
    </dl>
  );
}

/** The system's folder chooser only knows this computer, so a folder on another one is typed. */
function Typed({ v, onPick }: { v: LocalView; onPick: (path: string) => void }) {
  const { path } = v.folder;
  const [text, setText] = useState(path);
  useEffect(() => setText(path), [path]);
  return (
    <form
      className="flex w-full flex-col gap-1.5"
      onSubmit={(e) => {
        e.preventDefault();
        onPick(text.trim());
      }}
    >
      <div className="flex gap-2">
        <Input aria-label="Folder for models" value={text} onChange={(e) => setText(e.target.value)} className="font-mono text-[0.85rem]" />
        <Button type="submit" disabled={!text.trim() || text.trim() === path}>
          Use it
        </Button>
      </div>
      {v.drives.length > 0 && <p className="text-[0.8125rem] text-faint">Drives there: {v.drives.map((d) => `${d.name && d.name !== d.path ? `${d.name} (${d.path})` : d.path} with ${size(d.free)} free`).join(", ")}.</p>}
    </form>
  );
}

function Folder({ v, brand }: { v: LocalView; brand: string }) {
  const at = useAt();
  const { path, usual, better } = v.folder;
  const move = (folder: string | null) => attempt(() => changeLocal(at, { folder }), "Models go there from now on.");
  return (
    <section aria-label="Folder for models" className="flex flex-col gap-3">
      <h2 className="text-base">Folder for models</h2>
      <Card className="flex flex-col gap-3 p-4 text-sm">
        <div className="flex flex-wrap items-center gap-3">
          <div className="min-w-64 flex-1">
            {at.id ? <Typed v={v} onPick={move} /> : <code className="block text-[0.82rem] break-all select-all">{path}</code>}
            <p className="mt-0.5 max-w-xl text-[0.8125rem] text-faint">Model files (GGUF) {v.other && `and folders with models for ${TITLES[v.other.runs]} `}that you put there yourself show up here too. If you choose another folder, the files that are in this one stay where they are.</p>
          </div>
          {!at.id && !far && (
            <Button small icon={FolderOpen} onClick={() => attempt(() => post("/system/open", { what: "models" }))}>
              Open it
            </Button>
          )}
          {!at.id && <Browse small start={path} onPick={move} />}
          {!usual && (
            <Button small kind="quiet" onClick={() => move(null)}>
              Back to the app's own
            </Button>
          )}
        </div>
        {better && (
          <Notice
            action={
              <Button small onClick={() => move(`${better}${/[\\/]$/.test(better) ? "" : "/"}${brand} models`)}>
                Use {better}
              </Button>
            }
          >
            Models are large, and {better} suits them better: a fast drive with more room.
          </Notice>
        )}
      </Card>
    </section>
  );
}

/** Of the PC that `OnPc` names. */
export function Models({ brand, local }: { brand: string; local: Local }) {
  const at = useAt();
  const { data: v, error, reload } = useData<LocalView>(at.base, topicOf(at), "settings");
  if (!v) return error ? <Trouble error={error} retry={reload} /> : <Loading />;
  const bring: Bring = async (name, repo, files, runs = "llama") => {
    const engine = engineOf(v, runs);
    const alone = !engine || engine.state === "ready" || engine.work;
    const ordered = await attempt(async () => {
      const install = async () => void (alone || (await post(`${at.base}/engine${runs === "llama" ? "" : `?runs=${runs}`}`, {})));
      // Strata brings its models itself, so it has to be on its way before them.
      if (runs === "strata") await install();
      await post(`${at.base}/downloads`, { repo, files: files.map((f) => f.path) });
      // Without the program that runs it a model is only a large file.
      if (runs !== "strata") await install();
      return true;
    });
    if (ordered) toast(alone ? `${name} is on its way.` : `${name} is on its way, and ${TITLES[runs]} with it.`);
    return !!ordered;
  };
  return (
    <>
      {error && <Trouble error={error} retry={reload} />}
      <Computer v={v} />
      <EngineCard e={v.engine} wish={local.build} held={!!v.optimizing} card={v.machine.cards[0] && known(v.machine.cards[0].name)} inside={oneMemory(v.machine)} />
      {v.other && <EngineCard e={v.other} wish="auto" held={!!v.optimizing} inside program={beside(at.base, v.other.runs)} />}
      {v.more?.filter((e) => e.runs in TITLES).map((e) => <EngineCard key={e.runs} e={e} wish="auto" held={!!v.optimizing} inside={oneMemory(v.machine)} program={beside(at.base, e.runs)} />)}
      {v.optimizing && <Optimizing o={v.optimizing} />}
      {v.downloads.length > 0 && (
        <section aria-label="On their way" className="flex flex-col gap-3">
          <h2 className="text-base">On their way</h2>
          <Card>
            <ul>
              {v.downloads.map((d) => (
                <li key={d.id} className="border-b border-line px-4 py-3 last:border-0">
                  <Download d={d} />
                </li>
              ))}
            </ul>
          </Card>
        </section>
      )}
      {(v.models.length > 0 || !v.downloads.length) && (
        <section aria-label={`Models on ${at.name}`} className="flex flex-col gap-3">
          <div>
            <h2 className="text-base">Models on {at.name}</h2>
            {v.models.length > 0 && <p className="text-sm text-soft">A question loads a model by itself. Several stay in memory together as long as they fit.</p>}
          </div>
          {v.models.map((m) =>
            m.facts.part in SMALL ? <SmallCard key={m.id} m={m} all={v.models} /> : <ModelCard key={m.id} m={m} v={v} idle={local.idle_minutes} minutes={local.optimize_minutes} />,
          )}
          {!v.models.length && (
            <Card>
              <Empty icon={Cpu} title="No model yet">
                {v.picks.some((p) => p.best === "overall") ? `Take the one from the list below that says “Best for ${at.name}”.` : "Look for a small one on Hugging Face, below."}
              </Empty>
            </Card>
          )}
        </section>
      )}
      <Recommended v={v} bring={bring} />
      <ForStrata v={v} bring={bring} />
      <Find v={v} bring={bring} />
      <Folder v={v} brand={brand} />
      {!at.id && (
        <section aria-label="Models in other programs" className="flex flex-col gap-3">
          <h2 className="text-base">Models in other programs</h2>
          <Card className="flex flex-wrap items-center gap-3 p-4 text-sm">
            <p className="min-w-64 flex-1 text-soft">Ollama, LM Studio, another llama.cpp: a program on this computer or on another one in your network joins with its address, as many as you like.</p>
            <Button small icon={Plug} onClick={() => go("/providers?own")}>
              Add its address
            </Button>
          </Card>
        </section>
      )}
    </>
  );
}
