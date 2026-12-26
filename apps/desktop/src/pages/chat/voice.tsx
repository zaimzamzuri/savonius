// Speaking instead of typing, and hearing the answer: the microphone in the message box, the loudspeaker below an answer, and
// the window that brings the two models for it.

import { Download, Mic, Volume2, VolumeX } from "lucide-react";
import { type CSSProperties, type ReactNode, useEffect, useRef, useState } from "react";
import { post } from "../../lib/api";
import { load } from "../../lib/data";
import { size } from "../../lib/format";
import { OnPc } from "../../lib/pcs";
import { change } from "../../lib/state";
import type { Settings, State, VoiceModel, VoiceView } from "../../lib/types";
import { doer, engines, languages, listen, loudness, mic, quiet, quit, read, reading, ready, settingUp, useVoice } from "../../lib/voice";
import { Bar, Button, Dialog, Field, IconButton, Notice, Select, attempt, cx, toast } from "../../ui";
import { Rotor } from "../../ui/rotor";
import { Download as OnItsWay } from "../local/download";

/** Stands in the message box. `place`: the chat that is open. */
export function Microphone({ state, place }: { state: State; place: string }) {
  const { data: v } = useVoice();
  const now = mic.use();
  const aloud = reading.use();
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (now !== "on") return;
    let [frame, last] = [0, ""];
    const draw = () => {
      const level = loudness().toFixed(1);
      if (level !== last) button.current?.style.setProperty("--level", (last = level));
      frame = requestAnimationFrame(draw);
    };
    draw();
    return () => cancelAnimationFrame(frame);
  }, [now]);
  const click = () => {
    if (now !== "off") return quit();
    if (!v) return;
    if (!ready(v, v.listens)) return settingUp.set(true);
    void listen(state.settings.voice, v, state.desktop);
  };
  const label = { off: "Speak instead of typing", starting: "Getting the microphone ready", on: "Stop listening" }[now];
  return (
    <>
      {aloud?.place === place && <IconButton small on icon={VolumeX} label="Stop reading aloud" onClick={quiet} />}
      <button
        ref={button}
        type="button"
        aria-label={label}
        aria-pressed={now === "on"}
        data-tip={label}
        onClick={click}
        style={{ "--level": 0 } as CSSProperties}
        className={cx("grid size-8 place-items-center rounded-full transition-colors", now === "on" ? "listens bg-tint text-accent" : "text-soft hover:bg-sunken hover:text-text")}
      >
        {now === "starting" ? <Rotor size={16} turning /> : <Mic size={17} aria-hidden />}
      </button>
    </>
  );
}

/** Below an answer. `run`: which one it is. */
export function ReadAloud({ run, place, text }: { run: string; place: string; text: string }) {
  const { data: v } = useVoice();
  const on = reading.use()?.run === run;
  const click = () => {
    if (on) quiet();
    else if (v && ready(v, v.reads)) read(run, place, text, v);
    else if (v) settingUp.set(true);
  };
  return <IconButton small on={on} icon={on ? VolumeX : Volume2} label={on ? "Stop reading aloud" : "Read aloud"} onClick={click} />;
}

const inWords = (m: VoiceModel) => `${m.name}, ${m.here ? "is here" : size(m.size)}`;

/** Opens at the first click on the microphone. Whoever closes it is told when they can speak, wherever they are then. */
export function SetUp({ state }: { state: State }) {
  const open = settingUp.use();
  const [waits, setWaits] = useState(false);
  const { data: v } = useVoice(open || waits);
  const broken = v?.models.find((m) => m.coming?.state === "failed");
  const done = !!v && ready(v, v.listens) && !v.models.some((m) => m.coming);
  useEffect(() => {
    // Whoever has the window open sees it there.
    if (!waits || open || !(done || broken)) return;
    setWaits(false);
    if (done) toast("You can speak now.", "good", "Click on the microphone beside the button that sends.", 9000);
    else toast(`${broken!.name} has not arrived.`, "bad", broken!.coming!.problem ?? "");
  }, [waits, open, done, broken]);
  const close = () => {
    if (done || broken) setWaits(false);
    settingUp.set(false);
  };
  return open && v ? <SetUpDialog v={v} state={state} voice={state.settings.voice} onWait={() => setWaits(true)} onClose={close} /> : null;
}

/** Everything with one click: what listens, what reads aloud, and llama.cpp if it is not there yet. */
export function SetUpDialog({ v, state, voice, onWait, onClose }: { v: VoiceView; state: State; voice: Settings["voice"]; onWait: () => void; onClose: () => void }) {
  const [listens, setListens] = useState(v.listens);
  const [language, setLanguage] = useState(voice.language);
  const [chosen, setChosen] = useState<string | null>(null);
  const [asked, setAsked] = useState(false);
  const [ears, voices] = [v.models.filter((m) => m.does === "listen"), v.models.filter((m) => m.does === "read")];
  // The one that is there already, or else the first one that speaks the language of the user and runs on the PC.
  const suits = voices.find((m) => m.here) ?? voices.find((m) => m.fits && (!language || m.languages.includes(language))) ?? voices[0];
  const reads = chosen ?? suits.id;
  const wanted = v.models.filter((m) => m.id === listens || m.id === reads);
  const missing = wanted.filter((m) => !m.here);
  const llama = engines(v);
  const works = llama.reduce((n, { engine }) => n + (engine.choices.find((c) => c.id === engine.first)?.size ?? 0), 0);
  const coming = v.models.filter((m) => m.coming);
  const alone = !v.places.listen && !v.places.read;
  const get = async () => {
    setAsked(true);
    await attempt(async () => {
      // "Never" is what this window has set when nothing was to read aloud.
      await change({ voice: { listens, language, reads: reads || voice.reads, aloud: !reads ? "never" : voice.aloud === "never" ? null : voice.aloud } });
      await post("/voice/setup", { models: wanted.map((m) => m.id) });
      await load("/voice");
      onWait();
    });
    setAsked(false);
  };
  const about = (id: string, more?: ReactNode) => (
    <>
      {v.models.find((m) => m.id === id)?.about} {more}
    </>
  );
  const done = !missing.length && !llama.length;
  const goes = llama.some(({ engine }) => engine.work) || coming.some((m) => ["waiting", "loading"].includes(m.coming!.state));
  return (
    <Dialog
      title="Speak and listen"
      onClose={onClose}
      footer={
        done ? (
          <Button
            kind="main"
            icon={Mic}
            onClick={() => {
              onClose();
              void listen(voice, v, state.desktop);
            }}
          >
            Start speaking
          </Button>
        ) : goes || coming.length ? (
          <Button onClick={onClose}>{goes ? "Close, it goes on" : "Close"}</Button>
        ) : (
          <>
            <Button kind="quiet" onClick={onClose}>
              Not now
            </Button>
            <Button kind="main" data-first="" icon={Download} busy={asked} onClick={get}>
              Get it ({size(missing.reduce((n, m) => n + m.size, works))})
            </Button>
          </>
        )
      }
    >
      <div className="flex flex-col gap-4 text-sm">
        <p className="text-soft">
          {alone ? (
            "Two small models do this on your computer: one writes down what you say, the other one reads answers aloud. Your voice stays here. Only the text goes to the model that you use."
          ) : (
            <>
              Two small models do this: on {doer(v, "listen").name} one writes down what you say, and on {doer(v, "read").name} the other one reads answers aloud. Your voice stays on your own PCs. Only the text goes to the model that you use.
            </>
          )}
        </p>
        {done ? (
          <Notice tone="good">Everything is here. Click on the microphone and speak. Your words appear in the message, and Enter sends it.</Notice>
        ) : goes || coming.length ? (
          <ul className="flex flex-col gap-3">
            {llama.map(
              ({ at, engine: { work } }) =>
                work && (
                  <li key={at.id}>
                    <span className="font-medium">llama.cpp, which runs them{!alone && ` on ${at.name}`}</span>
                    <p className="mb-2 text-[0.8125rem] text-faint tabular-nums">{work.waits ?? `${size(work.done)} of ${size(work.size)}`}</p>
                    <Bar done={work.done} all={work.size} label="llama.cpp: how much has arrived" />
                  </li>
                ),
            )}
            {coming.map((m) => (
              <li key={m.id}>
                <OnPc value={doer(v, m.does)}>
                  <OnItsWay d={m.coming!} name={m.name} />
                </OnPc>
              </li>
            ))}
          </ul>
        ) : (
          <>
            <Field label="You speak" note="Short words are understood better when this is set.">
              {(id) => <Select id={id} value={language} options={[["", "Several languages, it finds out by itself"], ...languages(ears.find((m) => m.id === listens)?.languages ?? [])]} onPick={setLanguage} />}
            </Field>
            <Field label="Listens" note={about(listens)}>
              {(id) => <Select id={id} value={listens} options={ears.map((m) => [m.id, inWords(m)])} onPick={setListens} />}
            </Field>
            <Field label="Reads aloud" note={reads ? about(reads, voices.find((m) => m.id === reads)?.fits === false && <span className="text-warn">{doer(v, "read").title} does not have one.</span>) : "Answers are only shown."}>
              {(id) => <Select id={id} value={reads} options={[...voices.map((m): [string, string] => [m.id, inWords(m)]), ["", "Nothing"]]} onPick={setChosen} />}
            </Field>
            {llama.map(({ at, engine: { problem } }) => problem && <Notice key={at.id} tone="bad">{problem}</Notice>)}
            {works > 0 && <p className="text-faint">llama.cpp, which runs them, comes along: {size(works)}.</p>}
          </>
        )}
      </div>
    </Dialog>
  );
}
