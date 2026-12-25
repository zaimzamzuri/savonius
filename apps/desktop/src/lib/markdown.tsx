// Shows the Markdown that models write. It is turned into elements, never into HTML, so nothing in an answer can run,
// load something from outside or pretend to be part of the app.

import { type Token, type Tokens, lexer } from "marked";
import { type ReactNode, memo, useMemo } from "react";
import { CopyButton, cx } from "../ui";
import { far, post } from "./api";
import { Code } from "./highlight";

/** Opens a web page outside of the app, in the user's own browser. */
export function Outside({ href, children, className }: { href: string; children: ReactNode; className?: string }) {
  const web = /^https?:\/\//i.test(href);
  if (!web) return <span className={className}>{children}</span>;
  return (
    <a
      href={href}
      target="_blank"
      rel="noreferrer noopener"
      data-tip={href}
      className={className}
      onClick={(e) => {
        // On another device it opens there, as every link does.
        if (far) return;
        e.preventDefault();
        // In the desktop app there is no other tab, so the engine asks Windows to open the page.
        post("/system/open", { what: "url", url: href }).catch(() => open(href, "_blank", "noreferrer,noopener"));
      }}
    >
      {children}
    </a>
  );
}

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'", "#x27": "'", nbsp: " " };
const plain = (text: string) => text.replace(/&(amp|lt|gt|quot|#39|#x27|nbsp);/g, (_, e: string) => ENTITIES[e] ?? _);

function inline(tokens: Token[] | undefined): ReactNode[] {
  return (tokens ?? []).map((token, i) => {
    const t = token as Tokens.Generic;
    switch (t.type) {
      case "strong":
        return <strong key={i}>{inline(t.tokens)}</strong>;
      case "em":
        return <em key={i}>{inline(t.tokens)}</em>;
      case "del":
        return <del key={i}>{inline(t.tokens)}</del>;
      case "codespan":
        return <code key={i}>{t.text}</code>;
      case "br":
        return <br key={i} />;
      case "link":
        return (
          <Outside key={i} href={t.href}>
            {inline(t.tokens)}
          </Outside>
        );
      case "image":
        // Loading it would tell a stranger that the answer was read.
        return (
          <Outside key={i} href={t.href}>
            [{t.text || "picture"}]
          </Outside>
        );
      case "text":
      case "escape":
        return t.tokens ? <span key={i}>{inline(t.tokens)}</span> : plain(t.text);
      default:
        return t.raw;
    }
  });
}

export function CodeBlock({ text, lang }: { text: string; lang: string }) {
  return (
    <div className="block overflow-hidden rounded-xl border border-line bg-sunken">
      <div className="flex h-8 items-center justify-between pr-1 pl-3.5 text-[0.78rem] text-faint">
        <span>{lang || "text"}</span>
        <CopyButton text={text} label="Copy the code" />
      </div>
      <Code text={text} lang={lang} className="px-3.5 pb-3 text-[0.87em]" />
    </div>
  );
}

function List({ list }: { list: Tokens.List }) {
  const items = list.items.map((item, i) => (
    <li key={i} className={item.task ? "task" : undefined}>
      {item.task && <input type="checkbox" checked={item.checked ?? false} readOnly className="mr-2 align-middle" aria-label={item.checked ? "done" : "open"} />}
      {item.tokens.map((t, k) => (t.type === "text" ? <span key={k}>{inline((t as Tokens.Text).tokens ?? [t])}</span> : <Block key={k} token={t} />))}
    </li>
  ));
  return list.ordered ? <ol start={Number(list.start) || 1}>{items}</ol> : <ul>{items}</ul>;
}

function Block({ token }: { token: Token }): ReactNode {
  const t = token as Tokens.Generic;
  switch (t.type) {
    case "space":
    case "def":
      return null;
    case "heading": {
      const Tag = `h${t.depth}` as "h1";
      return <Tag>{inline(t.tokens)}</Tag>;
    }
    case "code":
      return <CodeBlock text={t.text} lang={(t.lang ?? "").split(/[\s{]/)[0]} />;
    case "blockquote":
      return (
        <blockquote>
          {(t.tokens ?? []).map((x, i) => (
            <Block key={i} token={x} />
          ))}
        </blockquote>
      );
    case "list":
      return <List list={t as Tokens.List} />;
    case "hr":
      return <hr />;
    case "table": {
      const table = t as Tokens.Table;
      const align = (i: number) => ({ textAlign: table.align[i] ?? undefined }) as const;
      return (
        <div className="block grid-table">
          <table>
            <thead>
              <tr>
                {table.header.map((c, i) => (
                  <th key={i} style={align(i)}>
                    {inline(c.tokens)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {table.rows.map((row, r) => (
                <tr key={r}>
                  {row.map((c, i) => (
                    <td key={i} style={align(i)}>
                      {inline(c.tokens)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    }
    case "text":
      return <p>{inline(t.tokens ?? [t])}</p>;
    case "paragraph":
      return <p>{inline(t.tokens)}</p>;
    default:
      return <p className="whitespace-pre-wrap">{t.raw}</p>;
  }
}

/** While an answer grows only its last part is drawn again. */
const Piece = memo(
  function Piece({ token }: { token: Token }) {
    return <Block token={token} />;
  },
  (a, b) => a.token.raw === b.token.raw && a.token.type === b.token.type,
);

export function Markdown({ text, live, className }: { text: string; live?: boolean; className?: string }) {
  const tokens = useMemo(() => lexer(text, { gfm: true, breaks: true }), [text]);
  return (
    <div className={cx("prose", live && "writing", className)}>
      {tokens.map((t, i) => (
        <Piece key={i} token={t} />
      ))}
    </div>
  );
}
