// Pictures, videos, music, sounds and spoken texts, made on the user's own computer.

import { Images } from "lucide-react";
import { useState } from "react";
import { query } from "../../lib/api";
import { useData } from "../../lib/data";
import { KINDS, kindOf, useMedia } from "../../lib/media";
import { go, tabOf, usePlace } from "../../lib/route";
import type { Makes, MediaView, Piece, State } from "../../lib/types";
import { Button, Empty, Fold, Loading, Page, Tabs, Trouble, cx } from "../../ui";
import { Form } from "./form";
import { AtWork, PieceCard } from "./piece";
import { Makers, Voices } from "./setup";

const TABS = KINDS.map((k): [Makes, string] => [k.id, k.tab]);
/** So many come at once. Each of them is a file that has to be loaded. */
const STEP = 24;

function Gallery({ makes, v }: { makes: Makes; v: MediaView }) {
  const [limit, setLimit] = useState(STEP);
  // One more than is shown, to know whether there are others.
  const { data, error, reload } = useData<Piece[]>(`/media/pieces${query({ makes, limit: limit + 1 })}`, "media");
  const open = v.waiting.filter((p) => p.makes === makes);
  const others = v.waiting.length - open.length;
  if (error) return <Trouble error={error} retry={reload} />;
  if (!data) return <Loading />;
  const seen = makes === "picture" || makes === "video";
  return (
    <section aria-label={kindOf(makes).tab} className="flex min-w-0 flex-col gap-3">
      {open.map((p) => (
        <AtWork key={p.id} p={p} now={v.now} />
      ))}
      {open.length > 0 && others > 0 && <p className="text-[0.8125rem] text-faint">{others === 1 ? "Something else is" : `${others} other things are`} in line too. One is made after the other.</p>}
      {!data.length && !open.length && v.ready[makes] && <Empty icon={Images} title="Nothing here yet">What you or your chats make here is kept in this place until you delete it.</Empty>}
      <div className={cx("grid gap-3", makes === "picture" ? "grid-cols-[repeat(auto-fill,minmax(12.5rem,1fr))]" : seen ? "grid-cols-[repeat(auto-fill,minmax(min(22rem,100%),1fr))]" : "grid-cols-1")}>
        {data.slice(0, limit).map((p) => (
          <PieceCard key={p.id} p={p} maker={v.models.find((m) => m.id === p.model)} />
        ))}
      </div>
      {data.length > limit && (
        <Button className="self-center" onClick={() => setLimit(limit + STEP)}>
          Show older ones
        </Button>
      )}
    </section>
  );
}

export default function MediaPage({ state }: { state: State }) {
  const makes = tabOf(usePlace().parts[1], TABS);
  const { data: v, error, reload } = useMedia();
  const setUp = v && (makes === "speech" ? <Voices /> : <Makers makes={makes} v={v} state={state} />);
  return (
    <Page wide title="Media" about="Pictures, videos, music, sounds and spoken texts, made by open models on your own computer. Nothing is sent to a service, and nothing costs anything. In a chat you can simply ask for them.">
      <Tabs value={makes} options={TABS} onPick={(k) => go(`/media/${k}`)} />
      {error && <Trouble error={error} retry={reload} />}
      {!v && !error && <Loading />}
      {v && !v.ready[makes] && (
        <section aria-label="What makes them" className="flex flex-col gap-3">
          <h2 className="text-lg">First, a model that makes them</h2>
          {setUp}
        </section>
      )}
      {v && (
        <div className={cx("grid items-start gap-5", v.ready[makes] && "lg:grid-cols-[23rem_minmax(0,1fr)]")}>
          {v.ready[makes] && (
            <div className="flex min-w-0 flex-col gap-3">
              <Form key={makes} makes={makes} v={v} state={state} />
              <Fold title={makes === "speech" ? "Models" : "Models and program"}>{setUp}</Fold>
            </div>
          )}
          <Gallery key={makes} makes={makes} v={v} />
        </div>
      )}
    </Page>
  );
}
