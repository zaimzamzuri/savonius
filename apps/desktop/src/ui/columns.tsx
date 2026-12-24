import { type KeyboardEvent, useState } from "react";
import { cx } from "./index";

export interface Series {
  id: string;
  name: string;
  color: string;
}
/** Round numbers up to a little above the largest one. */
export function steps(most: number): number[] {
  if (most <= 0) return [0, 1];
  const raw = most / 3;
  const ten = 10 ** Math.floor(Math.log10(raw));
  const step = Math.max(1, [1, 2, 5, 10].map((m) => m * ten).find((s) => s >= raw)!);
  return Array.from({ length: Math.ceil(most / step) + 1 }, (_, i) => i * step);
}

/** One stacked column for each day. The same numbers stand in a table on the page, so nothing hides behind the pointer. */
export function Columns({ title, days, series, value, format, dayName, height = 150 }: {
  title: string;
  days: number[];
  series: Series[];
  value: (day: number, series: string) => number;
  format: (n: number) => string;
  dayName: (day: number, long?: boolean) => string;
  height?: number;
}) {
  const [at, setAt] = useState<number | null>(null);
  const sum = (d: number) => series.reduce((n, s) => n + value(d, s.id), 0);
  const ticks = steps(Math.max(0, ...days.map(sum)));
  const top = ticks[ticks.length - 1];
  const every = Math.max(1, Math.ceil(days.length / 6));
  const keys = (e: KeyboardEvent) => {
    const move = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    if (!move) return;
    e.preventDefault();
    setAt((now) => Math.max(0, Math.min(days.length - 1, (now ?? days.length) + move)));
  };
  return (
    <figure className="min-w-0">
      <figcaption className="mb-3 text-[0.8125rem] font-medium">{title}</figcaption>
      <div className="flex gap-2">
        <div className="relative w-9 shrink-0 text-right text-[0.72rem] text-faint tabular-nums" style={{ height }} aria-hidden>
          {ticks.map((t) => (
            <span key={t} className="absolute right-0 translate-y-1/2" style={{ bottom: `${(t / top) * 100}%` }}>
              {format(t)}
            </span>
          ))}
        </div>
        <div className="min-w-0 flex-1">
          <div className="relative" style={{ height }} tabIndex={0} role="group" aria-label={`${title}. Use the arrow keys to go from day to day.`} onKeyDown={keys} onBlur={() => setAt(null)} onPointerLeave={() => setAt(null)}>
            {ticks.map((t) => (
              <i key={t} aria-hidden className="absolute inset-x-0 h-px bg-line" style={{ bottom: `${(t / top) * 100}%` }} />
            ))}
            <div className="absolute inset-0 flex items-end">
              {days.map((d, i) => {
                const parts = series.map((s) => ({ s, n: value(d, s.id) })).filter((p) => p.n > 0);
                return (
                  <div key={d} className={cx("flex h-full min-w-0 flex-1 flex-col-reverse items-center rounded-sm", at === i && "bg-sunken")} onPointerEnter={() => setAt(i)}>
                    {parts.map((p, k) => (
                      <span
                        key={p.s.id}
                        className={cx("w-3/4 max-w-6 shrink-0", k === parts.length - 1 && "rounded-t-sm")}
                        style={{ height: `max(2px, calc(${(p.n / top) * 100}% - ${k ? 2 : 0}px))`, marginBottom: k ? 2 : 0, background: p.s.color }}
                      />
                    ))}
                  </div>
                );
              })}
            </div>
            {at !== null && (
              <div
                role="status"
                className={cx("pointer-events-none absolute bottom-full z-10 mb-1 min-w-36 rounded-lg bg-raised px-3 py-2 text-[0.8rem] shadow-pop", at > days.length / 2 ? "-translate-x-full" : "")}
                style={{ left: `${((at + (at > days.length / 2 ? 1 : 0)) / days.length) * 100}%` }}
              >
                <div className="mb-1 text-faint">{dayName(days[at], true)}</div>
                {series
                  .map((s) => ({ s, n: value(days[at], s.id) }))
                  .filter((p) => p.n > 0)
                  .reverse()
                  .map(({ s, n }) => (
                    <div key={s.id} className="flex items-center gap-2 whitespace-nowrap">
                      <i aria-hidden className="h-0.5 w-3 rounded-full" style={{ background: s.color }} />
                      <b className="font-semibold tabular-nums">{format(n)}</b>
                      <span className="text-soft">{s.name}</span>
                    </div>
                  ))}
                {sum(days[at]) === 0 && <div className="text-soft">Nothing</div>}
              </div>
            )}
          </div>
          <div className="mt-1.5 flex text-[0.72rem] text-faint" aria-hidden>
            {days.map((d, i) => (
              <span key={d} className="min-w-0 flex-1 overflow-visible text-center whitespace-nowrap">
                {(days.length - 1 - i) % every === 0 && <span className="inline-block -translate-x-0">{dayName(d)}</span>}
              </span>
            ))}
          </div>
        </div>
      </div>
    </figure>
  );
}

export function Legend({ series }: { series: Series[] }) {
  if (series.length < 2) return null;
  return (
    <ul className="flex flex-wrap gap-x-4 gap-y-1 text-[0.8125rem] text-soft">
      {series.map((s) => (
        <li key={s.id} className="flex items-center gap-1.5">
          <i aria-hidden className="size-2.5 rounded-xs" style={{ background: s.color }} />
          {s.name}
        </li>
      ))}
    </ul>
  );
}
