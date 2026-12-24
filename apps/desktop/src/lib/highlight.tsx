// Colours for code. One small reader for all languages: it knows strings, comments, numbers and words, which is what
// makes code easy to read. It works on half a file as well, while a model is still writing.

import { type ReactNode, memo } from "react";

const WORDS: Record<string, string> = {
  js: "as async await break case catch class const continue debugger default delete do else enum export extends false finally for from function get if implements import in instanceof interface let new null of private protected public readonly return satisfies set static super switch this throw true try type typeof undefined var void while with yield",
  py: "and as assert async await break case class continue def del elif else except False finally for from global if import in is lambda match None nonlocal not or pass raise return self True try while with yield",
  rs: "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while",
  php: "abstract and array as break callable case catch class clone const continue declare default do echo else elseif enum extends false final finally fn for foreach function global if implements include instanceof interface isset list match namespace new null or private protected public readonly require require_once return static switch this throw trait true try unset use var while yield",
  go: "break case chan const continue default defer else fallthrough false for func go goto if import interface map nil package range return select struct switch true type var",
  c: "auto bool break case catch char class const constexpr continue default delete do double else enum explicit extern false final float for friend goto if inline int long namespace new nullptr operator override private protected public return short signed sizeof static struct super switch template this throw true try typedef typename union unsigned using virtual void volatile while string var foreach async await internal sealed record null out ref params import package extends implements throws synchronized boolean byte fun val when object companion data open guard func protocol extension let nil",
  sh: "case do done elif else esac exit export fi for function if in local return set shift then until while",
  sql: "add all alter and as asc begin between by case check column commit constraint create cross default delete desc distinct drop else end exists foreign from full group having if in index inner insert into is join key left like limit not null offset on or order outer primary references returning right rollback select set table then union unique update using values view when where with",
  rb: "alias and begin break case class def defined do else elsif end ensure false for if in module next nil not or redo rescue retry return self super then true undef unless until when while yield",
};
const ALIKE: Record<string, string> = {
  javascript: "js", typescript: "js", ts: "js", jsx: "js", tsx: "js", mjs: "js", vue: "js", svelte: "js", python: "py", rust: "rs", golang: "go",
  cpp: "c", "c++": "c", h: "c", cs: "c", csharp: "c", "c#": "c", java: "c", kotlin: "c", kt: "c", swift: "c", dart: "c", scala: "c",
  bash: "sh", shell: "sh", zsh: "sh", powershell: "sh", ps1: "sh", console: "sh", ruby: "rb", sqlite: "sql", mysql: "sql", postgres: "sql",
  yml: "yaml", patch: "diff", htm: "html", xml: "html", scss: "css", less: "css", jsonc: "json", ini: "toml",
};
const sets = new Map(Object.entries(WORDS).map(([k, v]) => [k, new Set(v.split(" "))]));
const HASH = new Set(["py", "sh", "rb", "yaml", "toml", "php"]);

const plain = /("""[\s\S]*?(?:"""|$)|'''[\s\S]*?(?:'''|$)|"(?:\\.|[^"\\\n])*"?|'(?:\\.|[^'\\\n])*'?|`(?:\\.|[^`\\])*`?)|(\/\*[\s\S]*?(?:\*\/|$)|\/\/[^\n]*|#[^\n]*|--[^\n]*|<!--[\s\S]*?(?:-->|$))|(\b\d[\w.]*\b)|([A-Za-z_$@][\w$-]*)/g;

export function colour(code: string, given: string): ReactNode[] {
  const name = given.toLowerCase();
  const lang = ALIKE[name] ?? name;
  if (lang === "diff") return diff(code);
  const words = sets.get(lang);
  if (!words && !["json", "yaml", "toml", "css", "html"].includes(lang)) return [code];
  const out: ReactNode[] = [];
  let at = 0;
  let key = 0;
  const put = (kind: string, text: string) => out.push(<span key={key++} className={kind}>{text}</span>);
  const read = new RegExp(plain.source, "g");
  for (let m = read.exec(code); m; m = read.exec(code)) {
    const [text, string, comment, num, word] = m;
    const next = code[m.index + text.length];
    let kind = "";
    if (string) {
      // In JSON and YAML the name of a field is not a value.
      kind = lang === "json" && /^\s*:/.test(code.slice(m.index + text.length, m.index + text.length + 8)) ? "f" : "s";
      if (text[0] === "'" && /\w/.test(code[m.index - 1] ?? "") && lang !== "rs") {
        // An apostrophe in a text is not the start of a string.
        read.lastIndex = m.index + 1;
        continue;
      }
      if (lang === "rs" && text[0] === "'" && !/^'(?:\\[^']+|[^'\\])'$/.test(text)) {
        // The name of a lifetime, and not the start of a string either.
        const name = /^'\w*/.exec(text)![0];
        if (m.index > at) out.push(code.slice(at, m.index));
        put("n", name);
        at = read.lastIndex = m.index + name.length;
        continue;
      }
    } else if (comment) {
      const hash = text[0] === "#";
      const dashes = text.startsWith("--");
      if (text.startsWith("//") && (code[m.index - 1] === ":" || ["py", "sh", "yaml", "toml", "html", "css"].includes(lang))) kind = "";
      else if (hash ? HASH.has(lang) : dashes ? lang === "sql" : true) kind = "c";
      if (!kind) {
        // Not a comment here: the sign itself is passed over and the rest is read as usual.
        read.lastIndex = m.index + (hash ? 1 : 2);
        continue;
      }
    } else if (num) kind = "n";
    else if (word) {
      if (words?.has(lang === "sql" ? word.toLowerCase() : word)) kind = "k";
      else if (next === "(") kind = "f";
      else if (lang === "html" && /[</]/.test(code[m.index - 1] ?? "")) kind = "k";
      else if ((lang === "css" || lang === "yaml") && next === ":") kind = "f";
      else if (lang === "toml" && /^\s*=/.test(code.slice(m.index + text.length, m.index + text.length + 8))) kind = "f";
    }
    if (!kind || m.index < at) continue;
    if (m.index > at) out.push(code.slice(at, m.index));
    put(kind, text);
    at = m.index + text.length;
  }
  out.push(code.slice(at));
  return out;
}

export function diff(code: string): ReactNode[] {
  return code.split("\n").map((line, i, all) => {
    const kind = /^(\+\+\+|---|@@|diff |index )/.test(line) ? "hunk" : line[0] === "+" ? "add" : line[0] === "-" ? "del" : "";
    return (
      <span key={i} className={kind ? `${kind} -mx-3.5 block px-3.5` : "block"}>
        {line || " "}
        {i < all.length - 1 && "\n"}
      </span>
    );
  });
}

export const Code = memo(function Code({ text, lang = "", className = "" }: { text: string; lang?: string; className?: string }) {
  // Colouring a very long text would hold up the window, and nobody reads it for its colours.
  return <pre className={`code overflow-x-auto ${className}`}>{text.length > 120_000 ? text : colour(text, lang)}</pre>;
});
