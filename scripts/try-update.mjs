// Lets an installed app update itself, the way a click on "Install and restart" does it, on a Windows that has never seen
// the app. The new version is the same installer under another number, offered by this computer and signed for real:
//
//   node scripts/update-note.mjs FOLDER --as 9.9.9    and sign FOLDER/update.json
//   node scripts/try-update.mjs FOLDER                (with the installer, the note and its signature)
//
// It refuses to start where the app is really installed.
import { execFileSync, spawn } from "node:child_process";
import { createReadStream, existsSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { basename, join } from "node:path";

const folder = process.argv[2];
const brand = JSON.parse(readFileSync(new URL("../config/brand.json", import.meta.url), "utf8"));
const note = JSON.parse(readFileSync(join(folder, "update.json"), "utf8"));
const base = process.env.LOCALAPPDATA;
const home = join(base, brand.name);
const own = join(base, brand.identifier);
const app = join(home, `${brand.name}.exe`);
if (existsSync(home) || existsSync(own)) throw new Error("The app is installed here. Nothing was touched.");

let bad = 0;
const that = (what, ok) => {
  console.log(`${ok ? "ok " : "BAD"} ${what}`);
  if (!ok) bad++;
};
const pause = (ms) => new Promise((go) => setTimeout(go, ms));
async function until(what, is, seconds = 90) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await pause(250)) {
    const got = await is();
    if (got) return got;
  }
  that(`gave up waiting for ${what}`, false);
}
const open = () => {
  try {
    return JSON.parse(readFileSync(join(own, "data", "open.json"), "utf8"));
  } catch {
    return null;
  }
};
async function ask(method, path) {
  const door = open();
  if (!door) return null;
  const answer = await fetch(`${door.address}/api${path}`, { method, headers: { authorization: `Bearer ${door.token}` } }).catch(() => null);
  if (!answer) return null;
  const text = await answer.text();
  return { status: answer.status, body: text ? JSON.parse(text) : null };
}
const update = async () => (await ask("GET", "/update"))?.body;

let broken = true; // one byte of the installer
const server = createServer((request, answer) => {
  const file = join(folder, basename(new URL(request.url, "http://here").pathname));
  if (!existsSync(file)) return answer.writeHead(404).end();
  if (broken && file.endsWith(".exe")) {
    const all = readFileSync(file);
    all[all.length - 100] ^= 1;
    return answer.writeHead(200, { "content-length": all.length }).end(all);
  }
  answer.writeHead(200, { "content-length": statSync(file).size });
  createReadStream(file).pipe(answer);
});
await new Promise((go) => server.listen(0, "127.0.0.1", go));

console.log(`-- install version ${JSON.parse(readFileSync(new URL("../apps/desktop/package.json", import.meta.url), "utf8")).version}`);
execFileSync(join(folder, `${brand.name}-setup.exe`), ["/S"]);
that("it is there", existsSync(app));
const mark = join(home, "uninstall.exe");
const before = statSync(mark).mtimeMs;
const name = `${brand.slug.toUpperCase().replaceAll("-", "_")}_UPDATES`;
spawn(app, [], { detached: true, stdio: "ignore", env: { ...process.env, [name]: `http://127.0.0.1:${server.address().port}/update.json` } }).unref();
await until("the engine", async () => (await ask("GET", "/state"))?.status === 200);
const first = open();

console.log("-- look for a new version");
const seen = (await ask("POST", "/update/look"))?.body;
that(`it finds ${note.version} and says what changed`, seen?.news?.version === note.version && seen.news.changes.length > 0 && !seen.cannot);

console.log("-- a download that was changed on its way");
await ask("POST", "/update");
const stopped = await until("the refusal", async () => ((now) => now?.step === "none" && now.problem && now)(await update()));
that("it is refused, and the app goes on", /damaged/.test(stopped?.problem ?? "") && open()?.pid === first.pid && statSync(mark).mtimeMs === before);

console.log("-- the real one");
broken = false;
that("a click starts it", (await ask("POST", "/update"))?.status === 204);
const second = await until("the new start", async () => ((now) => now && now.pid !== first.pid && now)(open()), 180);
that("the installer did its work", statSync(mark).mtimeMs > before);
await until("the engine", async () => (await ask("GET", "/state"))?.status === 200);
const after = await update();
// The new version is the old one under another number, so the app has to notice that it is not what was promised.
that("the app is open again and knows how it went", after?.step === "none" && (after.problem ?? "").includes(note.version));

console.log("-- remove it");
if (second) execFileSync("taskkill.exe", ["/PID", String(second.pid)]);
await until("the end", () => !open(), 40);
await pause(1500);
execFileSync(join(home, "uninstall.exe"), ["/S"]);
await until("the end of the program", () => !existsSync(app), 40);
server.close();
await until("the end of its data", () => {
  try {
    rmSync(own, { recursive: true, force: true });
  } catch {
    // The web part takes a moment to let go.
  }
  return !existsSync(own);
}, 40);
console.log(bad ? `${bad} went wrong` : "all fine");
process.exit(bad ? 1 : 0);
