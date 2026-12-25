// What was typed and not sent yet, for each chat, as long as the window is open. The message box keeps no copy: whatever
// comes from beside it gets in once, and what was sent is gone for good.

import { store } from "./data";
import { join } from "./ear";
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
  /** The user goes on in the box. */
  back: (place: string) => change(place, { came: of(place).came + 1 }),
  /** Something the user pointed at. */
  point: (place: string, file: Artifact) => change(place, { files: [...of(place).files, file], came: of(place).came + 1 }),
  /** What was sent is gone. What came in meanwhile goes on in the chat `to`, which is a new one after the first message. */
  sent: (place: string, what: Draft, to: string) => {
    const now = of(place);
    const text = now.text.startsWith(what.text) ? now.text.slice(what.text.length).trimStart() : "";
    const files = now.files.filter((f) => !what.files.includes(f));
    change(place, { text: "", files: [] });
    if (text || files.length) change(to, { text: join(text, of(to).text), files: [...files, ...of(to).files] });
  },
};
