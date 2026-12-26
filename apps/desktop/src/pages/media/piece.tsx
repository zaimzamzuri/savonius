// Something that was made on this computer, or that is still being made: in the gallery and in the chat it came from.

import { Ban, CircleStop, Clapperboard, Download, MoreHorizontal, Play, RotateCcw, Scissors, Trash2, TriangleAlert } from "lucide-react";
import { type ReactNode, useState } from "react";
import { post, remove, save } from "../../lib/api";
import { moment } from "../../lib/format";
import { again, factsOf, isOpen, kindOf, standing, tookOf, useFile, useMedia, useSeen, write } from "../../lib/media";
import { go } from "../../lib/route";
import type { FilmView, Maker, MediaView, Piece } from "../../lib/types";
import { Bar, Button, Card, CopyButton, Dialog, IconButton, Menu, Pop, ask, attempt, cx } from "../../ui";
import { Rotor } from "../../ui/rotor";

const keep = (p: Piece) => attempt(() => save(`/files/${p.artifact_id}`, p.name ?? p.makes));
const onceMore = (p: Piece) => {
  again(p);
  go(`/media/${p.makes}`);
};
const begin = (p: Piece) => {
  write("video", { first: { id: p.artifact_id!, name: p.name ?? "Your picture" } });
  go("/media/video");
};
/** Opens the video editor with it. */
const cut = (p: Piece) =>
  attempt(async () => {
    const made = await post<FilmView>("/films", { title: p.words.slice(0, 60), files: [{ artifact_id: p.artifact_id }] });
    go(`/chat/${made.film.conversation_id}`);
  });
async function forget(p: Piece): Promise<boolean> {
  const what = { picture: "picture", video: "video", music: "music", sound: "sound", speech: "recording" }[p.makes];
  const yes = await ask({ title: `Delete this ${what}?`, text: "Its file is deleted too, and there is no way back.", yes: "Delete", bad: true });
  return yes !== null && !!(await attempt(() => remove(`/media/pieces/${p.id}`).then(() => true)));
}

/** What a picture is called for somebody who does not see it. */
const said = (p: Piece) => p.words.slice(0, 200);

function Still({ p, className }: { p: Piece; className?: string }) {
  const [ref, seen] = useSeen<HTMLSpanElement>();
  const url = useFile(seen ? `/files/${p.artifact_id}` : null);
  return (
    <span ref={ref} className={cx("block overflow-hidden bg-sunken", className)}>
      {url && <img src={url} alt={said(p)} className="size-full object-cover" />}
    </span>
  );
}

function Film({ p }: { p: Piece }) {
  const [ref, seen] = useSeen<HTMLDivElement>();
  const url = useFile(seen ? `/files/${p.artifact_id}` : null);
  const { width, height } = p.values;
  return (
    <div ref={ref} className="grid max-h-100 place-items-center overflow-hidden rounded-lg bg-sunken" style={{ aspectRatio: width && height ? `${width} / ${height}` : "16 / 9" }}>
      {url && <video controls loop playsInline src={url} aria-label={said(p)} className="size-full object-contain" />}
    </div>
  );
}

/** A song of some minutes is large, so it is fetched when somebody wants to hear it. */
function Sound({ p }: { p: Piece }) {
  const [on, setOn] = useState(false);
  const url = useFile(on ? `/files/${p.artifact_id}` : null);
  if (url) return <audio controls autoPlay src={url} aria-label={said(p)} className="h-10 w-full" />;
  return (
    <Button small icon={Play} busy={on} className="self-start" onClick={() => setOn(true)}>
      Play
    </Button>
  );
}

const Fact = ({ name, children }: { name: string; children: ReactNode }) => (
  <div className="grid grid-cols-[8rem_1fr] gap-x-3">
    <dt className="text-faint">{name}</dt>
    <dd className="min-w-0 wrap-anywhere whitespace-pre-wrap">{children}</dd>
  </div>
);

/** All about a piece: what it was made from, and with which values. */
export function About({ p, maker, onClose }: { p: Piece; maker?: Maker; onClose: () => void }) {
  const picture = p.makes === "picture";
  const url = useFile(picture ? `/files/${p.artifact_id}` : null);
  const name = (id: string) => maker?.dials.find((d) => d.id === id)?.name ?? { speaker: "Voice", speed: "Speed" }[id] ?? id;
  const values = Object.entries(p.values).filter(([, value]) => value !== null && value !== "");
  return (
    <Dialog
      title={p.name ?? kindOf(p.makes).tab}
      width={picture ? "64rem" : "40rem"}
      onClose={onClose}
      footer={
        <>
          <Button kind="quiet" icon={Trash2} className="mr-auto" onClick={() => void forget(p).then((gone) => gone && onClose())}>
            Delete
          </Button>
          <Button icon={RotateCcw} onClick={() => (onClose(), onceMore(p))}>
            Use its words again
          </Button>
          <Button kind="main" data-first="" icon={Download} onClick={() => keep(p)}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4 text-sm">
        {picture && url && <img src={url} alt={said(p)} className="mx-auto max-h-[62vh] max-w-full rounded-lg object-contain" />}
        <div className="flex items-start gap-2">
          <p className="min-w-0 flex-1 whitespace-pre-wrap wrap-anywhere">{p.words}</p>
          <CopyButton text={p.words} label="Copy the words" />
        </div>
        <dl className="flex flex-col gap-1 border-t border-line pt-3 text-[0.8125rem]">
          <Fact name="Made by">{p.model_name}</Fact>
          {values.map(([id, value]) => (
            <Fact key={id} name={name(id)}>
              {value}
            </Fact>
          ))}
          {p.makes !== "speech" && <Fact name="Seed">{p.seed}</Fact>}
          <Fact name="When">
            {moment(p.created_at)}
            {tookOf(p) && `, it took ${tookOf(p)}`}
          </Fact>
        </dl>
      </div>
    </Dialog>
  );
}

export function PieceMenu({ p, onAbout }: { p: Piece; onAbout: () => void }) {
  const done = p.status === "DONE";
  return (
    <Pop role="menu" align="end" label="More" trigger={(b) => <IconButton {...b} small icon={MoreHorizontal} label="More" />}>
      {(close) => (
        <Menu
          close={close}
          items={[
            done && { label: "How it was made", pick: onAbout },
            { label: "Use its words again", note: "They go back into the form", icon: RotateCcw, pick: () => onceMore(p) },
            done && p.makes === "picture" && { label: "Begin a video with it", icon: Clapperboard, pick: () => begin(p) },
            done && p.makes === "video" && { label: "Cut it in the video editor", icon: Scissors, pick: () => void cut(p) },
            { label: "Delete", icon: Trash2, bad: true, line: true, pick: () => void forget(p) },
          ]}
        />
      )}
    </Pop>
  );
}

/** One piece of the gallery. */
export function PieceCard({ p, maker }: { p: Piece; maker?: Maker }) {
  const [open, setOpen] = useState(false);
  const [done, picture] = [p.status === "DONE", p.makes === "picture"];
  return (
    <Card className="flex min-w-0 flex-col gap-2 p-2.5">
      {done && picture && (
        <button type="button" onClick={() => setOpen(true)} aria-label={`Show it large: ${said(p)}`} className="block rounded-lg">
          <Still p={p} className="aspect-square rounded-lg" />
        </button>
      )}
      {done && p.makes === "video" && <Film p={p} />}
      <p className="line-clamp-2 px-0.5 text-[0.8375rem] wrap-anywhere">{p.words}</p>
      {!done && (
        <p className={cx("flex items-start gap-1.5 px-0.5 text-[0.8125rem]", p.status === "FAILED" ? "text-bad" : "text-faint")}>
          {p.status === "FAILED" ? <TriangleAlert size={14} aria-hidden className="mt-0.5 shrink-0" /> : <Ban size={14} aria-hidden className="mt-0.5 shrink-0" />}
          {p.status === "FAILED" ? p.problem : "Stopped"}
        </p>
      )}
      {done && !picture && p.makes !== "video" && <Sound p={p} />}
      <div className="mt-auto flex items-center gap-1">
        <p className="min-w-0 flex-1 truncate px-0.5 text-[0.78rem] text-faint" data-tip={moment(p.created_at)}>
          {done ? factsOf(p) : p.model_name}
        </p>
        {done && <IconButton small icon={Download} label="Save" onClick={() => keep(p)} />}
        <PieceMenu p={p} onAbout={() => setOpen(true)} />
      </div>
      {open && <About p={p} maker={maker} onClose={() => setOpen(false)} />}
    </Card>
  );
}

/** What there is of a picture or a video before it is done. */
function Preview({ id, at }: { id: string; at: number }) {
  const url = useFile(`/media/pieces/${id}/preview?at=${at}`);
  return <span className="block size-28 shrink-0 overflow-hidden rounded-lg bg-sunken">{url && <img src={url} alt="How it looks so far" className="size-full object-cover" />}</span>;
}

/** A piece that is being made, or that stands in line. */
export function AtWork({ p, now }: { p: Piece; now: MediaView["now"] }) {
  const [stopping, setStopping] = useState(false);
  const here = now?.id === p.id && p.status === "WORKING" ? now : null;
  const stop = () => {
    setStopping(true);
    void attempt(() => post(`/media/pieces/${p.id}/stop`)).then(() => setStopping(false));
  };
  return (
    <Card className="flex items-center gap-3 p-3">
      {here?.preview && <Preview id={p.id} at={here.preview} />}
      <div className="flex min-w-0 flex-1 flex-col gap-1.5">
        <p className="line-clamp-2 text-[0.8375rem] wrap-anywhere">{p.words}</p>
        <p role="status" className="flex items-center gap-2 text-[0.8125rem] text-soft tabular-nums">
          {here && <Rotor size={14} turning />}
          {standing(p, now)}
          <span className="truncate text-faint">{p.model_name}</span>
        </p>
        {here && here.share > 0 && <Bar done={here.share} all={1} label="How far it is" />}
      </div>
      <Button small icon={CircleStop} busy={stopping} onClick={stop}>
        Stop
      </Button>
    </Card>
  );
}

/** In a chat: what its models have made, below the answer it belongs to. */
export function Made({ pieces }: { pieces: Piece[] }) {
  const open = pieces.filter(isOpen);
  const { data } = useMedia(open.length > 0);
  const done = pieces.filter((p) => p.status === "DONE");
  if (!open.length && !done.length) return null;
  const seen = done.filter((p) => p.makes === "picture" || p.makes === "video");
  const heard = done.filter((p) => !seen.includes(p));
  return (
    <div className="flex flex-col gap-2.5">
      {seen.length > 0 && (
        <div className="flex flex-wrap gap-2.5">
          {seen.map((p) => (
            <InChat key={p.id} p={p} />
          ))}
        </div>
      )}
      {heard.map((p) => (
        <InChat key={p.id} p={p} />
      ))}
      {open.map((p) => (
        <AtWork key={p.id} p={p} now={data?.now ?? null} />
      ))}
    </div>
  );
}

function InChat({ p }: { p: Piece }) {
  const [open, setOpen] = useState(false);
  const url = useFile(p.makes === "picture" ? `/files/${p.artifact_id}` : null);
  const { width, height } = p.values;
  return (
    <figure className={cx("group/made relative m-0 flex flex-col gap-1", p.makes === "video" ? "w-120 max-w-full" : p.makes !== "picture" && "w-full max-w-xl")}>
      {p.makes === "picture" ? (
        // The room is kept from the start, so nothing jumps when the picture is there.
        <button type="button" onClick={() => setOpen(true)} aria-label={`Show it large: ${said(p)}`} style={{ aspectRatio: `${width || 1} / ${height || 1}` }} className="block h-80 max-w-full overflow-hidden rounded-xl border border-line bg-sunken">
          {url && <img src={url} alt={said(p)} className="size-full object-cover" />}
        </button>
      ) : p.makes === "video" ? (
        <Film p={p} />
      ) : (
        <Sound p={p} />
      )}
      <figcaption className="flex items-center gap-1 text-[0.78rem] text-faint">
        <span className="min-w-0 flex-1 truncate">{factsOf(p)}</span>
        <IconButton small icon={Download} label="Save" onClick={() => keep(p)} />
        <PieceMenu p={p} onAbout={() => setOpen(true)} />
      </figcaption>
      {open && <About p={p} onClose={() => setOpen(false)} />}
    </figure>
  );
}
