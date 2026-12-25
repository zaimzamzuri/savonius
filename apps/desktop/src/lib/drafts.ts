// What was typed and not sent yet, for each chat, as long as the window is open. The message box keeps no copy: whatever
// comes from beside it gets in once, and what was sent is gone for good.

import { store } from "./data";
import type { Artifact } from "./types";

export interface Draft {
  text: string;
  files: Artifact[];
  /** Counts what came from beside the box. After each of them the user goes on writing there. */
  came: number;
}
const EMPTY: Draft = { text: "", files: [], came: 0 };
const all = store<ReadonlyMap<string, Draft>>(new Map());

const of = (place: string) => all.get().get(place) ?? EMPTY;
const change = (place: string, to: Partial<Draft>) => all.set((old) => new Map(old).set(place, { ...of(place), ...to }));

export const drafts = {
  of,
  use: (place: string) => all.use().get(place) ?? EMPTY,
  write: (place: string, text: string) => change(place, { text }),
  add: (place: string, file: Artifact) => change(place, { files: [...of(place).files, file] }),
  drop: (place: string, file: string) => change(place, { files: of(place).files.filter((f) => f.id !== file) }),
  /** An idea to begin with. */
  begin: (place: string, text: string) => change(place, { text, came: of(place).came + 1 }),
  /** Something the user pointed at. */
  point: (place: string, file: Artifact) => change(place, { files: [...of(place).files, file], came: of(place).came + 1 }),
  sent: (place: string) => change(place, { text: "", files: [] }),
};
