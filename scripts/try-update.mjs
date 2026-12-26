// Lets an installed app update itself, the way a click on "Install and restart" does it, on a computer that has never seen
// the app. The new version is the same installer under another number, offered by this computer and signed for real:
//
//   node scripts/update-note.mjs FOLDER --as 9.9.9    and sign FOLDER/update.json
//   node scripts/try-update.mjs FOLDER                (with the installer, the note and its signature)
//
// It refuses to start where the app is really installed.
import { createReadStream, existsSync, readFileSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { basename, join } from "node:path";
import { ask, brand, door, engine, finish, folder, here, pause, that, until, version } from "./trial.mjs";

const note = JSON.parse(readFileSync(join(folder, "update.json"), "utf8"));
const update = async () => (await ask("GET", "/update"))?.body;

let broken = true; // one byte of the installer
const server = createServer((request, answer) => {
  const file = join(folder, basename(new URL(request.url, "http://here").pathname));
  if (!existsSync(file)) return answer.writeHead(404).end();
  if (broken && file.endsWith(here.setup)) {
    const all = readFileSync(file);
    all[all.length - 100] ^= 1;
    return answer.writeHead(200, { "content-length": all.length }).end(all);
  }
  answer.writeHead(200, { "content-length": statSync(file).size });
  createReadStream(file).pipe(answer);
});
await new Promise((go) => server.listen(0, "127.0.0.1", go));

console.log(`-- install version ${version}`);
here.install();
that("it is there", existsSync(here.app));
const before = here.mark();
const name = `${brand.slug.toUpperCase().replaceAll("-", "_")}_UPDATES`;
here.open({ [name]: `http://127.0.0.1:${server.address().port}/update.json` });
await engine();
const first = door();

console.log("-- look for a new version");
const seen = (await ask("POST", "/update/look"))?.body;
that(`it finds ${note.version} and says what changed`, seen?.news?.version === note.version && seen.news.changes.length > 0 && !seen.cannot);

console.log("-- a download that was changed on its way");
await ask("POST", "/update");
const stopped = await until("the refusal", async () => ((now) => now?.step === "none" && now.problem && now)(await update()));
that("it is refused, and the app goes on", /damaged/.test(stopped?.problem ?? "") && door()?.pid === first.pid && here.mark() === before);

console.log("-- the real one");
broken = false;
that("a click starts it", (await ask("POST", "/update"))?.status === 204);
const second = await until("the new start", async () => ((now) => now && now.pid !== first.pid && now)(door()), 180);
that("the new version is in the place of the old one", here.mark() !== before);
await engine();
const after = await update();
// The new version is the old one under another number, so the app has to notice that it is not what was promised.
that("the app is open again and knows how it went", after?.step === "none" && (after.problem ?? "").includes(note.version));

console.log("-- remove it");
if (second) here.end(second.pid);
await until("the end", () => !door(), 40);
await pause(1500);
here.remove();
await until("the end of the program", () => !existsSync(here.app), 40);
server.close();
await finish();
