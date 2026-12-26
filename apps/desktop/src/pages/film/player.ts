// Plays a film that so far is only a row of clips. Two players take turns, so that the next clip is ready when one ends. What
// they show is painted on one canvas, cut to the shape of the film.

import { store } from "../../lib/data";
import { clipAt, cropOf, focusOf, heardAt, longOf, startsOf } from "../../lib/film";
import type { FilmClip, FilmCut, FilmFile } from "../../lib/types";

export interface Reel {
  cut: FilmCut;
  files: FilmFile[];
  long: number;
  /** The address below which the small copies lie. */
  at: string;
}
/** Lines of the picture here. The small copies have no more. */
const LINES = 540;
/** A sound may run so far away from the picture until it is put back. */
const DRIFT = 0.2;
/** So close to the end of a clip its last picture has been seen. */
const NEARLY = 12;
/** Safari lets a page play only what was once begun with a click. So each of them is begun with the first one. */
const unlock = (m: HTMLMediaElement) => {
  if (!m.src || !m.paused) return;
  m.play().catch(() => {});
  m.pause();
};
export const copyOf = (at: string, f: FilmFile) => `${at}/${f.letter}/${{ video: "preview.mp4", picture: "preview.jpg", sound: "preview.m4a" }[f.kind]}`;

export class Player {
  readonly time = store(0);
  readonly playing = store(false);
  /** Why nothing can be heard or seen. */
  readonly problem = store("");
  private film: Reel | null = null;
  private canvas: HTMLCanvasElement | null = null;
  private readonly tiny = document.createElement("canvas");
  private readonly videos = [this.video(), this.video()];
  private readonly pictures = new Map<string, HTMLImageElement>();
  private readonly sounds = new Map<string, HTMLAudioElement>();
  /** The player whose picture is seen. */
  private front = 0;
  /** The clip that is seen. */
  private now = -1;
  private frame = 0;
  /** When the picture that stands now came up, on the clock of the page. */
  private since = 0;
  /** Where a player goes as soon as it has found its last place. */
  private readonly wanted = new Map<HTMLVideoElement, number>();
  private readonly hide = () => document.hidden && this.pause();

  constructor() {
    document.addEventListener("visibilitychange", this.hide);
  }

  private video(): HTMLVideoElement {
    const v = document.createElement("video");
    v.preload = "auto";
    v.playsInline = true;
    v.disablePictureInPicture = true;
    v.addEventListener("seeked", () => {
      const to = this.wanted.get(v);
      this.wanted.delete(v);
      if (to !== undefined) v.currentTime = to;
      else this.paint();
    });
    v.addEventListener("loadeddata", () => this.paint());
    return v;
  }

  onto(canvas: HTMLCanvasElement | null) {
    this.canvas = canvas;
    this.paint();
  }

  /** The film has changed. What is seen stays at the same moment. */
  show(film: Reel) {
    this.film = film;
    for (const [id, sound] of this.sounds)
      if (!film.cut.sounds.some((s) => s.id === id)) {
        sound.pause();
        this.sounds.delete(id);
      }
    // A file that is made ready anew is another one behind the same address.
    const there = new Set(film.files.filter((f) => f.ready).map((f) => copyOf(film.at, f)));
    for (const v of this.videos) if (v.dataset.from && !there.has(v.dataset.from)) this.empty(v);
    for (const from of this.pictures.keys()) if (!there.has(from)) this.pictures.delete(from);
    this.go(this.time.get());
  }

  private empty(v: HTMLVideoElement) {
    v.pause();
    delete v.dataset.from;
    v.removeAttribute("src");
    v.load();
  }

  close() {
    this.pause();
    document.removeEventListener("visibilitychange", this.hide);
    this.videos.forEach((v) => this.empty(v));
    this.sounds.forEach((s) => s.removeAttribute("src"));
    this.film = null;
  }

  private fileOf(c: FilmClip | undefined): FilmFile | undefined {
    return this.film?.files.find((f) => f.letter === c?.file && f.ready);
  }
  private moves(c: FilmClip | undefined) {
    return this.fileOf(c)?.kind === "video";
  }

  /** Puts a player at this place of a clip. */
  private put(v: HTMLVideoElement, c: FilmClip, inside: number) {
    const file = this.fileOf(c);
    if (file?.kind !== "video") return;
    const from = copyOf(this.film!.at, file);
    if (v.dataset.from !== from) {
      v.dataset.from = from;
      v.src = from;
      this.wanted.delete(v);
    }
    v.volume = Math.min(1, c.volume / 100);
    const to = (c.from + inside) / 1000;
    if (v.seeking && v.readyState > 0) this.wanted.set(v, to);
    else if (Math.abs(v.currentTime - to) > 0.002) v.currentTime = to;
  }
  /** The next clip waits in the player that is not seen. */
  private prepare() {
    const clips = this.film!.cut.clips;
    const next = clips[this.now + 1];
    if (next && !this.goesOn(clips[this.now], next)) this.put(this.videos[1 - this.front], next, 0);
  }
  /** Nothing is missing between two clips, so the same player simply plays on. */
  private goesOn(a: FilmClip | undefined, b: FilmClip) {
    return !!a && a.file === b.file && Math.abs(a.to - b.from) < 40 && this.moves(a);
  }

  go(time: number) {
    const film = this.film;
    if (!film) return;
    const to = Math.max(0, Math.min(Math.round(time), film.long));
    this.time.set(to);
    this.now = clipAt(film.cut.clips, to);
    const clip = film.cut.clips[this.now];
    if (!clip) return this.paint();
    const inside = Math.min(to - startsOf(film.cut.clips)[this.now], longOf(clip) - 1);
    this.since = performance.now() - inside;
    this.put(this.videos[this.front], clip, inside);
    this.videos[1 - this.front].pause();
    this.prepare();
    this.hear();
    if (this.playing.get()) this.run();
    this.paint();
  }

  play() {
    const film = this.film;
    if (!film?.cut.clips.length || this.playing.get()) return;
    if (this.time.get() >= film.long - NEARLY) this.go(0);
    this.hear();
    [...this.videos, ...this.sounds.values()].forEach(unlock);
    this.playing.set(true);
    const clip = film.cut.clips[this.now];
    this.since = performance.now() - (this.time.get() - startsOf(film.cut.clips)[this.now]);
    if (!this.moves(clip)) this.videos[this.front].pause();
    this.run();
    cancelAnimationFrame(this.frame);
    this.frame = requestAnimationFrame(this.tick);
  }
  pause() {
    this.playing.set(false);
    cancelAnimationFrame(this.frame);
    this.videos.forEach((v) => v.pause());
    this.sounds.forEach((s) => s.pause());
  }
  toggle() {
    if (this.playing.get()) this.pause();
    else this.play();
  }

  private run() {
    const v = this.videos[this.front];
    if (!this.moves(this.film?.cut.clips[this.now])) return v.pause();
    v.play().then(
      () => this.problem.set(""),
      (e: Error) => {
        // A jump in between is no fault.
        if (e.name === "AbortError" || !this.playing.get()) return;
        this.pause();
        this.problem.set("The video does not play here. Press play once more.");
      },
    );
  }

  private readonly tick = () => {
    const film = this.film;
    if (!film || !this.playing.get()) return;
    this.frame = requestAnimationFrame(this.tick);
    const clip = film.cut.clips[this.now];
    const v = this.videos[this.front];
    const moves = this.moves(clip);
    if (moves && (v.seeking || v.readyState < 2)) return;
    const inside = moves ? v.currentTime * 1000 - clip.from : performance.now() - this.since;
    if (inside >= longOf(clip) - NEARLY || (moves && v.ended)) return this.over(film);
    this.time.set(startsOf(film.cut.clips)[this.now] + Math.max(0, inside));
    this.hear();
    this.paint();
  };

  private over(film: Reel) {
    const [a, b] = [film.cut.clips[this.now], film.cut.clips[this.now + 1]];
    if (!b) {
      this.pause();
      this.time.set(film.long);
      return;
    }
    this.now += 1;
    this.time.set(startsOf(film.cut.clips)[this.now]);
    if (this.goesOn(a, b)) this.videos[this.front].volume = Math.min(1, b.volume / 100);
    else {
      this.videos[this.front].pause();
      this.since = performance.now();
      if (this.moves(b)) {
        this.front = 1 - this.front;
        this.put(this.videos[this.front], b, 0);
        this.run();
      }
    }
    this.prepare();
    this.paint();
  }

  /** Music and other sounds follow the picture. */
  private hear() {
    const film = this.film!;
    for (const s of film.cut.sounds) {
      const file = film.files.find((f) => f.letter === s.file && f.ready && f.sound);
      if (!file) continue;
      let sound = this.sounds.get(s.id);
      const from = copyOf(film.at, file);
      if (!sound || sound.dataset.from !== from) {
        sound?.pause();
        sound = new Audio(from);
        sound.dataset.from = from;
        sound.preload = "auto";
        this.sounds.set(s.id, sound);
      }
      const at = heardAt(s, file, film.long, this.time.get());
      if (!at || !this.playing.get()) {
        if (!sound.paused) sound.pause();
        continue;
      }
      sound.volume = at.volume;
      if (Math.abs(sound.currentTime - at.at / 1000) > DRIFT && !sound.seeking) sound.currentTime = at.at / 1000;
      if (sound.paused) sound.play().catch(() => {});
    }
  }

  private pictureOf(from: string): HTMLImageElement {
    let picture = this.pictures.get(from);
    if (!picture) {
      picture = new Image();
      picture.onload = () => this.paint();
      picture.src = from;
      this.pictures.set(from, picture);
    }
    return picture;
  }

  paint() {
    const [film, canvas] = [this.film, this.canvas];
    const g = canvas?.getContext("2d");
    if (!film || !canvas || !g) return;
    const short = Math.min(film.cut.width, film.cut.height);
    const [w, h] = [film.cut.width, film.cut.height].map((n) => Math.round((n * LINES) / short));
    if (canvas.width !== w || canvas.height !== h) [canvas.width, canvas.height] = [w, h];
    const clip = film.cut.clips[this.now];
    const file = this.fileOf(clip);
    if (!clip || !file) return g.clearRect(0, 0, w, h);
    const v = this.videos[this.front];
    const picture = file.kind === "picture" ? this.pictureOf(copyOf(film.at, file)) : null;
    const [from, width, height] = picture ? [picture, picture.naturalWidth, picture.naturalHeight] : [v, v.videoWidth, v.videoHeight];
    // Until the new picture is there the last one stays.
    if (!width || (!picture && v.readyState < 2)) return;
    if (clip.whole) {
      // Small first and then large again: that blurs it, as it will be in the finished video.
      const t = this.tiny;
      [t.width, t.height] = [Math.max(2, Math.round(w / 32)), Math.max(2, Math.round(h / 32))];
      const back = cropOf(width, height, t, 50);
      t.getContext("2d")!.drawImage(from, back.x, back.y, back.width, back.height, 0, 0, t.width, t.height);
      g.imageSmoothingQuality = "high";
      g.drawImage(t, 0, 0, w, h);
      g.fillStyle = "rgb(0 0 0 / 0.08)";
      g.fillRect(0, 0, w, h);
      const scale = Math.min(w / width, h / height);
      g.drawImage(from, (w - width * scale) / 2, (h - height * scale) / 2, width * scale, height * scale);
    } else {
      const at = picture ? clip.from : v.currentTime * 1000;
      const part = cropOf(width, height, { width: w, height: h }, focusOf(clip, file, at));
      g.drawImage(from, part.x, part.y, part.width, part.height, 0, 0, w, h);
    }
  }
}
