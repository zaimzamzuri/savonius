// The product's name stands in config/brand.json. This writes it into the three files that cannot read it from there.
// After changing the name: node scripts/brand.mjs. A test compares them.
import { readFileSync, writeFileSync } from "node:fs";

const at = (path) => new URL(`../${path}`, import.meta.url);
const brand = JSON.parse(readFileSync(at("config/brand.json"), "utf8"));
const file = at("apps/desktop/src-tauri/tauri.conf.json");
const conf = JSON.parse(readFileSync(file, "utf8"));
conf.productName = conf.mainBinaryName = brand.name;
conf.identifier = brand.identifier;
conf.bundle.shortDescription = brand.about;
conf.bundle.homepage = brand.website;
writeFileSync(file, `${JSON.stringify(conf, null, 2)}\n`);

// The one line for each system runs alone, without the rest of the project.
const repo = brand.source.replace("https://github.com/", "");
const change = (path, ...pairs) =>
  writeFileSync(at(path), pairs.reduce((text, [old, now]) => text.replace(old, now), readFileSync(at(path), "utf8")));
change(
  "scripts/install.ps1",
  [/^# .* for Windows, in one line/, `# ${brand.name} for Windows, in one line`],
  [/^#   irm \S+ \| iex$/m, `#   irm ${brand.website}win | iex`],
  [/^( {2}\$name = )'[^']*'/m, `$1'${brand.name}'`],
  [/^( {2}\$repo = )'[^']*'/m, `$1'${repo}'`],
);
change(
  "scripts/install.sh",
  [/^# .* for Mac, in one line/m, `# ${brand.name} for Mac, in one line`],
  [/^#   curl -fsSL \S+ \| sh$/m, `#   curl -fsSL ${brand.website}mac | sh`],
  [/^name='[^']*'/m, `name='${brand.name}'`],
  [/^id='[^']*'/m, `id='${brand.identifier}'`],
  [/^repo='[^']*'/m, `repo='${repo}'`],
);
console.log(`${brand.name}, ${brand.identifier}`);
