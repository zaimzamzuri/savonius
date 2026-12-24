// The product's name stands in config/brand.json. This writes it into the two files that cannot read it from there.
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

// The one line runs alone, without the rest of the project.
const line = at("scripts/install.ps1");
const repo = brand.source.replace("https://github.com/", "");
const script = readFileSync(line, "utf8")
  .replace(/^# .* for Windows, in one line/, `# ${brand.name} for Windows, in one line`)
  .replace(/^#   irm \S+ \| iex$/m, `#   irm ${brand.website}win | iex`)
  .replace(/^( {2}\$name = )'[^']*'/m, `$1'${brand.name}'`)
  .replace(/^( {2}\$repo = )'[^']*'/m, `$1'${repo}'`);
writeFileSync(line, script);
console.log(`${brand.name}, ${brand.identifier}`);
