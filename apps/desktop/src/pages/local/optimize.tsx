// Optimize: one click, and the app finds the settings with which a model runs best on its PC.

import { Check, CircleStop, Gauge, Minus, X } from "lucide-react";
import { useState } from "react";
import { post, remove } from "../../lib/api";
import { brief, percent, size, took, when } from "../../lib/format";
import { GOALS, gain, perSecond, places } from "../../lib/local";
import { useAt } from "../../lib/pcs";
import type { Goal, LocalModel, LocalView, Tried } from "../../lib/types";
import { Button, Card, Dialog, Fold, Link, Notice, attempt, cx } from "../../ui";
import { Rotor } from "../../ui/rotor";

/** Begins it. */
export function OptimizeDialog({ m, minutes, onClose }: { m: LocalModel; minutes: number; onClose: () => void }) {
  const at = useAt();
  const [goal, setGoal] = useState<Goal>(m.outcome?.goal ?? "balanced");
  const [busy, setBusy] = useState(false);
  const begin = async () => {
    setBusy(true);
    const begun = await attempt(() => post(`${at.base}/optimize`, { id: m.id, goal }).then(() => true));
    setBusy(false);
    if (begun) onClose();
  };
  return (
    <Dialog
      title={`Optimize ${m.title}`}
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="main" data-first="" icon={Gauge} busy={busy} onClick={begin}>
            Find the best settings
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4 text-sm">
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1.5 text-[0.8125rem] font-medium">What matters most to you?</legend>
          {GOALS.map(([id, name, note]) => (
            <label key={id} className={cx("flex items-start gap-3 rounded-xl border p-3 transition-colors", goal === id ? "border-accent bg-tint" : "border-line hover:bg-sunken")}>
              <input type="radio" name="goal" className="mt-1 accent-accent" checked={goal === id} onChange={() => setGoal(id)} />
              <span>
                <span className="font-medium">{name}</span>
                <span className="block text-[0.8125rem] text-soft">{note}</span>
              </span>
            </label>
          ))}
        </fieldset>
        <ul className="flex list-disc flex-col gap-1 pl-4.5 text-[0.8375rem] text-soft marker:text-faint">
          <li>It gives this model real work and tries one setting after the other. Only what is clearly faster stays.</li>
          <li>What could make answers worse is never tried. The system, its drivers and the speed of your hardware stay as they are.</li>
          <li>
            It takes {minutes} minutes at most{!at.id && <> (<Link to="/settings/this-pc">change that</Link>)</>}. Until then no model on {at.name} answers.
          </li>
          <li>{at.id ? "Games and videos there would spoil the numbers, so close them first." : "Close games and videos first. They would spoil the numbers."}</li>
        </ul>
      </div>
    </Dialog>
  );
}

function Tries({ all }: { all: Tried[] }) {
  return (
    <ul className="flex flex-col gap-1 text-[0.8375rem]">
      {all.map((t, i) => (
        <li key={i} className="flex items-start gap-2">
          {t.kept ? <Check size={15} aria-label="stays" className="mt-0.5 shrink-0 text-good" /> : t.trial ? <Minus size={15} aria-label="did not help" className="mt-0.5 shrink-0 text-faint" /> : <X size={15} aria-label="did not run" className="mt-0.5 shrink-0 text-warn" />}
          <span className={cx("min-w-0 flex-1", !t.kept && "text-soft")}>
            {t.what}
            {t.why && <span className="block text-[0.8125rem] text-faint">{t.why}</span>}
          </span>
          {t.trial && (
            <span className="shrink-0 text-faint tabular-nums">
              reads {perSecond(t.trial.speed.reading)}, writes {perSecond(t.trial.speed.writing)}
            </span>
          )}
        </li>
      ))}
    </ul>
  );
}

/** While it is at work. */
export function Optimizing({ o }: { o: NonNullable<LocalView["optimizing"]> }) {
  const at = useAt();
  return (
    <Card className="flex flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <Rotor size={22} turning />
        <div className="min-w-56 flex-1">
          <div className="font-medium">Optimize tries out {o.title}</div>
          <div role="status" className="text-[0.8375rem] text-soft">
            {o.what}
          </div>
        </div>
        <span className="text-[0.8125rem] text-faint">done by {when(o.until)}</span>
        <Button icon={CircleStop} tip="The model keeps the settings it had" onClick={() => attempt(() => remove(`${at.base}/optimize`))}>
          Stop
        </Button>
      </div>
      {o.tried.length > 0 && <Tries all={o.tried} />}
    </Card>
  );
}

/** What came out of it: before, now, and everything that was tried. */
export function FoundDialog({ m, one, onClose }: { m: LocalModel; one: boolean; onClose: () => void }) {
  const at = useAt();
  const o = m.outcome!;
  const { before, after } = o;
  const [was, is] = [before, after].map((t) => places(t.taken, t.tuning.eyes_in_ram));
  const faster = gain(o);
  const rows: [string, string, string][] = [
    ["Reads something new, tokens a second", perSecond(before.speed.reading), perSecond(after.speed.reading)],
    ["Writes something new, tokens a second", perSecond(before.speed.writing), perSecond(after.speed.writing)],
    ["Writes code again with changes, tokens a second", perSecond(before.speed.rewriting), perSecond(after.speed.rewriting)],
    ["One step of an agent", took(before.step * 1000), took(after.step * 1000)],
    ["Remembers, in tokens", brief(before.tuning.context ?? m.context), brief(after.tuning.context ?? m.context)],
    ...((one
      ? [["Memory", size(was.card + was.ram), size(is.card + is.ram)]]
      : [
          ["On the card", size(was.card), size(is.card)],
          ["In RAM", size(was.ram), size(is.ram)],
        ]) as [string, string, string][]),
  ];
  return (
    <Dialog
      title={`What Optimize found for ${m.title}`}
      width="42rem"
      onClose={onClose}
      footer={
        <Button kind="main" data-first="" onClick={onClose}>
          Done
        </Button>
      }
    >
      <div className="flex flex-col gap-4 text-sm">
        <p>
          {faster >= 0.01 ? (
            <>
              <b className="font-medium">{percent(faster)} faster</b> than with the usual settings
            </>
          ) : (
            "The usual settings were already the best ones"
          )}
          {m.tuned_at && <span className="text-faint">, measured {when(m.tuned_at)}</span>}. Goal: {GOALS.find((g) => g[0] === o.goal)?.[1].toLowerCase()}.
        </p>
        <table className="w-full text-[0.8375rem]">
          <thead>
            <tr className="border-b border-line text-[0.78rem] text-faint [&>th]:py-1.5 [&>th]:font-medium">
              <th />
              <th className="text-right">Usual</th>
              <th className="text-right">Now</th>
            </tr>
          </thead>
          <tbody>
            {rows.map(([name, a, b]) => (
              <tr key={name} className="border-b border-line last:border-0">
                <td className="py-1.5 text-soft">{name}</td>
                <td className="py-1.5 pl-4 text-right tabular-nums">{a}</td>
                <td className={cx("py-1.5 pl-4 text-right tabular-nums", a !== b && "font-medium")}>{b}</td>
              </tr>
            ))}
          </tbody>
        </table>
        <p className="text-[0.8125rem] text-faint">One step of an agent stands for 2,000 tokens read, 200 written new and 200 written again.</p>
        {o.cut && (
          <Notice>
            The time was up before everything was tried. With {at.id ? "more time" : <Link to="/settings/this-pc">more time</Link>} it may find more.
          </Notice>
        )}
        {o.tried.length > 0 && (
          <Fold title="Everything that was tried" note={`${o.tried.filter((t) => t.kept).length} of ${o.tried.length} stayed`}>
            <Tries all={o.tried} />
          </Fold>
        )}
      </div>
    </Dialog>
  );
}
