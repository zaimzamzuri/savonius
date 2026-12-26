// Writes the note by which the app finds out about a new version: its number, what changed, and the installers with
// their sums. It is signed after that, and only then does the app believe it.
//
//   node scripts/update-note.mjs FOLDER               for the installers in this folder, as FOLDER/update.json
//   node scripts/update-note.mjs FOLDER --as 9.9.9    for a try: under another number, with the files right beside it, and
//                                                     only for the systems whose installer is there
//   node scripts/update-note.mjs FOLDER --check       whether its signature fits the key the app knows
import { createHash, createPublicKey, verify } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const at = (path) => new URL(`../${path}`, import.meta.url);
const brand = JSON.parse(readFileSync(at("config/brand.json"), "utf8"));
const [folder, how, as] = process.argv.slice(2);
if (!folder) throw new Error("Say in which folder the installers are.");
const file = join(folder, "update.json");

if (how === "--check") {
  // Tauri's signer wraps keys and signatures in base64 once more. Inside, both are written as minisign does it.
  const unwrapped = (text) => {
    const inner = Buffer.from(text, "base64").toString("utf8");
    return (inner.startsWith("untrusted comment") ? inner : text).trim().split(/\r?\n/);
  };
  const bytes = (line) => Buffer.from(line, "base64");
  const key = bytes(unwrapped(brand.update_key).at(-1));
  const [, one, comment, whole] = unwrapped(readFileSync(`${file}.sig`, "utf8"));
  const signature = bytes(one);
  // Ed25519 in the wrapping that Node reads.
  const der = Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), key.subarray(10)]);
  const pub = createPublicKey({ key: der, format: "der", type: "spki" });
  const sum = createHash("blake2b512").update(readFileSync(file)).digest();
  const said = Buffer.from(comment.replace("trusted comment: ", ""));
  const fits =
    signature.subarray(0, 2).toString() === "ED" &&
    signature.subarray(2, 10).equals(key.subarray(2, 10)) &&
    verify(null, sum, pub, signature.subarray(10)) &&
    verify(null, Buffer.concat([signature.subarray(10), said]), pub, bytes(whole));
  if (!fits) throw new Error("The signature does not fit the key in config/brand.json. No app would take this version.");
  console.log("The signature fits the key of the app.");
  process.exit();
}

const version = as ?? JSON.parse(readFileSync(at("apps/desktop/package.json"), "utf8")).version;
const written = readFileSync(at("CHANGELOG.md"), "utf8").replaceAll("\r", "").split(/^## /m).slice(1);
const changes = written.flatMap((part) => {
  const [head, ...rest] = part.split("\n");
  const found = head.match(/^(\d+\.\d+\.\d+), (\d{4}-\d\d-\d\d)$/);
  return found ? [{ version: found[1], date: found[2], text: rest.join("\n").trim() }] : [];
});
if (as) changes.unshift({ version, date: new Date().toISOString().slice(0, 10), text: "- Only a try." });
if (changes[0]?.version !== version) throw new Error(`CHANGELOG.md does not begin with ${version} and a date.`);

const all = [
  ["windows-x86_64", `${brand.name}-setup.exe`],
  ["macos-aarch64", `${brand.name}-mac.zip`],
];
const there = all.filter(([, name]) => existsSync(join(folder, name)));
// A system that is forgotten here would never hear of the new version.
if (!there.length || (!as && there.length < all.length)) throw new Error(`Not every installer is in ${folder}.`);
const files = there.map(([system, name]) => {
  const bytes = readFileSync(join(folder, name));
  // Seen from "releases/latest/download", where this note is found.
  const path = as ? name : `../../download/v${version}/${name}`;
  return { system, path, size: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") };
});
writeFileSync(file, `${JSON.stringify({ app: brand.identifier, version, changes: changes.slice(0, 12), files }, null, 2)}\n`);
console.log(`${file}: version ${version} for ${files.map((f) => f.system).join(" and ")}, the changes of ${Math.min(changes.length, 12)} version(s)`);
