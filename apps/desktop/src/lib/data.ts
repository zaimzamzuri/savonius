// What the window shows is always read from the engine. A list is read once, shared by everybody who shows it, and
// read again when the engine says that it changed.

import { useCallback, useEffect, useSyncExternalStore } from "react";
import { asProblem, get, type Problem } from "./api";

interface Entry {
  now: { data?: unknown; error?: Problem };
  topics: Set<string>;
  watchers: Set<() => void>;
  loading: Promise<void> | null;
  /** Something changed while it was being read. */
  again: boolean;
  stale: boolean;
}

const entries = new Map<string, Entry>();
const NOTHING: Entry["now"] = {};

function entry(path: string): Entry {
  let e = entries.get(path);
  if (!e) {
    e = { now: NOTHING, topics: new Set(), watchers: new Set(), loading: null, again: false, stale: true };
    entries.set(path, e);
  }
  return e;
}

export function load(path: string): Promise<void> {
  const e = entry(path);
  if (e.loading) {
    e.again = true;
    return e.loading;
  }
  e.stale = false;
  e.loading = get(path)
    .then(
      (data) => {
        // The same answer again must not draw the page again.
        if (e.now.error || JSON.stringify(e.now.data) !== JSON.stringify(data)) e.now = { data };
      },
      (error) => {
        e.now = { data: e.now.data, error: asProblem(error) };
      },
    )
    .then(async () => {
      e.loading = null;
      e.watchers.forEach((w) => w());
      if (e.again) {
        e.again = false;
        await load(path);
      }
    });
  return e.loading;
}

const waiting = new Set<string>();
let timer = 0;
/** The engine says that something changed. Several changes in a row are answered with one reading. */
export function touch(topic: string) {
  waiting.add(topic);
  timer ||= window.setTimeout(() => {
    timer = 0;
    const topics = [...waiting];
    waiting.clear();
    for (const [path, e] of entries) {
      if (!topics.some((t) => t === "*" || e.topics.has(t))) continue;
      if (e.watchers.size) void load(path);
      else e.stale = true;
    }
    if (entries.size > 300) for (const [path, e] of entries) if (!e.watchers.size && e.stale) entries.delete(path);
  }, 60);
}

export interface Data<T> {
  data: T | undefined;
  error: Problem | undefined;
  reload: () => Promise<void>;
}

/** `topics`: what the engine calls the things this depends on. A null path reads nothing. */
export function useData<T>(path: string | null, ...topics: string[]): Data<T> {
  const key = topics.join();
  const watch = useCallback(
    (changed: () => void) => {
      if (path === null) return () => {};
      const e = entry(path);
      e.watchers.add(changed);
      return () => e.watchers.delete(changed);
    },
    [path],
  );
  const read = () => (path === null ? NOTHING : entry(path).now);
  const now = useSyncExternalStore(watch, read, read);
  useEffect(() => {
    if (path === null) return;
    const e = entry(path);
    key.split(",").forEach((t) => t && e.topics.add(t));
    if (e.stale) void load(path);
  }, [path, key]);
  const reload = useCallback(() => (path === null ? Promise.resolve() : load(path)), [path]);
  return { data: now.data as T | undefined, error: now.error, reload };
}

/** A value outside of React that parts of the window watch. */
export function store<T>(initial: T) {
  let value = initial;
  const watchers = new Set<() => void>();
  const watch = (w: () => void) => {
    watchers.add(w);
    return () => watchers.delete(w);
  };
  const get = () => value;
  return {
    get,
    set(next: T | ((old: T) => T)) {
      const v = typeof next === "function" ? (next as (old: T) => T)(value) : next;
      if (Object.is(v, value)) return;
      value = v;
      watchers.forEach((w) => w());
    },
    use: () => useSyncExternalStore(watch, get, get),
  };
}
