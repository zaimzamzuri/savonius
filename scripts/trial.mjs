// What try-update.mjs and try-mac.mjs share: how the app is installed, opened, asked and removed on this system.
import { execFileSync, spawn } from "node:child_process";
import { existsSync, readdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/** The folder with the installer. On a Mac a second one may follow, in which the app is tried instead of Applications. */
export const [, , folder, place = "/Applications"] = process.argv;
if (!folder) throw new Error("Say in which folder the installer is.");
const at = (path) => new URL(`../${path}`, import.meta.url);
export const brand = JSON.parse(readFileSync(at("config/brand.json"), "utf8"));
export const { version } = JSON.parse(readFileSync(at("apps/desktop/package.json"), "utf8"));

const local = process.env.LOCALAPPDATA ?? "";
const windows = {
  setup: `${brand.name}-setup.exe`,
  home: join(local, brand.name),
  own: join(local, brand.identifier),
  app: join(local, brand.name, `${brand.name}.exe`),
  install: () => execFileSync(join(folder, windows.setup), ["/S"]),
  /** Another one after every installation. */
  mark: () => statSync(join(windows.home, "uninstall.exe")).mtimeMs,
  open: (env = {}) => spawn(windows.app, [], { detached: true, stdio: "ignore", env: { ...process.env, ...env } }).unref(),
  end: (pid) => execFileSync("taskkill.exe", ["/PID", String(pid)]),
  remove: () => execFileSync(join(windows.home, "uninstall.exe"), ["/S"]),
};
const mac = {
  setup: `${brand.name}-mac.zip`,
  home: join(place, `${brand.name}.app`),
  own: join(homedir(), "Library", brand.identifier),
  app: join(place, `${brand.name}.app`),
  /** The line from the website. What it says and whether it worked. */
  line(...args) {
    try {
      const script = fileURLToPath(at("scripts/install.sh"));
      const said = execFileSync("/bin/sh", ["-c", 'exec "$0" "$@" 2>&1', "/bin/sh", script, "--to", place, ...args], { encoding: "utf8" });
      return { ok: true, said };
    } catch (e) {
      return { ok: false, said: String(e.stdout) };
    }
  },
  install() {
    const { ok, said } = mac.line("--from", folder, "--no-open");
    if (!ok) throw new Error(said);
  },
  mark: () => statSync(mac.app).ino,
  open(env = {}, ...args) {
    const all = Object.entries({ HOME: homedir(), ...env }).flatMap(([k, v]) => ["--env", `${k}=${v}`]);
    execFileSync("/usr/bin/open", ["-n", ...all, mac.app, ...(args.length ? ["--args", ...args] : [])]);
  },
  end: (pid) => process.kill(pid, "SIGTERM"),
  remove() {
    const { ok, said } = mac.line("--remove");
    if (!ok) throw new Error(said);
  },
};
export const here = process.platform === "darwin" ? mac : windows;
if (existsSync(here.home) || existsSync(here.own)) throw new Error("The app is installed here. Nothing was touched.");

export let bad = 0;
export function that(what, ok) {
  console.log(`${ok ? "ok " : "BAD"} ${what}`);
  if (!ok) bad++;
}
export const pause = (ms) => new Promise((go) => setTimeout(go, ms));
export async function until(what, is, seconds = 90) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await pause(250)) {
    const got = await is();
    if (got) return got;
  }
  that(`gave up waiting for ${what}`, false);
}

/** Where the engine of the open app answers. Null: it is not open. */
export function door() {
  try {
    return JSON.parse(readFileSync(join(here.own, "data", "open.json"), "utf8"));
  } catch {
    return null;
  }
}
export async function ask(method, path) {
  const now = door();
  if (!now) return null;
  const answer = await fetch(`${now.address}/api${path}`, { method, headers: { authorization: `Bearer ${now.token}` } }).catch(() => null);
  if (!answer) return null;
  const text = await answer.text();
  return { status: answer.status, body: text ? JSON.parse(text) : null };
}
export const engine = () => until("the engine", async () => (await ask("GET", "/state"))?.status === 200);
/** An engine can answer beside a window that stays empty. The log says when the page in it has come up and asked for news. */
export function page() {
  const logs = join(here.own, "data", "logs");
  return until("the page of its window", () => readdirSync(logs).some((name) => readFileSync(join(logs, name), "utf8").includes("a window is there")), 40);
}

/** Takes away the data as well, which stays when somebody removes the app, and says how it went. */
export async function finish() {
  await until("the end of its data", () => {
    try {
      rmSync(here.own, { recursive: true, force: true });
    } catch {
      // The web part takes a moment to let go.
    }
    return !existsSync(here.own);
  }, 40);
  console.log(bad ? `${bad} went wrong` : "all fine");
  process.exit(bad ? 1 : 0);
}
