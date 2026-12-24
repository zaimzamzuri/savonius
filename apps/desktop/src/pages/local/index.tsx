// Models that run on this computer: what it can do, llama.cpp, the models that are here, and where to get more.

import { Cpu, FolderOpen, Gpu, HardDrive, type LucideIcon, MemoryStick, Pause, Play, Plug, RefreshCw, X } from "lucide-react";
import { useState } from "react";
import { post, remove } from "../../lib/api";
import { useData } from "../../lib/data";
import { plural, size } from "../../lib/format";
import { known, onItsWay } from "../../lib/local";
import { go } from "../../lib/route";
import { change } from "../../lib/state";
import type { LocalDownload, LocalView, State } from "../../lib/types";
import { Bar, Button, Card, Empty, IconButton, Loading, Notice, Page, Trouble, ask, attempt, toast } from "../../ui";
import { Browse } from "../../ui/folder";
import { EngineCard } from "./engine";
import { type Bring, Find, Recommended } from "./find";
import { ModelCard } from "./model";
import { Optimizing } from "./optimize";

const KINDS = { ssd: "SSD", disk: "hard disk, slow to load from", unknown: "" };

/** What matters of this computer, in four numbers. */
function Computer({ v }: { v: LocalView }) {
  const { cards, memory, processor } = v.machine;
  const [card] = cards;
  const drive = v.drives.find((d) => v.folder.path.toLowerCase().startsWith(d.path.toLowerCase()));
  const tiles: [LucideIcon, string, string, string, string?][] = [
    [
      Gpu,
      "Graphics card",
      card ? known(card.name) : "None with its own memory",
      card ? [size(card.memory), card.free !== null && `${size(card.free)} free`, cards.length > 1 && plural(cards.length - 1, "more card")].filter(Boolean).join(", ") : "The processor does the work",
      card && [`${card.name}${card.driver && `, driver ${card.driver}`}`, ...cards.slice(1).map((c) => c.name)].join("\n"),
    ],
    [MemoryStick, "RAM", size(memory.total), `${size(memory.free)} free`],
    [Cpu, "Processor", known(processor.name) || "Not known", plural(processor.cores, "core"), processor.name],
    [HardDrive, "Drive for models", drive?.path ?? v.folder.path, [v.folder.room !== null && `${size(v.folder.room)} free`, drive && KINDS[drive.kind]].filter(Boolean).join(", ")],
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

function Download({ d }: { d: LocalDownload }) {
  const at = `/local/downloads/${d.id}`;
  const giveUp = async () => {
    const yes = await ask({ title: `Give up ${d.name}?`, text: "What has arrived of it is deleted.", yes: "Give it up", bad: true });
    if (yes !== null) await attempt(() => remove(at));
  };
  const rests = d.state === "stopped" || d.state === "failed";
  return (
    <li className="flex flex-col gap-2 border-b border-line px-4 py-3 last:border-0">
      <div className="flex flex-wrap items-center gap-3">
        <div className="min-w-64 flex-1">
          <div className="text-sm font-medium">{d.name}</div>
          <div className="text-[0.8125rem] text-faint tabular-nums">{onItsWay(d)}</div>
        </div>
        {rests ? (
          <Button small kind="main" icon={Play} onClick={() => attempt(() => post(`${at}/resume`))}>
            {d.state === "failed" ? "Try again" : "Go on"}
          </Button>
        ) : (
          <Button small icon={Pause} tip="It goes on where it was" onClick={() => attempt(() => post(`${at}/stop`))}>
            Pause
          </Button>
        )}
        <IconButton small icon={X} label={`Give up ${d.name}`} onClick={giveUp} />
      </div>
      {d.state === "loading" && <Bar done={d.done ?? 0} all={d.size} label={`${d.name}: how much has arrived`} />}
      {d.problem && <Notice tone="bad">{d.problem}</Notice>}
    </li>
  );
}

function Folder({ v, brand }: { v: LocalView; brand: string }) {
  const { path, usual, better } = v.folder;
  const move = (folder: string | null) => attempt(() => change({ local: { folder } }), "Models go there from now on.");
  return (
    <section aria-label="Folder for models" className="flex flex-col gap-3">
      <h2 className="text-base">Folder for models</h2>
      <Card className="flex flex-col gap-3 p-4 text-sm">
        <div className="flex flex-wrap items-center gap-3">
          <div className="min-w-64 flex-1">
            <code className="block text-[0.82rem] break-all select-all">{path}</code>
            <p className="mt-0.5 max-w-xl text-[0.8125rem] text-faint">Model files (GGUF) that you put there yourself show up here too. If you choose another folder, the files that are here stay where they are.</p>
          </div>
          <Button small icon={FolderOpen} onClick={() => attempt(() => post("/system/open", { what: "models" }))}>
            Open it
          </Button>
          <Browse small start={path} onPick={move} />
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

export default function ThisPc({ state }: { state: State }) {
  const { data: v, error, reload } = useData<LocalView>("/local", "local", "settings");
  const [busy, setBusy] = useState(false);
  if (!v) return <main className="flex-1">{error ? <Trouble error={error} retry={reload} /> : <Loading />}</main>;
  const { local } = state.settings;
  const bring: Bring = async (name, repo, files) => {
    const alone = v.engine.state === "ready" || v.engine.work;
    const ordered = await attempt(async () => {
      await post("/local/downloads", { repo, files: files.map((f) => f.path) });
      // Without llama.cpp a model is only a large file.
      if (!alone) await post("/local/engine", {});
      return true;
    });
    if (ordered) toast(alone ? `${name} is on its way.` : `${name} is on its way, and llama.cpp with it.`);
    return !!ordered;
  };
  const look = async () => {
    setBusy(true);
    await attempt(() => post("/local/look"));
    setBusy(false);
  };
  return (
    <Page
      title="This PC"
      about="Models that run on your own computer. They cost nothing, what you write stays here, and they go on when the free allowances elsewhere are used up."
      actions={
        <Button icon={RefreshCw} busy={busy} tip="After you put files into the folder or closed other programs" onClick={look}>
          Look again
        </Button>
      }
    >
      {error && <Trouble error={error} retry={reload} />}
      <Computer v={v} />
      <EngineCard e={v.engine} wish={local.build} held={!!v.optimizing} card={v.machine.cards[0] && known(v.machine.cards[0].name)} />
      {v.optimizing && <Optimizing o={v.optimizing} />}
      {v.downloads.length > 0 && (
        <section aria-label="On their way" className="flex flex-col gap-3">
          <h2 className="text-base">On their way</h2>
          <Card>
            <ul>
              {v.downloads.map((d) => (
                <Download key={d.id} d={d} />
              ))}
            </ul>
          </Card>
        </section>
      )}
      {(v.models.length > 0 || !v.downloads.length) && (
        <section aria-label="Your models" className="flex flex-col gap-3">
          <div>
            <h2 className="text-base">Your models</h2>
            {v.models.length > 0 && <p className="text-sm text-soft">A question loads a model by itself. Several stay in memory together as long as they fit.</p>}
          </div>
          {v.models.map((m) => (
            <ModelCard key={m.id} m={m} v={v} idle={local.idle_minutes} minutes={local.optimize_minutes} />
          ))}
          {!v.models.length && (
            <Card>
              <Empty icon={Cpu} title="No model yet">
                {v.picks.some((p) => p.best) ? "Take the one from the list below that says “Best for this PC”." : "Look for a small one on Hugging Face, below."}
              </Empty>
            </Card>
          )}
        </section>
      )}
      <Recommended v={v} bring={bring} />
      <Find v={v} bring={bring} />
      <Folder v={v} brand={state.brand.name} />
      <section aria-label="Models in other programs" className="flex flex-col gap-3">
        <h2 className="text-base">Models in other programs</h2>
        <Card className="flex flex-wrap items-center gap-3 p-4 text-sm">
          <p className="min-w-64 flex-1 text-soft">Ollama, LM Studio, another llama.cpp: a program on this PC or on another one in your network joins with its address, as many as you like.</p>
          <Button small icon={Plug} onClick={() => go("/providers?own")}>
            Add its address
          </Button>
        </Card>
      </section>
    </Page>
  );
}
