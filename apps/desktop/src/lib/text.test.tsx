import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { colour } from "./highlight";
import { Markdown } from "./markdown";

const shown = (text: string) => renderToStaticMarkup(<Markdown text={text} />);
const painted = (code: string, lang: string) => renderToStaticMarkup(<>{colour(code, lang)}</>);

test("nothing a model writes becomes a part of the page", () => {
  for (const bad of ["<script>alert(1)</script>", "Hi <img src=x onerror=alert(1)> there", "<iframe src=https://example.com></iframe>", "<style>*{display:none}</style>", "text <b onclick=x>b</b>"]) {
    const html = shown(bad);
    expect(html, bad).not.toMatch(/<(script|img|iframe|style|b)[ >]/i);
    expect(html, bad).toContain("&lt;");
  }
});

test("links lead only to the web, and a picture is a link that nobody loads", () => {
  expect(shown("[a](https://example.com/x)")).toContain('href="https://example.com/x"');
  for (const bad of ["javascript:alert(1)", "JavaScript:alert(1)", "data:text/html,x", "file:///C:/x", "vbscript:x", "ms-settings:x"]) expect(shown(`[a](${bad})`), bad).not.toContain("href");
  const picture = shown("![a cat](https://example.com/cat.png)");
  expect(picture).not.toContain("<img");
  expect(picture).toContain("[a cat]");
});

test("signs are shown as they were meant", () => {
  expect(shown("Tom &amp; Jerry, 1 &lt; 2")).toContain("Tom &amp; Jerry, 1 &lt; 2");
  expect(shown("`&amp;`")).toContain("<code>&amp;amp;</code>");
  expect(shown("- [x] done\n- [ ] open")).toMatch(/checked=""[\s\S]*aria-label="open"/);
  expect(shown("| a | b |\n|--|--:|\n| 1 | 2 |")).toMatch(/text-align:right[\s\S]*<td/);
});

test("half an answer looks like half an answer", () => {
  expect(shown("Look:\n```py\nprint('he")).toContain("print");
  expect(shown("Look:\n```")).toContain("Look:");
  expect(shown("**bold and not clo")).toContain("**bold and not clo");
});

test("a sign that begins a comment elsewhere does not swallow the line", () => {
  expect(painted("i--; return x", "js")).toContain('<span class="k">return</span>');
  expect(painted("select 1 -- one", "sql")).toContain('<span class="c">-- one</span>');
  expect(painted("this.#count = 5", "js")).toContain('<span class="n">5</span>');
  expect(painted("x = 1 # five", "py")).toContain('<span class="c"># five</span>');
  expect(painted("<p>Don't</p>", "html").match(/class="k"/g)).toHaveLength(2);
  expect(painted("fn a<'b>(x: &'b str) -> char { 'c' }", "rs")).toBe(
    '<span class="k">fn</span> a&lt;<span class="n">&#x27;b</span>&gt;(x: &amp;<span class="n">&#x27;b</span> str) -&gt; char { <span class="s">&#x27;c&#x27;</span> }',
  );
  expect(painted('{"a": "b"}', "json")).toBe('{<span class="f">&quot;a&quot;</span>: <span class="s">&quot;b&quot;</span>}');
});

test("every sign of the code is still there", () => {
  const code = `const a = "x"; let c: &'a str = 'c'; // y\nlet b = \`\${a}--#\`; /* z`;
  for (const lang of ["js", "py", "rs", "php", "sql", "sh", "css", "html", "json", "yaml", "toml", "whatever", "diff"]) {
    const plain = painted(code, lang).replace(/<[^>]+>/g, "").replaceAll("&quot;", '"').replaceAll("&#x27;", "'").replaceAll("&lt;", "<").replaceAll("&gt;", ">").replaceAll("&amp;", "&");
    expect(plain, lang).toBe(code);
  }
});
