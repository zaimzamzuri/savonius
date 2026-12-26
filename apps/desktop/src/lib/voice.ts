// The microphone and the voice that reads: what the window keeps of both, and how they get along with each other. The models
// run on this computer or on another one of the user. The page only records, plays, and puts words into the message.

import { type Loudspeaker, type Message, Reader, type Reading, type Sound, messages, words } from "./aloud";
import { Problem, post, send } from "./api";
import { store, useData } from "./data";
import { drafts } from "./drafts";
import { Ear, RATE, join } from "./ear";
import { follow, stay } from "./live";
import pieces from "./pieces.js?url";
import { type At, HERE, there } from "./pcs";
import { CTRL } from "./system";
import type { LocalEngine, Settings, VoiceModel, VoiceView } from "./types";
import { fail, toast } from "../ui";

export const mic = store<"off" | "starting" | "on">("off");
/** Words that are still on their way into the message of the chat that is open. They may still change. */
export const heard = store("");
export const reading = store<Reading | null>(null);
/** The window in which the models for speech are chosen and brought here. */
export const settingUp = store(false);

export const useVoice = (on = true) => useData<VoiceView>(on ? "/voice" : null, "local", "settings", "voice", "pcs");
export const ready = (v: VoiceView, id: string) => v.models.some((m) => m.id === id && m.ready);
/** The PC that does it. */
export const doer = (v: VoiceView, does: VoiceModel["does"]): At => {
  const place = v.places[does];
  return place ? there(place) : HERE;
};
/** What is missing before the models can run, on every PC that does one of the two. */
export function engines(v: VoiceView): { at: At; engine: LocalEngine }[] {
  const all = (["listen", "read"] as const).map((does) => ({ at: doer(v, does), engine: v.places[does]?.engine ?? v.engine }));
  const missing = all.flatMap(({ at, engine }) => (engine.state === "ready" ? [] : [{ at, engine: engine as LocalEngine }]));
  return missing.filter((m, i) => missing.findIndex((o) => o.at.id === m.at.id) === i);
}

const names = new Intl.DisplayNames(["en"], { type: "language" });
/** Languages by their English names, for a choice. */
export const languages = (codes: string[]): [string, string][] =>
  codes.map((c): [string, string] => [c, names.of(c) ?? c]).sort((a, b) => a[1].localeCompare(b[1]));

// The microphone ---------------------------------------------------------------------------------

/** The chat that is open. */
let place = "new";
let ear: Ear | null = null;
let line: { stream: MediaStream; context: AudioContext } | null = null;
/** Counts, so that a start that takes long notices that it is no longer wanted. */
let turn = 0;

export const loudness = () => (mic.get() === "on" ? (ear?.loudness ?? 0) : 0);

function anEar(): Ear {
  const made: Ear = new Ear({
    hear: async (sound) => ((await (await send("POST", "/voice/hear", sound)).json()) as { text: string }).text,
    place: () => place,
    said: (place, text) => drafts.write(place, join(drafts.of(place).text, text)),
    changed: () => ear === made && heard.set(made.heard(place)),
    failed: (why) => {
      if (ear !== made) return;
      if (mic.get() !== "off") quit();
      fail(why);
    },
    read: (seconds) => reader.lately(seconds),
    soft: (on) => reader.soft(on),
    hush: () => reader.stop(),
  });
  return made;
}

/** Begins to listen. What is said before the model is ready is not lost. */
export async function listen(settings: Settings["voice"], v: VoiceView, desktop: boolean) {
  if (mic.get() !== "off") return;
  const mine = ++turn;
  mic.set("starting");
  // Whoever has spoken sends it with Enter.
  drafts.back(place);
  let stream: MediaStream | null = null;
  try {
    stream = await microphone(settings.microphone);
    if (mine !== turn) return;
    const context = new AudioContext({ sampleRate: RATE });
    line = { stream, context };
    await context.audioWorklet.addModule(pieces);
    if (mine !== turn) return;
    const node = new AudioWorkletNode(context, "pieces", { numberOfOutputs: 0 });
    const own = (ear = anEar());
    node.port.onmessage = (e: MessageEvent<Float32Array>) => own.take(e.data);
    context.createMediaStreamSource(stream).connect(node);
    stream.getAudioTracks()[0].onended = () => {
      if (mine !== turn) return;
      quit();
      toast("The microphone is gone.", "bad", "Plug it in again, and then click on the microphone.");
    };
    mic.set("on");
    stay("microphone", true);
  } catch (e) {
    if (mine === turn) {
      quit();
      fail(whyNot(e, desktop));
    }
    return;
  } finally {
    if (mine !== turn) stream?.getTracks().forEach((t) => t.stop());
  }
  if (settings.aloud !== "never") wakeReader(v);
  post("/voice/wake", { does: "listen" }).catch((e) => {
    if (mine !== turn) return;
    quit();
    fail(e);
  });
}

/** Stops listening at once. What was said until now is still written down. */
export function quit() {
  turn++;
  line?.stream.getTracks().forEach((t) => t.stop());
  void line?.context.close();
  line = null;
  stay("microphone", false);
  mic.set("off");
  void ear?.finish();
}

/** The words so far are part of the message now. */
export const finish = () => ear?.finish() ?? Promise.resolve();
/** The user has changed what was heard last. */
export const taken = (place: string) => ear?.taken(place);
export const hold = (on: boolean) => ear?.hold(on);

/** Another chat is open now. `from`: it was begun there, so what is being said goes along. */
export function enter(to: string, from?: string) {
  place = to;
  if (from) ear?.move(from, to);
  heard.set(ear?.heard(to) ?? "");
  reader.leave(to);
}

async function microphone(name: string): Promise<MediaStream> {
  const media = navigator.mediaDevices;
  if (!media?.getUserMedia) throw new Problem("microphone", "The microphone cannot be used at this address.", "Open the app in its own window, or at 127.0.0.1 in a browser on this computer.");
  const ask = (id?: string) => media.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true, channelCount: 1, ...(id && { deviceId: { exact: id } }) } });
  const find = async () => (await microphones()).find((d) => d.label === name)?.deviceId;
  const known = name ? await find() : undefined;
  const stream = await ask(known);
  if (!name || known) return stream;
  // A browser tells the names only while one of them is used.
  const id = await find();
  if (!id) {
    toast(`“${name}” is not there, so the usual microphone listens.`, "bad");
    return stream;
  }
  stream.getTracks().forEach((t) => t.stop());
  return ask(id);
}
/** Without a name there are none as long as the browser was not allowed to use one of them. */
export const microphones = async () => (await navigator.mediaDevices?.enumerateDevices())?.filter((d) => d.kind === "audioinput" && d.label && !["default", "communications"].includes(d.deviceId)) ?? [];
/** Asks for the microphone, and does not listen. */
export async function askForIt(desktop: boolean) {
  try {
    (await microphone("")).getTracks().forEach((t) => t.stop());
  } catch (e) {
    throw whyNot(e, desktop);
  }
}

/** What the browser says is only a name. Exported for the tests. */
export function whyNot(e: unknown, desktop: boolean): unknown {
  const problem = (text: string, advice: string) => new Problem("microphone", text, advice);
  switch (e instanceof Error ? e.name : "") {
    case "NotAllowedError":
      return problem(
        "The microphone may not be used.",
        desktop
          ? CTRL === "Cmd"
          ? "macOS decides that: System Settings, Privacy & Security, Microphone. Switch the app on there."
          : "Windows decides that: Settings, Privacy & security, Microphone. “Let desktop apps access your microphone” has to be on."
          : "Allow it with the sign in the address bar of the browser, and then click on the microphone again.",
      );
    case "NotFoundError":
      return problem("No microphone was found.", "Plug one in, or switch it on in the sound settings.");
    case "NotReadableError":
      return problem("The microphone cannot be used right now.", "Another program may keep it for itself. Close that one, and then try again.");
    case "NotSupportedError":
      return problem("This browser does not record in the form that is needed.", "Open the app in its own window, or in Edge or Chrome.");
    default:
      return e;
  }
}

// The voice that reads ---------------------------------------------------------------------------

interface Spoken extends Sound {
  buffer: AudioBuffer;
  from: number;
}
class Speaker implements Loudspeaker<Spoken> {
  private context = new AudioContext();
  private volume = this.context.createGain();
  private playing = new Set<AudioBufferSourceNode>();
  private rests = 0;

  constructor() {
    this.volume.connect(this.context.destination);
    this.rest(1000);
  }
  now = () => this.context.currentTime;
  open = async (file: ArrayBuffer) => {
    clearTimeout(this.rests);
    if (this.context.state !== "running") void this.context.resume();
    if (!this.playing.size) {
      this.volume.gain.cancelScheduledValues(0);
      this.volume.gain.value = 1;
    }
    const buffer = await this.context.decodeAudioData(file);
    const [from, to] = words(buffer.getChannelData(0), buffer.sampleRate);
    return { buffer, from, seconds: to - from };
  };
  play = ({ buffer, from, seconds }: Spoken, at: number) => {
    const source = new AudioBufferSourceNode(this.context, { buffer });
    source.connect(this.volume);
    source.onended = () => this.playing.delete(source);
    source.start(at, from, seconds);
    this.playing.add(source);
  };
  soft = (on: boolean) => {
    this.volume.gain.setTargetAtTime(on ? 0.15 : 1, this.now(), on ? 0.03 : 0.15);
  };
  stop = () => {
    // A sound that breaks off at once ends with a click.
    this.volume.gain.setTargetAtTime(0, this.now(), 0.015);
    for (const source of this.playing) source.stop(this.now() + 0.08);
    this.playing.clear();
    this.rest(200);
  };
  /** While a context runs, the computer does not go to sleep. */
  private rest(after: number) {
    clearTimeout(this.rests);
    this.rests = window.setTimeout(() => void this.context.suspend(), after);
  }
}

/** The model that reads, as far as the reading has to know it. */
let voice = { name: "", languages: [] as string[] };
let told = "";
const reader = new Reader<Spoken>(
  {
    say: async (text, signal) => (await send("POST", "/voice/say", { text }, signal)).arrayBuffer(),
    talking: () => mic.get() === "on" && !!ear?.talking,
    onlyEnglish: () => voice.languages.join() === "en",
    strange: () => {
      if (told === voice.name) return;
      told = voice.name;
      toast(`${voice.name} speaks nothing but English, so the rest is not read aloud.`, "bad", "VoxCPM2 speaks 30 languages. It is in Settings, on the page Voice.");
    },
    changed: (now, over) => {
      reading.set((old) => (old && now && old.run === now.run ? old : now));
      if (over) stay("reading", false);
    },
    failed: fail,
  },
  () => new Speaker(),
);

const reads = (v: VoiceView) => v.models.find((m) => m.id === v.reads);
/** Whether the answer to the next question is read aloud. */
export const readsAloud = (settings: Settings["voice"], v: VoiceView | undefined): v is VoiceView =>
  !!v && ready(v, v.reads) && (settings.aloud === "always" || (settings.aloud === "speaking" && mic.get() !== "off"));

/**
 * It takes a moment until it is in memory. One that works on the graphics card has to come before the model that answers, so
 * that this one takes what is left there.
 */
export function wakeReader(v: VoiceView) {
  if (!ready(v, v.reads)) return;
  // On an iPhone a page may begin to sound only within five seconds after a tap. The answer can take longer than that.
  reader.prepare();
  // If it does not work, the first sentence says why.
  post("/voice/wake", { does: "read" }).catch(() => {});
}

/** Reads the answer of a run while it is written. */
export function readAlong(run: string, place: string, v: VoiceView) {
  voice = reads(v) ?? voice;
  const tell = reader.begin(run, place);
  stay("reading", true);
  let all: Message[] = [];
  const end = follow(run, (now, event) => {
    all = messages(all, now, event);
    tell(all, now.done);
    if (now.done) queueMicrotask(() => end());
  });
}

/** Reads a text that is complete. */
export function read(run: string, place: string, text: string, v: VoiceView) {
  voice = reads(v) ?? voice;
  reader.begin(run, place)([{ text, done: true }], true);
}

export const quiet = () => reader.stop();
