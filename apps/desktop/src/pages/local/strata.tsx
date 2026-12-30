// The models of Strata. They are larger than the memory of most cards, and only that program runs them.

import { size } from "../../lib/format";
import { TITLES, fitOf } from "../../lib/local";
import { useAt } from "../../lib/pcs";
import type { LocalView, StrataModel } from "../../lib/types";
import { Badge, Card, Fold, Notice } from "../../ui";
import { type Bring, Offer } from "./find";

export function ForStrata({ v, bring }: { v: LocalView; bring: Bring }) {
  const { name } = useAt();
  const all = v.strata ?? [];
  const lacks = v.more?.find((e) => e.runs === "strata")?.lacks;
  if (!all.length) return null;
  const list = (some: StrataModel[]) => (
    <ul>
      {some.map((m) => {
        const [tone, fit, note] = fitOf(m.fit, v.machine, "strata");
        return (
          <Offer
            key={m.id}
            title={`${m.name} ${m.label}`}
            badges={
              <Badge tone={tone} tip={note}>
                {fit}
              </Badge>
            }
            about={`${m.about}.`}
            line={`${size(m.size)} to bring · needs about ${size(m.need.all)} of memory · licence ${m.licence}`}
            page={m.page}
            here={m.here}
            coming={v.downloads.some((d) => d.repo === "strata" && d.name === m.title && d.state !== "failed")}
            held={!!lacks}
            get={() => bring(m.title, "strata", [{ path: m.id, size: m.size }], "strata")}
          />
        );
      })}
    </ul>
  );
  const fits = all.filter((m) => m.fit !== "too_large");
  const large = all.filter((m) => m.fit === "too_large");
  return (
    <section aria-label={`Models for ${TITLES.strata}`} className="flex flex-col gap-3">
      <div>
        <h2 className="text-base">Models for {TITLES.strata}</h2>
        <p className="text-sm text-soft">Larger than the graphics can hold: their experts stay in RAM, and the graphics do the rest.</p>
      </div>
      {lacks && <Notice>{lacks}</Notice>}
      <Card>
        {fits.length > 0 ? list(fits) : <p className="px-4 py-3 text-sm text-soft">{name} has too little memory for them.</p>}
        {large.length > 0 && (
          <div className="border-t border-line px-4 py-2">
            <Fold title={`Too large for ${name}`} note={String(large.length)}>
              <div className="-mr-4 -ml-9">{list(large)}</div>
            </Fold>
          </div>
        )}
      </Card>
    </section>
  );
}
