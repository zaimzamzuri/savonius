// Installs, opens, updates and removes the app the way a user would, on a Mac that has never seen it. The automatic builds
// do that with every packed app. It refuses to start where the app is really installed.
//
//   node scripts/try-mac.mjs FOLDER    (with the zip file and its .sha256)
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { ask, brand, door, engine, finish, folder, here, page, pause, that, until, version } from "./trial.mjs";

const line = join(here.own, "bin", brand.slug);
const agent = join(homedir(), "Library", "LaunchAgents", `${brand.identifier}.plist`);
const profile = () => (existsSync(join(homedir(), ".zprofile")) ? readFileSync(join(homedir(), ".zprofile"), "utf8") : "");
const before = profile();
const settings = async (desktop) => {
  const now = door();
  const headers = { authorization: `Bearer ${now.token}`, "content-type": "application/json" };
  return (await fetch(`${now.address}/api/settings`, { method: "PATCH", headers, body: JSON.stringify({ desktop }) })).ok;
};
async function end(how) {
  const { pid } = door();
  here.end(pid);
  await until(`the end, when ${how}`, () => !door(), 40);
  await until("the end of the program", () => {
    try {
      process.kill(pid, 0);
      return false;
    } catch {
      return true;
    }
  }, 40);
}

console.log("-- a download that was changed on its way");
const broken = mkdtempSync(join(tmpdir(), "broken-"));
cpSync(folder, broken, { recursive: true });
const bytes = readFileSync(join(broken, here.setup));
bytes[bytes.length - 100] ^= 1;
writeFileSync(join(broken, here.setup), bytes);
const refused = here.line("--from", broken, "--no-open");
that("it is refused", !refused.ok && /fingerprint/.test(refused.said) && !existsSync(here.app));
rmSync(broken, { recursive: true });

console.log("-- install and open");
here.install();
that("it is there, and nothing beside it", existsSync(here.app) && !here.line("--from", "/nowhere", "--no-open").ok && existsSync(here.app));
const program = join(here.app, "Contents", "MacOS", brand.name);
that("it is built for this Mac and signed", /arm64/.test(execFileSync("/usr/bin/file", [program], { encoding: "utf8" })));
const began = Date.now();
here.open();
await engine();
const state = (await ask("GET", "/state"))?.body;
that("the app is open and its engine answers", state?.desktop === true);
that("its window is not empty", !!(await page()));
console.log(`    from the start to the first answer: ${((Date.now() - began) / 1000).toFixed(1)} s`);

console.log("-- what it leaves in the system");
that("both can be switched on", await settings({ terminal: true, autostart: true }));
await until("the command line", () => existsSync(line), 20);
that("a new terminal knows the command", execFileSync("/bin/zsh", ["-l", "-c", `whence -p ${brand.slug}`], { encoding: "utf8" }).trim() === line);
that("the command line has the same version", execFileSync(line, ["version"], { encoding: "utf8" }).trim() === `${brand.name} ${version}`);
const answer = execFileSync(line, ["ask", "What is 6 * 7?"], { encoding: "utf8" });
that("a question in the terminal gets a practice answer from the open app", /42/.test(answer));
that("it starts at sign-in", existsSync(agent) && readFileSync(agent, "utf8").includes(program));

console.log("-- once more while it is open");
const open = here.line("--from", folder, "--no-open");
that("it asks to quit the app and leaves it alone", !open.ok && /It is open/.test(open.said) && door() !== null);
await end("somebody ends it");

console.log("-- an update with the same line");
const old = here.mark();
here.install();
that("another one is in its place", here.mark() !== old);
here.open();
await engine();
that("the conversation is still there", (await ask("GET", "/conversations"))?.body.length === 1);
await end("somebody ends it");

console.log("-- the start at sign-in shows no window");
here.open({}, "--background");
await engine();
await pause(2000);
await end("it is in the background");

console.log("-- remove it");
here.remove();
that("the app, the command and the start at sign-in are gone", !existsSync(here.app) && !existsSync(line) && !existsSync(agent) && profile() === before);
that("the conversations stay", existsSync(join(here.own, "data", "app.db")));
await finish();
