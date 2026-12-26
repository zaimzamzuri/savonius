// All videos that are cut here. Each of them opens beside its chat.

import { Clapperboard, FilePlus2, MoreHorizontal, Pencil, Trash2 } from "lucide-react";
import { useState } from "react";
import { patch, post, remove } from "../../lib/api";
import { clockOf, useFilms } from "../../lib/film";
import { moment, plural } from "../../lib/format";
import { useMedia } from "../../lib/media";
import { go } from "../../lib/route";
import type { FilmEntry, FilmView, State } from "../../lib/types";
import { Card, Empty, IconButton, Loading, Menu, Notice, Page, Pop, Trouble, ask, attempt } from "../../ui";
import { PickFiles } from "../../ui/folder";
import { EngineCard } from "../local/engine";
import { PROGRAMS } from "../media/setup";

const open = (f: FilmEntry) => attempt(async () => go(`/chat/${(await post<{ conversation_id: string }>(`/films/${f.film.id}/chat`)).conversation_id}`));

function Cover({ f }: { f: FilmEntry }) {
  const [gone, setGone] = useState(false);
  const at = `/play/${f.play}/${f.cover}`;
  return (
    <span className="grid aspect-video w-full place-items-center overflow-hidden bg-[#0b0f0e] text-[#a9b6b2]">
      {!f.cover || gone ? (
        <Clapperboard size={26} strokeWidth={1.4} aria-hidden />
      ) : f.cover_kind === "picture" ? (
        <img src={`${at}/preview.jpg`} alt="" loading="lazy" className="size-full object-contain" onError={() => setGone(true)} />
      ) : (
        <video src={`${at}/preview.mp4#t=0.5`} preload="metadata" muted playsInline tabIndex={-1} aria-hidden className="size-full object-contain" onError={() => setGone(true)} />
      )}
    </span>
  );
}

function FilmCard({ f }: { f: FilmEntry }) {
  const { id, title } = f.film;
  const rename = async () => {
    const name = await ask({ title: "Rename the video", yes: "Rename", field: "Its name", value: title });
    if (name) await attempt(() => patch(`/films/${id}`, { title: name }));
  };
  const forget = async () => {
    const yes = await ask({ title: `Delete "${title}"?`, text: "What you have cut here is gone then. Your own files, the finished video and the chat stay.", yes: "Delete", bad: true });
    if (yes !== null) await attempt(() => remove(`/films/${id}`), "Deleted.");
  };
  return (
    <Card className="overflow-hidden">
      <button type="button" aria-label={`Open ${title}`} onClick={() => open(f)} className="block w-full">
        <Cover f={f} />
      </button>
      <div className="flex items-center gap-2 py-2 pr-2 pl-3.5">
        <button type="button" onClick={() => open(f)} className="min-w-0 flex-1 text-left">
          <span className="block truncate text-sm font-medium">{title}</span>
          <span className="block truncate text-[0.8125rem] text-faint">
            {clockOf(f.long, 0)} · {plural(f.files, "file")} · {moment(f.film.updated_at)}
          </span>
        </button>
        <Pop role="menu" align="end" label="More" trigger={(p) => <IconButton {...p} small icon={MoreHorizontal} label={`More for ${title}`} />}>
          {(close) => <Menu close={close} items={[{ label: "Rename", icon: Pencil, pick: () => void rename() }, { label: "Delete", icon: Trash2, bad: true, line: true, pick: () => void forget() }]} />}
        </Pop>
      </div>
    </Card>
  );
}

export default function Films({ state }: { state: State }) {
  const { data: all, error, reload } = useFilms();
  const { data: m } = useMedia();
  const [busy, setBusy] = useState(false);
  const engine = m?.engines.films;
  const ready = engine?.state === "ready";
  const start = async (paths: string[]) => {
    setBusy(true);
    const made = await attempt(() => post<FilmView>("/films", { files: paths.map((path) => ({ path })) }));
    setBusy(false);
    if (made) go(`/chat/${made.film.conversation_id}`);
  };
  const begin = <PickFiles kind="main" icon={FilePlus2} label="New video" busy={busy} onPick={start} />;
  return (
    <Page wide title="Video editor" about="Cut your videos by writing what you want, or by hand: pauses and ums, titles, music, subtitles in many languages, and the right shape for a telephone. Everything runs on your computer, and your own files are never changed." actions={ready && !!all?.length && begin}>
      {error && <Trouble error={error} retry={reload} />}
      {!all && !error && <Loading />}
      {engine && !ready && (
        <section aria-label="What cuts them" className="flex flex-col gap-3">
          <h2 className="text-lg">First, the program that cuts videos</h2>
          {engine.lacks ? <Notice tone="warn">{engine.lacks}</Notice> : <EngineCard e={engine} wish={state.settings.media.films} held={false} inside={state.system === "macos"} program={{ title: engine.title, place: "/media/engines/films", ...PROGRAMS.films }} />}
        </section>
      )}
      {all && !all.length && ready && (
        <Empty icon={Clapperboard} title="No videos yet" action={begin}>
          Choose a video, or several with pictures and music. It opens beside a chat, where you say what is to happen with it.
        </Empty>
      )}
      {!!all?.length && (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(min(16rem,100%),1fr))] gap-4">
          {all.map((f) => (
            <FilmCard key={f.film.id} f={f} />
          ))}
        </div>
      )}
      {ready && engine && (
        <details>
          <summary className="w-fit cursor-pointer rounded-md px-1.5 py-1 text-sm text-soft hover:bg-sunken">The program behind it</summary>
          <div className="pt-2">
            <EngineCard e={engine} wish={state.settings.media.films} held={false} inside={state.system === "macos"} program={{ title: engine.title, place: "/media/engines/films", ...PROGRAMS.films }} />
          </div>
        </details>
      )}
    </Page>
  );
}
