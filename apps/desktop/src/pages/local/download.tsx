// A model that is on its way to one of the PCs.

import { Pause, Play, X } from "lucide-react";
import { post, remove } from "../../lib/api";
import { onItsWay } from "../../lib/local";
import { useAt } from "../../lib/pcs";
import type { LocalDownload } from "../../lib/types";
import { Bar, Button, IconButton, Notice, ask, attempt } from "../../ui";

export function Download({ d, name = d.name }: { d: LocalDownload; name?: string }) {
  const at = `${useAt().base}/downloads/${d.id}`;
  const giveUp = async () => {
    const yes = await ask({ title: `Give up ${name}?`, text: "What has arrived of it is deleted.", yes: "Give it up", bad: true });
    if (yes !== null) await attempt(() => remove(at));
  };
  const rests = d.state === "stopped" || d.state === "failed";
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-3">
        <div className="min-w-56 flex-1">
          <div className="text-sm font-medium">{name}</div>
          <div className="text-[0.8125rem] text-faint tabular-nums">{onItsWay(d)}</div>
        </div>
        <span className="flex items-center gap-3">
          {rests ? (
            <Button small kind="main" icon={Play} onClick={() => attempt(() => post(`${at}/resume`))}>
              {d.state === "failed" ? "Try again" : "Go on"}
            </Button>
          ) : (
            <Button small icon={Pause} tip="It goes on where it was" onClick={() => attempt(() => post(`${at}/stop`))}>
              Pause
            </Button>
          )}
          <IconButton small icon={X} label={`Give up ${name}`} onClick={giveUp} />
        </span>
      </div>
      {d.state === "loading" && <Bar done={d.done ?? 0} all={d.size} label={`${name}: how much has arrived`} />}
      {d.problem && <Notice tone="bad">{d.problem}</Notice>}
    </div>
  );
}
