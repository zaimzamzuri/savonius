// What makes all of this: the models for each kind of thing, and the program that runs them.

import { Download as Get, Trash2 } from "lucide-react";
import { post, remove } from "../../lib/api";
import { size } from "../../lib/format";
import { comes, sideOf, toGet } from "../../lib/media";
import { Outside } from "../../lib/markdown";
import { change } from "../../lib/state";
import type { Maker, Makes, MediaSide, MediaView, State } from "../../lib/types";
import { useVoice } from "../../lib/voice";
import { Badge, Button, Card, IconButton, Link, Loading, Notice, ask, attempt } from "../../ui";
import { Download } from "../local/download";
import { EngineCard } from "../local/engine";
import { Model as VoiceModelRow } from "../voice";
import { Comfy } from "./comfy";

/** One model. Exported for the tests. */
export function MakerRow({ m, v }: { m: Maker; v: MediaView }) {
  const get = () => attempt(() => post(`/media/models/${m.id}`));
  const forget = async () => {
    const yes = await ask({ title: `Delete ${m.name}?`, text: "What it has made stays. Parts that another model needs stay too.", yes: "Delete", bad: true });
    if (yes !== null) await attempt(() => remove(`/media/models/${m.id}`), "Deleted.");
  };
  if (comes(m))
    return (
      <li className="flex flex-col gap-3">
        {m.coming.map((d) => (
          <Download key={d.id} d={d} />
        ))}
      </li>
    );
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-1.5">
      <div className="min-w-56 flex-1">
        <div className="flex flex-wrap items-center gap-2 text-sm font-medium">
          {m.name}
          {m.here && m.used ? <Badge tone="good">In use</Badge> : !m.here && m.suggested && m.suits && <Badge tone="good">Right for this computer</Badge>}
        </div>
        <div className="max-w-xl text-[0.8125rem] text-faint">
          {m.about} {size(m.size)}, licence {m.licence}, <Outside href={m.page}>its page</Outside>.
        </div>
        {!m.suits && <div className="text-[0.8125rem] text-warn">It works best with {size(m.card)} of graphics memory. With less it is slow, or it does not fit.</div>}
      </div>
      {!m.here ? (
        <Button kind={m.suggested ? "main" : "plain"} small={!m.suggested} icon={Get} onClick={get}>
          Get it ({size(toGet(m, v))})
        </Button>
      ) : (
        <span className="flex items-center gap-1.5">
          {!m.used && (
            <Button small onClick={() => attempt(() => change({ media: { models: { [m.makes]: m.id } } }))}>
              Use it
            </Button>
          )}
          <IconButton small icon={Trash2} label={`Delete ${m.name}`} onClick={forget} />
        </span>
      )}
    </li>
  );
}

export const PROGRAMS: Record<MediaSide, { about: string; gone: string }> = {
  pictures: { about: "The program that makes the pictures and videos.", gone: "The models and everything that was made stay, but there are no new pictures and videos until it is back." },
  sounds: { about: "The program that makes the music and the sounds, and writes down what is said in videos.", gone: "The models and everything that was made stay, but there is no new music and there are no new sounds until it is back." },
  films: { about: "The program that reads, cuts and makes videos.", gone: "Your videos and what you have done with them stay, but nothing can be cut or made until it is back." },
};

export function Makers({ makes, v, state }: { makes: Makes; v: MediaView; state: State }) {
  const side = sideOf(makes);
  const engine = v.engines[side];
  if (engine.lacks)
    return (
      <div className="flex flex-col gap-3">
        <Notice tone="warn">{engine.lacks}</Notice>
        <Comfy makes={makes} v={v} />
      </div>
    );
  // The one that is made for this computer comes first.
  const all = v.models.filter((m) => m.makes === makes && !m.flow).sort((a, b) => Number(b.suggested) - Number(a.suggested));
  const some = all.some((m) => m.here || comes(m));
  return (
    <div className="flex flex-col gap-3">
      <Card className="p-4">
        <ul className="flex flex-col gap-4">
          {all.map((m) => (
            <MakerRow key={m.id} m={m} v={v} />
          ))}
        </ul>
      </Card>
      {(some || engine.state !== "missing" || engine.work || engine.problem) && (
        <EngineCard e={engine} wish={state.settings.media[side]} held={false} inside={state.system === "macos"} program={{ title: engine.title, place: `/media/engines/${side}`, ...PROGRAMS[side] }} />
      )}
      <Comfy makes={makes} v={v} />
    </div>
  );
}

/** Speech is made by the model that also reads answers aloud. */
export function Voices() {
  const { data: v } = useVoice();
  if (!v) return <Loading />;
  return (
    <Card className="flex flex-col gap-4 p-4">
      <ul className="flex flex-col gap-4">
        {v.models
          .filter((m) => m.does === "read")
          .map((m) => (
            <VoiceModelRow key={m.id} m={m} used={m.here && m.id === v.reads} />
          ))}
      </ul>
      <p className="text-[0.8125rem] text-faint">
        The same model reads answers aloud. More about it stands under <Link to="/settings/voice">Settings</Link>.
      </p>
    </Card>
  );
}
