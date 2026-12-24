// Makes the installer for this system: npm run pack, in apps/desktop. It ends up in <target>/pack, with its checksum.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const app = join(root, "apps", "desktop");
const run = (what, args, cwd = root) => {
  console.log(`\n> ${what} ${args.join(" ")}`);
  execFileSync(what, args, { cwd, stdio: "inherit" });
};
const node = (path, ...args) => run(process.execPath, [join(app, "node_modules", ...path), ...args], app);

const brand = JSON.parse(readFileSync(join(root, "config", "brand.json"), "utf8"));
const target = JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps", "--locked"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 })).target_directory;
const pack = join(target, "pack");
const end = process.platform === "win32" ? ".exe" : "";

// Libraries carry the folder they were built in for their error messages, and with it the name of whoever built them.
// The last flag that fits counts.
const flags = process.env.CARGO_ENCODED_RUSTFLAGS?.split("\x1f") ?? process.env.RUSTFLAGS?.split(" ") ?? [];
const folders = [[homedir(), "~"], [target, "target"], [process.env.CARGO_HOME ?? join(homedir(), ".cargo"), "cargo"], [root.replace(/[\\/]$/, ""), "."]];
process.env.CARGO_ENCODED_RUSTFLAGS = [...flags.filter(Boolean), ...folders.map(([from, to]) => `--remap-path-prefix=${from}=${to}`)].join("\x1f");
const clean = (path) => {
  const bytes = readFileSync(path);
  const home = homedir().replace(/^[a-z]:/i, "");
  for (const kind of ["utf8", "utf16le"]) {
    if (bytes.includes(Buffer.from(home, kind))) throw new Error(`${path} still names the folder ${homedir()}. It must not be given to anyone.`);
  }
};

// The window first: the program carries its files.
node(["typescript", "bin", "tsc"], "--noEmit");
node(["vite", "bin", "vite.js"], "build");

// The command line goes along under the product's own name. In a folder of its own, because the app beside it has the
// same name, and Windows does not tell large letters from small ones.
run("cargo", ["build", "--release", "--locked", "-p", "cli"]);
mkdirSync(pack, { recursive: true });
const line = join(pack, brand.slug + end);
copyFileSync(join(target, "release", `cli${end}`), line);
clean(line);

const more = { bundle: { resources: { [line]: `bin/${brand.slug}${end}` } } };
const setups = join(target, "release", "bundle", "nsis");
rmSync(setups, { recursive: true, force: true });
node(["@tauri-apps", "cli", "tauri.js"], "build", "--ci", "--config", JSON.stringify(more), "--", "--locked");

clean(join(target, "release", brand.name + end));

// The same name for every version, so that a link to the newest one never breaks. The version stands in its properties.
const made = readdirSync(setups).filter((n) => n.endsWith("-setup.exe"));
if (made.length !== 1) throw new Error(`One installer was expected in ${setups}, not ${made.length}.`);
const name = `${brand.name}-setup.exe`;
const to = join(pack, name);
copyFileSync(join(setups, made[0]), to);
const sum = createHash("sha256").update(readFileSync(to)).digest("hex");
writeFileSync(`${to}.sha256`, `${sum}  ${name}\n`);
console.log(`\n${to}\n${made[0]}: ${(statSync(to).size / 1e6).toFixed(1)} MB, sha256 ${sum}`);
