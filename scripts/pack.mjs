// Makes what people download for this system, the installer for Windows or the app for a Mac: npm run pack, in
// apps/desktop. It ends up in <target>/pack, with its checksum.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";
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
const mac = process.platform === "darwin";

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
mkdirSync(pack, { recursive: true });

const bundles = join(target, "release", "bundle", mac ? "macos" : "nsis");
const build = (more) => {
  rmSync(bundles, { recursive: true, force: true });
  node(["@tauri-apps", "cli", "tauri.js"], "build", "--ci", "--config", JSON.stringify(more), "--", "--locked");
};

/** The installer, with the command line inside. */
function forWindows() {
  // The command line goes along under the product's own name. In a folder of its own, because the app beside it has the
  // same name, and Windows does not tell large letters from small ones.
  run("cargo", ["build", "--release", "--locked", "-p", "cli"]);
  const line = join(pack, `${brand.slug}.exe`);
  copyFileSync(join(target, "release", "cli.exe"), line);
  clean(line);
  build({ bundle: { resources: { [line]: `bin/${brand.slug}.exe` } } });
  clean(join(target, "release", `${brand.name}.exe`));
  const made = readdirSync(bundles).filter((n) => n.endsWith("-setup.exe"));
  if (made.length !== 1) throw new Error(`One installer was expected in ${bundles}, not ${made.length}.`);
  const to = join(pack, `${brand.name}-setup.exe`);
  copyFileSync(join(bundles, made[0]), to);
  return to;
}

/** The app in a zip file. It is the command line as well. */
/** The version of Apple's SDK that a program was built with, as it stands in its load commands (LC_BUILD_VERSION). */
function builtWith(program) {
  const bytes = readFileSync(program);
  for (let n = bytes.readUInt32LE(16), at = 32; n > 0; n--, at += bytes.readUInt32LE(at + 4)) if (bytes.readUInt32LE(at) === 0x32) return bytes.readUInt16LE(at + 18);
  return 0;
}

function forMac() {
  build({});
  const made = join(bundles, `${brand.name}.app`);
  const program = join(made, "Contents", "MacOS", brand.name);
  // WebKit leaves out what is newer than the SDK of a program, such as popovers. Then the window stays empty, on every Mac.
  if (builtWith(program) < 15) throw new Error("This was built with an old SDK by Apple. Get the newest Xcode or its command line tools.");
  clean(program);
  run("/usr/bin/codesign", ["--verify", "--deep", "--strict", made]);
  const to = join(pack, `${brand.name}-mac.zip`);
  // Only the files themselves. What this Mac has noted about them would come along as files of its own.
  run("/usr/bin/ditto", ["-c", "-k", "--keepParent", "--norsrc", "--noextattr", "--noqtn", "--noacl", made, to]);
  return to;
}

// The same name for every version, so that a link to the newest one never breaks. The version stands in its properties.
const to = mac ? forMac() : forWindows();
const sum = createHash("sha256").update(readFileSync(to)).digest("hex");
writeFileSync(`${to}.sha256`, `${sum}  ${basename(to)}\n`);
const { version } = JSON.parse(readFileSync(join(app, "package.json"), "utf8"));
console.log(`\n${to}\nversion ${version}: ${(statSync(to).size / 1e6).toFixed(1)} MB, sha256 ${sum}`);
