// Finds out where somebody speaks, and has it written down while they do. After about a second the first words are there.
// The whole phrase is looked at again and again until the speaker pauses, because a word is often clear only from the next.

/** What the microphone gives: 16,000 numbers a second, in pieces of 32 ms. */
export const RATE = 16_000;
export const PIECE = 512;
const pieces = (seconds: number) => Math.round((seconds * RATE) / PIECE);

/** The soft beginning of a word comes before the sound that is loud enough to notice. */
const BEFORE = pieces(0.3);
/** Less than this is a click or a knock, and nobody is asked about it. */
const WORD = pieces(0.16);
const FIRST = pieces(1.3);
const AGAIN = pieces(0.7);
/** A short pause: the words so far are looked at as a whole. The phrase may still go on. */
const REST = pieces(0.6);
const OVER = pieces(1.6);
/** Sound after the last loud piece that belongs to the last word. */
const TAIL = pieces(0.2);
/** The longer a phrase, the longer it takes to write it down. From here on a breath is enough to begin a new one. */
const LONG = pieces(14);
const BREATH = pieces(0.26);
const LIMIT = pieces(25);
/** What the quietest moment of so many pieces has is the noise of the room. */
const ROOM = pieces(3);

interface Phrase {
  /** The chat that the words belong to. */
  place: string;
  sound: Float32Array[];
  levels: number[];
  /** Which of the pieces are loud enough for a voice. */
  loud: number[];
  over: boolean;
  /** It was cut although nobody paused. */
  cut: boolean;
  /** How much of it was asked about, and how much of it the text covers. */
  asked: number;
  known: number;
  text: string;
  /** It began while something was read aloud, and may be nothing but that. */
  doubt: boolean;
}

export interface Around {
  /** Has a recording written down. Nothing comes back for noise. */
  hear: (sound: Blob) => Promise<string>;
  /** The chat that is open. */
  place: () => string;
  /** A phrase is complete. */
  said: (place: string, text: string) => void;
  /** Other words are on their way than a moment ago. */
  changed: () => void;
  failed: (why: unknown) => void;
  /** What was read aloud in the last seconds. Null: nothing. */
  read: (seconds: number) => string | null;
  /** Somebody may be speaking, so that it is read more softly. */
  soft: (on: boolean) => void;
  /** Somebody is speaking, so nothing is read any more. */
  hush: () => void;
}

export class Ear {
  /** How loud it is, from 0 to 1. */
  loudness = 0;
  private phrases: Phrase[] = [];
  private before: Float32Array[] = [];
  private lately: number[] = [];
  private begins: boolean[] = [];
  private asking: Phrase | null = null;
  private held = false;
  private waiting: (() => void)[] = [];
  /** Louder than what came back from the loudspeakers has to be who wants to interrupt. */
  private echo = -Infinity;

  constructor(private around: Around) {}

  private get open(): Phrase | null {
    const last = this.phrases.at(-1);
    return last && !last.over ? last : null;
  }

  /** The next piece of sound. */
  take(piece: Float32Array) {
    const level = decibels(piece);
    this.loudness = Math.min(1, Math.max(0, (level + 55) / 40));
    this.lately = [...this.lately, level].slice(-ROOM);
    const quietest = Math.max(-70, Math.min(...this.lately));
    // In the first second there may have been nothing but a voice.
    const room = this.lately.length < pieces(1) ? Math.min(quietest, -45) : quietest;
    const { open } = this;
    const reads = this.around.read(0.5) !== null;
    // A click just before the reading began. What follows is the reading.
    if (open && reads && open.loud.length < WORD) open.doubt = true;
    const loud = level > Math.max(open ? room + 6 : room + 9, open ? -53 : -50, reads && (!open || open.doubt) ? this.echo + 4 : -Infinity);
    if (!open) {
      this.before = [...this.before, piece].slice(-BEFORE);
      this.begins = [...this.begins, loud].slice(-5);
      if (this.begins.filter(Boolean).length >= 3) this.begin(reads);
      return;
    }
    if (loud) open.loud.push(open.sound.length);
    open.sound.push(piece);
    open.levels.push(level);
    if (quiet(open) >= (open.sound.length > LONG ? BREATH : OVER)) this.end(open);
    else if (open.sound.length >= LIMIT) this.split(open);
    this.ask();
  }

  private begin(reads: boolean) {
    const { before, begins } = this;
    [this.before, this.begins] = [[], []];
    const loud = begins.flatMap((is, i) => (is ? [before.length - begins.length + i] : []));
    this.phrases.push({ ...EMPTY, place: this.around.place(), sound: before, levels: before.map(decibels), loud, doubt: reads });
    if (reads) this.around.soft(true);
  }

  private end(phrase: Phrase) {
    phrase.over = true;
    this.before = [];
    this.begins = [];
  }

  /** Nobody pauses for so long. The quietest place of the last seconds is most likely between two words. */
  private split(phrase: Phrase) {
    const from = phrase.levels.length - pieces(4);
    let best = from;
    for (let i = from; i < phrase.levels.length - 3; i++) if (near(phrase.levels, i) < near(phrase.levels, best)) best = i;
    const rest = { ...part(phrase, best), doubt: phrase.doubt };
    Object.assign(phrase, { sound: phrase.sound.slice(0, best), levels: phrase.levels.slice(0, best), loud: phrase.loud.filter((i) => i < best), over: true, cut: true, asked: 0 });
    this.phrases.push(rest);
  }

  /** Whether there is something new in it to ask about. */
  private due(p: Phrase): boolean {
    if (p.loud.length < WORD || p.asked >= p.sound.length || p.asked > p.loud.at(-1)! + TAIL) return false;
    if (p.over || quiet(p) >= REST) return true;
    return p.sound.length >= FIRST && p.sound.length - p.asked >= AGAIN;
  }

  /** One question at a time, the oldest phrase first. */
  private ask() {
    if (this.asking) return;
    const phrase = this.phrases.find((p) => this.due(p));
    if (!phrase) return this.settle();
    this.asking = phrase;
    const size = phrase.sound.length;
    phrase.asked = size;
    this.around.hear(recording(phrase.sound)).then(
      (text) => this.answered(phrase, size, text),
      (why) => {
        // The words so far stay. Whoever gets the message decides whether to go on.
        phrase.asked = Infinity;
        this.asking = null;
        this.settle();
        this.around.failed(why);
      },
    );
  }

  private answered(phrase: Phrase, size: number, text: string) {
    this.asking = null;
    // The user may have made the words their own in the meantime, or the phrase was cut.
    if (this.phrases.includes(phrase) && size <= phrase.sound.length) Object.assign(phrase, { text, known: size });
    this.settle();
    this.ask();
  }

  /** Is it what the loudspeakers say, or does somebody want to interrupt? */
  private judge(phrase: Phrase) {
    const rests = phrase.over || quiet(phrase) >= REST;
    const verdict = whose(phrase.text, this.around.read((phrase.sound.length * PIECE) / RATE + 1) ?? "", rests);
    if (verdict === "unsure") return;
    if (verdict === "own") {
      phrase.doubt = false;
      return this.around.hush();
    }
    const loudest = phrase.loud.map((i) => phrase.levels[i]).sort((a, b) => a - b);
    const level = loudest[Math.floor(loudest.length * 0.8)] ?? -Infinity;
    // A cough is no reason to become deaf, so noise counts only a little.
    this.echo = verdict === "echo" ? Math.max(this.echo, level) : Math.min(level, Math.max(this.echo, -50) + 3);
    this.phrases = this.phrases.filter((p) => p !== phrase);
    this.around.soft(false);
  }

  /** Hands over what is complete, in the order in which it was said. */
  private settle() {
    for (const p of [...this.phrases]) if (p.doubt && p.known && p !== this.asking && !this.due(p)) this.judge(p);
    while (!this.held && this.phrases[0]?.over && this.asking !== this.phrases[0] && !this.due(this.phrases[0])) {
      const { place, text, cut, doubt } = this.phrases.shift()!;
      if (doubt) this.around.soft(false);
      else if (text) this.around.said(place, cut ? text.replace(/(?<!\.)[.。]$/, "") : text);
    }
    this.around.changed();
    if (!this.phrases.some((p) => p.over)) this.waiting.splice(0).forEach((go) => go());
  }

  /** The words that are on their way for this chat. */
  heard(place: string): string {
    return this.held ? "" : this.phrases.filter((p) => p.place === place && !p.doubt).reduce((all, p) => join(all, p.text), "");
  }

  /** Somebody is speaking, or has paused for a moment. */
  get talking(): boolean {
    const { open } = this;
    return !!open && !open.doubt && open.loud.length >= WORD;
  }

  /** What was said so far is written down to the end. */
  finish(): Promise<void> {
    this.held = false;
    const { open } = this;
    if (open) this.end(open);
    this.ask();
    return this.phrases.length ? new Promise((go) => this.waiting.push(go)) : Promise.resolve();
  }

  /** The user has changed the words that were heard last, so they are part of the text now. What comes after them is new. */
  taken(place: string) {
    this.phrases = this.phrases.flatMap((p) => {
      if (p.place !== place || !p.text || p.doubt) return [p];
      const rest = part(p, p.known);
      return rest.loud.length ? [{ ...rest, over: p.over }] : [];
    });
    this.around.changed();
  }

  /** While somebody types with a keyboard that puts signs together, the text must not change. */
  hold(on: boolean) {
    this.held = on;
    this.settle();
  }

  /** A new chat has got its place. */
  move(from: string, to: string) {
    for (const p of this.phrases) if (p.place === from) p.place = to;
    this.around.changed();
  }
}

const EMPTY = { over: false, cut: false, asked: 0, known: 0, text: "", doubt: false };
const quiet = (p: Phrase) => p.sound.length - 1 - (p.loud.at(-1) ?? 0);
const near = (levels: number[], i: number) => levels[i - 1] + levels[i] + levels[i + 1];
/** What comes after this piece, as a phrase of its own. */
const part = (p: Phrase, from: number): Phrase => ({
  ...EMPTY, place: p.place, sound: p.sound.slice(from), levels: p.levels.slice(from), loud: p.loud.filter((i) => i >= from).map((i) => i - from),
});

export function decibels(piece: Float32Array): number {
  let sum = 0;
  for (const x of piece) sum += x * x;
  return 10 * Math.log10(sum / piece.length + 1e-10);
}

/** A WAV file: numbers of 16 bits, one channel. The engine takes no other. */
export function recording(sound: Float32Array[]): Blob {
  const length = sound.reduce((n, p) => n + p.length, 0);
  const file = new DataView(new ArrayBuffer(44 + length * 2));
  const words = (at: number, text: string) => [...text].forEach((c, i) => file.setUint8(at + i, c.charCodeAt(0)));
  words(0, "RIFF");
  file.setUint32(4, 36 + length * 2, true);
  words(8, "WAVEfmt ");
  file.setUint32(16, 16, true);
  file.setUint16(20, 1, true);
  file.setUint16(22, 1, true);
  file.setUint32(24, RATE, true);
  file.setUint32(28, RATE * 2, true);
  file.setUint16(32, 2, true);
  file.setUint16(34, 16, true);
  words(36, "data");
  file.setUint32(40, length * 2, true);
  let at = 44;
  for (const piece of sound) for (const x of piece) file.setInt16((at += 2) - 2, Math.max(-1, Math.min(1, x)) * 0x7fff, true);
  return new Blob([file.buffer as ArrayBuffer], { type: "audio/wav" });
}

/** Two parts of a text. Chinese and Japanese have no space between sentences. */
export function join(a: string, b: string): string {
  if (!a || !b || /\s$/.test(a)) return a + b;
  return /[\u3040-\u30ff\u3400-\u9fff。！？，、]$/.test(a) && /^[\u3040-\u30ff\u3400-\u9fff]/.test(b) ? a + b : `${a} ${b}`;
}

const words = (text: string) => text.toLowerCase().match(/[\u3040-\u30ff\u3400-\u9fff]|[\p{L}\p{N}]+/gu) ?? [];
/** Whose words were heard while this was read aloud. `rests`: nothing more comes for the moment. */
export function whose(heard: string, read: string, rests: boolean): "own" | "echo" | "noise" | "unsure" {
  const [a, b] = [words(heard), words(read)];
  if (!a.length) return rests ? "noise" : "unsure";
  // How many of them come in the same order in what was read.
  let row = new Array<number>(b.length + 1).fill(0);
  for (const w of a) row = row.reduce<number[]>((now, _, i) => (now.push(i ? (b[i - 1] === w ? row[i - 1] + 1 : Math.max(row[i], now[i - 1])) : 0), now), []);
  const same = row.at(-1)!;
  if (same < a.length * 0.7) return "own";
  // "Green." may be the answer to what was just asked, and may be the question itself.
  if (a.length < 3) return rests ? "own" : "unsure";
  return "echo";
}
