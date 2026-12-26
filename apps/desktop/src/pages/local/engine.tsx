// llama.cpp, the program that runs the models. The app brings one fixed version to a PC and starts and stops it by itself.

import { CircleStop, Download, MoreHorizontal, Repeat, Trash2 } from "lucide-react";
import { useState } from "react";
import { post, remove } from "../../lib/api";
import { percent, size } from "../../lib/format";
import { onItsWay } from "../../lib/local";
import { Outside } from "../../lib/markdown";
import { type At, useAt } from "../../lib/pcs";
import type { LocalEngine } from "../../lib/types";
import { Badge, Bar, Button, Card, Dialog, IconButton, Menu, Notice, Pop, ask, attempt, cx } from "../../ui";

/** What went wrong. Only the address of Microsoft can be clicked: the rest of such a text may come out of a file. */
export function Wrong({ text }: { text: string }) {
  const parts = text.split(/(https:\/\/aka\.ms\/[\w./-]+)/);
  return (
    <Notice tone="bad">
      {parts.map((part, at) =>
        at % 2 ? (
          <Outside key={at} href={part} className="font-medium underline">
            {part.replace("https://", "")}
          </Outside>
        ) : (
          part
        ),
      )}
    </Notice>
  );
}

/** Leaves the choice of the build as it is set, or changes it. */
const install = (at: At, build?: string) => attempt(() => post(`${at.base}/engine`, { build }));

function Builds({ e, wish, onClose }: { e: LocalEngine; wish: string; onClose: () => void }) {
  const at = useAt();
  const [build, setBuild] = useState(wish);
  const first = e.choices.find((c) => c.id === e.first);
  const all: [string, string, string][] = [
    ["auto", `The right one for ${at.name}`, first ? `${first.name}, ${size(first.size)}. If it does not run, the next one is taken.` : `None fits ${at.name}.`],
    ...e.choices.map((c) => [c.id, c.name, `${size(c.size)}${c.fits ? "" : `. Does not look right for ${at.name}`}`] as [string, string, string]),
  ];
  return (
    <Dialog
      title="Which llama.cpp"
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" icon={Download} onClick={() => (onClose(), void install(at, build))}>
            Install it
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-2">
        {all.map(([id, name, note]) => (
          <label key={id} className={cx("flex items-start gap-3 rounded-xl border p-3 text-sm transition-colors", build === id ? "border-accent bg-tint" : "border-line hover:bg-sunken")}>
            <input type="radio" name="build" className="mt-1 accent-accent" checked={build === id} onChange={() => setBuild(id)} />
            <span>
              <span className="font-medium">{name}</span> {e.there?.build === id && <Badge>is here</Badge>}
              <span className="block text-[0.8125rem] text-soft">{note}</span>
            </span>
          </label>
        ))}
      </div>
    </Dialog>
  );
}

/** `inside`: the graphics are a part of the chip, as in a Mac. */
export function EngineCard({ e, wish, held, card, inside }: { e: LocalEngine; wish: string; held: boolean; card?: string; inside: boolean }) {
  const at = useAt();
  const [choosing, setChoosing] = useState(false);
  const first = e.choices.find((c) => c.id === (wish === "auto" ? e.first : wish));
  const forget = async () => {
    const yes = await ask({ title: "Remove llama.cpp?", text: "The models stay on the drive, but none of them can answer until it is back.", yes: "Remove", bad: true });
    if (yes !== null) await attempt(() => remove(`${at.base}/engine`), "Removed.");
  };
  const name = (
    <span className="font-medium">
      <Outside href={e.page} className="text-text no-underline hover:underline touch:py-1.5">
        llama.cpp
      </Outside>{" "}
      <span className="font-normal text-faint">{e.version}</span>
    </span>
  );
  return (
    <Card className="flex flex-col gap-3 p-4 text-sm">
      <div className="flex flex-wrap items-center gap-3">
        <div className="min-w-64 flex-1">
          <div className="flex items-center gap-2">
            {name}
            {e.state === "ready" && !e.work && <Badge tone="good">Ready</Badge>}
          </div>
          <div className="text-[0.8375rem] text-soft">
            {e.work
              ? e.work.size
                ? `${e.work.name}: ${onItsWay({ ...e.work, state: "loading" })}`
                : `Looking for the one that fits ${at.name}`
              : e.there
                ? [e.there.name, ...e.there.devices].join(" · ")
                : e.state === "old"
                  ? `The one that is there (${e.old}) belongs to an earlier version of this app. One click brings it up to date.`
                  : `The program that runs the models. The app brings it, checks it, and starts and stops it by itself.${first ? ` ${first.name}, ${size(first.size)}.` : ""} Free, ${e.licence} licence.`}
          </div>
        </div>
        {e.work ? (
          <Button small icon={CircleStop} onClick={() => attempt(() => post(`${at.base}/engine/stop`))}>
            Stop
          </Button>
        ) : (
          <>
            {e.state !== "ready" && (
              <Button kind="main" icon={Download} disabled={held} onClick={() => install(at)}>
                {e.state === "old" ? "Bring it up to date" : "Install it"}
              </Button>
            )}
            <Pop role="menu" align="end" label="llama.cpp" trigger={(p) => <IconButton {...p} small icon={MoreHorizontal} label="More for llama.cpp" disabled={held} />}>
              {(close) => (
                <Menu
                  close={close}
                  items={[
                    { label: "Take another build", icon: Repeat, note: inside ? "If the usual one does not run" : "For another card, or for the processor alone", pick: () => setChoosing(true) },
                    e.state === "ready" && { label: "Install it again", icon: Download, pick: () => void install(at) },
                    e.state !== "missing" && { label: "Remove it", icon: Trash2, bad: true, line: true, pick: () => void forget() },
                  ]}
                />
              )}
            </Pop>
          </>
        )}
      </div>
      {!!e.work?.size && <Bar done={e.work.done} all={e.work.size} label={`llama.cpp: ${percent(e.work.done / e.work.size)}`} />}
      {e.problem && !e.work && <Wrong text={e.problem} />}
      {card && wish === "auto" && e.state === "ready" && e.there?.card === false && !e.work && !e.problem && (
        <Notice
          tone="warn"
          action={
            <Button small icon={Download} disabled={held} onClick={() => install(at)}>
              Install it again
            </Button>
          }
        >
          llama.cpp did not find the {inside ? `graphics part of the ${card}` : card}, so the processor does all the work, and that is slow. {!inside && "Get the newest driver from the maker of the card, then "}
          {inside ? "Installing llama.cpp again may help." : "install llama.cpp again."}
        </Notice>
      )}
      {choosing && <Builds e={e} wish={wish} onClose={() => setChoosing(false)} />}
    </Card>
  );
}
