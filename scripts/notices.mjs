// Collects the licence texts of everybody whose work ends up in the program, for Settings > About.
//
//   node scripts/notices.mjs            writes apps/desktop/public/licences.txt
//   node scripts/notices.mjs --check    says whether that file is up to date (GitHub runs this)
//
// Run it after a change to Cargo.lock or package-lock.json. The packages have to be there: cargo fetch, npm ci.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const app = join(root, "apps", "desktop");
const out = join(app, "public", "licences.txt");
const read = (path) => readFileSync(path, "utf8").replace(/^\uFEFF/, "").replaceAll("\r\n", "\n").split("\n").map((l) => l.trimEnd()).join("\n").trim();
const brand = JSON.parse(readFileSync(join(root, "config", "brand.json"), "utf8"));

/** The files in a package that carry its terms. Where one of several licences may be chosen, MIT is enough. */
function terms(folder, licence) {
  const files = readdirSync(folder, { withFileTypes: true })
    .filter((f) => /^(licen[sc]e|copying|copyright|notice|unlicense)/i.test(f.name) && !/\.(rs|js|json|html)$/i.test(f.name))
    .flatMap((f) => (f.isDirectory() ? readdirSync(join(folder, f.name)).map((inner) => join(f.name, inner)) : [f.name]))
    .sort();
  const mit = /\bAND\b/.test(licence) || !/\bMIT\b/.test(licence) ? [] : files.filter((f) => /mit/i.test(f));
  return (mit.length ? mit.slice(0, 1) : files).map((f) => join(folder, f)).filter((f) => !/^\S*$/.test(read(f))).map(read);
}

const parts = new Map();
const add = (part) => parts.set(`${part.name} ${part.version}`, { texts: [], ...part });

// Rust: what the two programs are linked with, for both ways to build on Windows, and on a Mac.
const cargo = (...args) => execFileSync("cargo", [...args, "--locked"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "ignore"] });
// Where a package lies is only in "metadata". But that also names parts which nothing uses, because some package could use them with other features.
// The tree is asked for all systems at once: for one alone it also depends on the computer that asks, because macros run there.
const tree = cargo("tree", "--target", "all", "-p", "cli", "-p", "desktop", "--edges", "normal", "--prefix", "none", "--format", "{p}");
const used = new Set([...tree.matchAll(/^(\S+) v(\S+)/gm)].map(([, name, version]) => `${name} ${version}`));
for (const target of ["x86_64-pc-windows-msvc", "x86_64-pc-windows-gnu", "aarch64-apple-darwin"]) {
  const { packages } = JSON.parse(cargo("metadata", "--format-version", "1", "--filter-platform", target));
  for (const p of packages.filter((p) => p.source && used.has(`${p.name} ${p.version}`))) {
    const licence = (p.license ?? "see its text").replaceAll("/", " OR ").replace(/\s+/g, " ");
    add({ name: p.name, version: p.version, licence, address: `https://crates.io/crates/${p.name}/${p.version}`, authors: p.authors, texts: terms(dirname(p.manifest_path), licence) });
  }
}

// The window: what package.json asks for, and the two tools that leave some of their own code in it.
const lock = JSON.parse(readFileSync(join(app, "package-lock.json"), "utf8")).packages;
for (const [path, p] of Object.entries(lock)) {
  const name = path.split("node_modules/").at(-1);
  if (!path || name.startsWith("@types/") || (p.dev && !["tailwindcss", "vite"].includes(name))) continue;
  add({ name, version: p.version, licence: p.license, address: `https://www.npmjs.com/package/${name}/v/${p.version}`, authors: [], texts: terms(join(app, path), p.license) });
}

// Parts that stand in no list.
const more = (name, version, licence, address, file) => add({ name, version, licence, address, authors: [], texts: file ? [read(join(root, "scripts", "licences", file))] : [] });
more("Rust standard library", "", "MIT OR Apache-2.0", "https://github.com/rust-lang/rust", "rust.txt");
more("SQLite", "", "public domain", "https://sqlite.org/copyright.html");
more("Microsoft WebView2 loader", "", "BSD-3-Clause", "https://www.nuget.org/packages/Microsoft.Web.WebView2", "webview2-loader.txt");
more("MinGW-w64 runtime (only in builds with the GNU tools)", "", "several free licences", "https://www.mingw-w64.org", "mingw-w64-runtime.txt");

const MIT = read(join(root, "scripts", "licences", "rust.txt")).split("\n").slice(2).join("\n");
const label = (p) => `${p.name} ${p.version}`.trim();
const list = [...parts.values()].sort((a, b) => label(a).localeCompare(label(b), "en"));
const texts = new Map();
for (const p of list) {
  if (!p.texts.length && /\bMIT\b/.test(p.licence)) p.texts = [`Copyright (c) ${p.authors.length ? p.authors.join(", ") : `the authors of ${p.name}`}\n\n${MIT}`];
  for (const text of p.texts) {
    const key = text.replace(/\s+/g, " ").toLowerCase();
    if (!texts.has(key)) texts.set(key, { text, used: [] });
    texts.get(key).used.push(label(p));
  }
}
const silent = list.filter((p) => !p.texts.length && p.licence !== "public domain");
const line = "-".repeat(78);
const wrap = (names) => names.join(", ").replace(/(.{1,74})(?:\s|$)/g, "  $1\n").trimEnd();
const result = `The work of other people in ${brand.name}

${brand.name} is free software under the GNU Affero General Public License, version 3.
Its source code: ${brand.source}

It is built from the ${list.length} parts below. Each one stays under its own licence, and all
of them are used unchanged. The address of each part leads to its source.

${list.map((p) => `${label(p)}\n    ${p.licence}\n    ${p.address}`).join("\n")}
${silent.length ? `\nThese carry no text of their own. Their licence is named above:\n${wrap(silent.map(label))}\n` : ""}
${[...texts.values()].map((t) => `${line}\n${wrap(t.used)}\n${line}\n\n${t.text}\n`).join("\n")}`;

if (process.argv.includes("--check")) {
  if (!existsSync(out) || read(out) !== result.trim()) {
    console.error("apps/desktop/public/licences.txt is out of date. Run: node scripts/notices.mjs");
    process.exit(1);
  }
  console.log(`${list.length} parts, up to date`);
} else {
  writeFileSync(out, `${result.trim()}\n`);
  console.log(`${list.length} parts, ${texts.size} texts, ${Math.round(result.length / 1024)} KB${silent.length ? `, without a text: ${silent.map(label).join(", ")}` : ""}`);
}
