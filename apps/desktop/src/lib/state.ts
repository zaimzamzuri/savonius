// How the app stands, its settings, and what the window remembers about itself.

import { patch } from "./api";
import { load, useData } from "./data";
import type { Mode, Model, Project, Settings, State, Tool } from "./types";

export const useAppState = () =>
  useData<State>("/state", "state", "settings", "approvals", "providers", "models", "runs", "notes");
export const useModels = () => useData<Model[]>("/models", "models", "providers", "usage");
/** It runs on a computer of the user, so there is no price and no allowance. */
export const atHome = (m: Pick<Model, "class">) => m.class === "OWN_COMPUTER";
export const useProjects = () => useData<Project[]>("/projects", "projects");
export const useTools = () => useData<{ tools: Tool[]; titles: Record<string, string>; groups: { id: string; about: string; tools: string[] }[]; browser: string | null }>("/tools", "tools", "words", "settings");

type Deep<T> = { [K in keyof T]?: T[K] extends object ? Deep<T[K]> | null : T[K] | null };
/** Changes settings. Null brings a default back. */
export async function change(settings: Deep<Settings>) {
  await patch("/settings", settings);
  await load("/state");
}
export async function rememberUi(ui: Record<string, unknown>) {
  await patch("/ui", ui).catch(() => {});
  await load("/state");
}

export const MODES: { id: Mode; name: string; short: string; about: string }[] = [
  { id: "instant", name: "Instant", short: "Quick and light", about: "The quickest answer with as little of your free allowance as possible." },
  { id: "smart", name: "Smart", short: "Finds the right model", about: "Looks at the question and picks the model that fits. The usual choice." },
  { id: "coding", name: "Coding", short: "Works in a project", about: "For code: reads and changes files, runs commands and tests." },
  { id: "deep-work", name: "Deep Work", short: "A team for big jobs", about: "Makes a plan, gives the parts to several agents and checks the result. Takes longer and uses more." },
  { id: "consensus", name: "Consensus", short: "Several opinions", about: "Asks different models the same thing and works out what they agree on." },
];
export const modeName = (id: string) => MODES.find((m) => m.id === id)?.name ?? id;
