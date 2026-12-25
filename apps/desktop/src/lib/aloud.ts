// Reads answers aloud, while they are written or later on. Each piece is fetched just before it is its turn, so that little
// is done in vain when somebody interrupts.

import type { LiveRun } from "./live";
import { type Piece, isEnglish, next } from "./spoken";

/** One message of an answer. An agent writes several of them. */
export interface Message {
  text: string;
  /** It does not grow any more. */
  done: boolean;
}

/** What is read at the moment: which answer, and in which chat. */
export interface Reading {
  run: string;
  place: string;
}

export interface Sound {
  /** From the first to the last word. */
  seconds: number;
}
export interface Loudspeaker<S extends Sound> {
  /** In seconds. It stands still while nothing is played. */
  now: () => number;
  open: (file: ArrayBuffer) => Promise<S>;
  play: (sound: S, at: number) => void;
  soft: (on: boolean) => void;
  stop: () => void;
}
export interface Needs {
  /** Has a text read. What comes back is a WAV file. */
  say: (text: string, signal: AbortSignal) => Promise<ArrayBuffer>;
  /** Somebody is speaking, so the reading does not begin now. */
  talking: () => boolean;
  /** The voice knows English and nothing else. */
  onlyEnglish: () => boolean;
  /** So this answer, or a part of it, is not read. */
  strange: () => void;
  /** `over`: the reading has ended, and does not only wait for more. */
  changed: (now: Reading | null, over: boolean) => void;
  failed: (why: unknown) => void;
}

interface Job extends Reading {
  messages: Message[];
  /** Nothing more will come. */
  over: boolean;
  /** Which message is next, and from where on. */
  n: number;
  at: number;
  english: boolean;
  stopped: AbortController;
  /** What was read, and when. */
  said: { text: string; from: number; to: number }[];
  /** When the next piece may begin. */
  next: number;
  wake: () => void;
}

/** Seconds between two sentences, and between two parts of an answer. */
const PAUSE = 0.15;
const REST = 0.4;
/** So many seconds of sound are ready before it is their turn. */
const AHEAD = 10;

const wait = (seconds: number) => new Promise<void>((go) => setTimeout(go, Math.max(0, seconds) * 1000));

export class Reader<S extends Sound> {
  private job: Job | null = null;
  private speaker: Loudspeaker<S> | null = null;
  /** What was read before, until when on the clock of the loudspeaker, and when that was. */
  private past = { said: [] as Job["said"], at: 0, when: 0 };

  constructor(
    private to: Needs,
    private get: () => Loudspeaker<S>,
  ) {}

  /** The loudspeaker, before there is something to read. */
  prepare = () => (this.speaker ??= this.get());

  /** Reads an answer from its beginning. What comes back takes everything that is known of it so far. */
  begin(run: string, place: string): (messages: Message[], over: boolean) => void {
    this.stop();
    const job: Job = { run, place, messages: [], over: false, n: 0, at: 0, english: true, stopped: new AbortController(), said: [], next: 0, wake: () => {} };
    this.job = job;
    void this.go(job);
    return (messages, over) => {
      [job.messages, job.over] = [messages, over];
      job.wake();
    };
  }

  stop() {
    const { job } = this;
    this.job = null;
    if (!job) return;
    this.past = { said: job.said, at: this.speaker?.now() ?? 0, when: performance.now() };
    job.stopped.abort();
    job.wake();
    this.speaker?.stop();
    this.to.changed(null, true);
  }

  /** The chat is no longer open. */
  leave(place: string) {
    if (this.job && this.job.place !== place) this.stop();
  }

  soft(on: boolean) {
    this.speaker?.soft(on);
  }

  /** The words that came out of the loudspeakers in the last seconds. Null: none. */
  lately(seconds: number): string | null {
    const now = performance.now();
    const words = [this.past, { said: this.job?.said ?? [], at: this.speaker?.now() ?? 0, when: now }].flatMap(({ said, at, when }) => {
      const since = at + (now - when) / 1000 - seconds;
      return said.flatMap(({ text, from, to }) => {
        if (from > at || to < since) return [];
        const all = text.split(" ");
        const place = (t: number) => ((t - from) / (to - from)) * all.length;
        return all.slice(Math.max(0, Math.floor(place(since)) - 2), Math.ceil(place(at)) + 2);
      });
    });
    return words.length ? words.join(" ") : null;
  }

  private async go(job: Job) {
    const gone = () => this.job !== job;
    try {
      for (;;) {
        const piece = await this.next(job);
        if (gone()) return;
        if (!piece) break;
        if (this.to.onlyEnglish()) {
          job.english = isEnglish(piece.text) ?? job.english;
          if (!job.english) {
            this.to.strange();
            continue;
          }
        }
        this.to.changed({ run: job.run, place: job.place }, false);
        const speaker = this.prepare();
        const sound = await speaker.open(await this.to.say(piece.text, job.stopped.signal));
        while (!gone() && !job.said.length && this.to.talking()) await wait(0.1);
        if (gone()) return;
        const at = Math.max(speaker.now() + 0.05, job.next);
        speaker.play(sound, at);
        job.said.push({ text: piece.text, from: at, to: at + sound.seconds });
        job.next = at + sound.seconds + (piece.rests ? REST : PAUSE);
        await this.heard(job, AHEAD);
        if (gone()) return;
      }
      await this.heard(job, 0);
    } catch (e) {
      if (!gone()) this.to.failed(e);
    }
    if (!gone()) this.stop();
  }

  /** Waits until no more than so many seconds are still to come. */
  private async heard(job: Job, ahead: number) {
    while (this.job === job) {
      const left = (job.said.at(-1)?.to ?? 0) - (this.speaker?.now() ?? 0) - ahead;
      if (left <= 0) return;
      await wait(Math.min(left, 0.25));
    }
  }

  /** The next piece with words in it, as soon as there is one. Null: this was all. */
  private async next(job: Job): Promise<Piece | null> {
    while (this.job === job) {
      const message = job.messages[job.n];
      if (message) {
        // The model may have been changed in the middle, and its half answer is gone.
        job.at = Math.min(job.at, message.text.length);
        // The first two are short: the voice begins soon, and the second one is ready before the first one ends.
        const piece = next(message.text, job.at, message.done, job.said.length < 2);
        if (piece) job.at = piece.to;
        else if (message.done) [job.n, job.at] = [job.n + 1, 0];
        if (piece?.text) return piece;
        if (piece || message.done) continue;
      }
      if (job.over) return null;
      const more = new Promise<void>((go) => (job.wake = go));
      // While it is quiet for longer, there is nothing to stop.
      if (job.said.length) await Promise.race([more, this.heard(job, 0)]);
      if (this.job === job && job.messages[job.n] === message && !job.over) {
        this.to.changed(null, false);
        await more;
      }
    }
    return null;
  }
}

/** The messages of an answer, from what is told about it. Each new one begins where the last one is complete. */
export function messages(old: Message[], run: Pick<LiveRun, "main" | "done">, event: string | null): Message[] {
  const last = old.at(-1);
  const before = event === "message_started" && last?.text ? [...old.slice(0, -1), { ...last, done: true }] : old.slice(0, -1);
  return [...before, { text: run.main.text.replaceAll("\r", ""), done: !!run.main.stored || run.done }];
}

/** Where the words are in a sound, in seconds. Readers leave a third of a second and more around them. */
export function words(sound: Float32Array, rate: number): [number, number] {
  const loud = 0.004;
  let [from, to] = [0, sound.length];
  while (from < to && Math.abs(sound[from]) < loud) from++;
  while (to > from && Math.abs(sound[to - 1]) < loud) to--;
  return [Math.max(0, from / rate - 0.05), Math.min(sound.length, to + rate * 0.1) / rate];
}
