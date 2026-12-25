// Runs inside a page, in a world of its own: the scripts of the page can neither see nor change it.
// It writes the page down as text, gives a number to everything that can be used, and finds these things again.
(first) => {
  const numbers = new WeakMap();
  const things = new Map();
  /** How far out the words were found that tell a thing from others with the same name. */
  const beside = new Map();
  let next = first;

  const tidy = (t) => String(t ?? "").replace(/[\s\u200b\ufeff]+/g, " ").trim();
  const cut = (t, most) => {
    const all = [...tidy(String(t ?? "").slice(0, most * 30))];
    return all.length > most ? all.slice(0, most - 1).join("").trimEnd() + "…" : all.join("");
  };
  // Our own marks are written with these two signs until the end, so that no text of the page can pass for one.
  const [OPEN, SHUT] = ["\ue000", "\ue001"];
  /** Words of the page inside a mark. They must not look like its end and the beginning of another one. */
  const label = (t, most) => cut(t, most).replace(/[\ue000\ue001]/g, "").replace(/"/g, "'").replace(/\[/g, "(").replace(/\]/g, ")");
  const whole = (v) => (typeof v === "string" ? v.toWellFormed() : Array.isArray(v) ? v.map(whole) : v && typeof v === "object" ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, whole(x)])) : v);
  const style = (el) => el.ownerDocument.defaultView.getComputedStyle(el);
  // A field called "parentNode" hides this from everybody who asks its form directly.
  const above = Object.getOwnPropertyDescriptor(Node.prototype, "parentNode").get;
  const parent = (node) => node.assignedSlot ?? above.call(node) ?? node.host ?? null;
  const within = (node, outer) => {
    for (let n = node, i = 0; n && i < 1_000; n = parent(n), i++) if (n === outer) return true;
    return false;
  };
  /** The page inside a frame, if it is of this site. */
  function framed(el) {
    if (el?.localName !== "iframe" && el?.localName !== "frame") return null;
    try {
      return el.contentDocument;
    } catch {
      return null;
    }
  }

  // What something is ---------------------------------------------------------------------------

  const TYPED = new Set(["text", "search", "email", "url", "tel", "password", "number", "date", "time", "datetime-local", "month", "week", "color"]);
  const BY_ROLE = {
    // Without the words that every object knows: a page may write role="constructor".
    __proto__: null,
    button: "button", switch: "button", link: "link", checkbox: "box", menuitemcheckbox: "box", radio: "radio", menuitemradio: "radio",
    tab: "tab", menuitem: "item", option: "item", treeitem: "item", slider: "slider", combobox: "list",
  };
  const role = (el) => BY_ROLE[(el.getAttribute?.("role") ?? "").trim().toLowerCase().split(/\s+/)[0]];

  /** `sure`: without guessing by the looks. */
  function kind(el, sure = false) {
    const tag = el.localName;
    if (tag === "input") {
      const type = el.type;
      if (TYPED.has(type)) return "field";
      return { checkbox: "box", radio: "radio", range: "slider", file: "file", hidden: null }[type] ?? (type === "hidden" ? null : "button");
    }
    if (tag === "textarea") return "field";
    if (tag === "select") return "choice";
    if (tag === "a" && el.hasAttribute("href")) return "link";
    if (el.isContentEditable && !el.parentElement?.isContentEditable) return "field";
    const said = role(el);
    if (tag === "button") return said ?? "button";
    if (tag === "summary") return "part";
    if (said) return said;
    if (tag === "label" || tag === "option" || tag === "body" || tag === "html") return null;
    if (el.hasAttribute("onclick")) return "part";
    // Many pages listen for clicks on plain boxes. The hand of the mouse gives them away.
    if (!sure && el.parentElement && style(el).cursor === "pointer" && style(el.parentElement).cursor !== "pointer") return "part";
    return null;
  }

  /** Whether something in it does something of its own when it is pressed. */
  function holds(el) {
    for (const c of el.querySelectorAll("a[href], button, input, select, textarea, summary, [role], [onclick], [contenteditable]")) if (kind(c, true) && c.getClientRects().length) return true;
    return false;
  }

  /** Its words without those of the fields in it. `alone`: also without those of other things that can be used. */
  function words(el, alone = false, most = 4_000) {
    let out = "";
    (function add(node) {
      if (out.length > most) return;
      if (node.nodeType === 3) out += node.data.slice(0, most);
      if (node.nodeType !== 1) return;
      if (["script", "style", "noscript", "template", "select", "textarea", "input"].includes(node.localName)) return;
      if (node !== el) {
        if (alone && kind(node, true)) return;
        const s = style(node);
        if (s.display === "none" || s.visibility === "hidden") return;
        if (!s.display.startsWith("inline")) out += " ";
      }
      if (node.localName === "img") out += ` ${node.alt} `;
      for (const child of node.shadowRoot?.childNodes ?? node.childNodes) add(child);
      if (node.localName === "br") out += " ";
    })(el);
    return tidy(out);
  }

  function name(el, k) {
    const root = el.getRootNode();
    const by = (el.getAttribute("aria-labelledby") ?? "").split(/\s+/).filter(Boolean);
    const named = tidy(by.map((id) => root.getElementById?.(id)?.textContent ?? "").join(" "));
    if (named) return named;
    const own = tidy(el.getAttribute("aria-label"));
    if (own) return own;
    const labels = tidy([...(el.labels ?? [])].map((l) => words(l)).join(" "));
    if (labels) return labels;
    if (el.localName === "input" && k === "button") return tidy(el.value || el.alt || { submit: "Submit", reset: "Reset" }[el.type]);
    if (["field", "choice", "slider", "box", "radio", "file"].includes(k) && el.localName !== "label") {
      const said = tidy(el.placeholder || el.getAttribute("aria-placeholder") || el.title || el.name || el.id);
      if (said || el.isContentEditable || k !== "box") return said;
    }
    const inside = words(el, true) || words(el);
    if (inside) return inside;
    const sign = el.querySelector("[aria-label], [title], svg title");
    return tidy(el.title || sign?.getAttribute("aria-label") || sign?.getAttribute("title") || sign?.textContent || "");
  }

  // Not every site uses the field for passwords. What it is called gives it away, in the languages that are used most.
  const SECRET = new RegExp(
    [
      "passwor[dt]|passwd|pass ?(code|phrase|key)|kennwort|contrase|mots? de passe|motdepasse|senha|wachtwoord|parola|has[lł]o|heslo|salasana|jelsz|[sş]ifre|kata ?(laluan|sandi)|m[aậ]t kh[aẩ]u|парол|密码|密碼|暗証|パスワード|비밀번호|암호|รหัสผ่าน|كلمة",
      "card ?(number|num|no\\b)|cc ?(number|num|no\\b)|(credit|debit|kredit) ?(card|karte|kort)|karten ?nummer|num[eé]ro de (la )?carte|n[uú]mero de(l| la)? tarjeta|nom(bor|or) kad|nomor kartu|security ?code|sicherheitscode|pr[uü]fziffer",
      "one ?time|verification ?code|recovery ?(code|key|phrase)|seed ?phrase|(api|secret|private|access) ?key|access ?token",
      "\\b(pwd|pw|pass|pin|cvv2?|cvc2?|csc|otp|totp|2fa|mfa|tan|iban|ssn|secret)\\b",
    ].join("|"),
  );

  /** A field for a password, a code or a card. */
  function secret(el) {
    if (el.type === "password" || /\bcc-|one-time-code|(current|new)-password/.test(el.autocomplete ?? "")) return true;
    if ((style(el).webkitTextSecurity || "none") !== "none") return true;
    const said = [el.name, el.id, el.placeholder, el.title, el.getAttribute("aria-label"), el.getAttribute("aria-placeholder"), el.getAttribute("autocomplete"), name(el, "field")];
    const plain = said.map((t) => cut(t, 200)).join(" ").normalize("NFKC").replace(/([a-z])([A-Z])/g, "$1 $2").replace(/[_\-./:[\]]+/g, " ");
    return SECRET.test(plain.toLowerCase());
  }

  /** Where a link leads. Nothing for one that only starts a script. */
  function leads(el) {
    const link = el.closest?.("a[href], area[href]");
    if (!link) return "";
    const written = link.getAttribute("href").trim();
    if (!written || written === "#" || link.protocol === "javascript:" || !link.protocol) return "";
    return link.href.slice(0, 4_000);
  }

  // What using it can do ------------------------------------------------------------------------

  const names = (el) => Element.prototype.getAttributeNames.call(el);
  /** The page wrote on it that it starts a script or is more than a plain link. */
  const starts = (el) => names(el).some((a) => /^(on(click|change|input)|(data-)?hx-.+|phx-.+|wire:.+|x-on:.+|@.+|v-on:.+|ng-.+|data-(turbo-)?(method|confirm|remote|stream|action|auto-?submit|url))$/i.test(a));

  /** Set in a form that a button of its own sends off. Without one it may be sent or saved at once. */
  function waits(el) {
    const form = el.form;
    if (!form || starts(el) || names(form).some((a) => /^(on(change|input)|(data-)?hx-trigger|phx-change|wire:change|data-auto-?submit)$/i.test(a))) return false;
    return Array.from(form.elements).some((e) => e.type === "submit" || e.type === "image");
  }

  const DOES = /^(log-?(out|off)|sign-?(out|off)|delete|remove|destroy|erase|unsubscribe|unfollow|follow|revoke|cancel|deactivate|disable|activate|enable|approve|accept|confirm|reject|decline|(up|down)?vote|like|buy|buy-?now|purchase|pay|publish|send|add-?to-?(cart|basket|bag|list|wishlist))$/i;
  /** Some sites do things by a mere link, and then its address says so. */
  function does(address) {
    let url;
    try {
      url = new URL(address);
    } catch {
      return true;
    }
    const last = (t) => (t.split("/").filter(Boolean).pop() ?? "").replace(/\.\w+$/, "");
    const asked = [...url.searchParams].filter(([key]) => !/^(q|query|s|search|term|keywords?)$/i.test(key)).flatMap(([key, value]) => [key, last(value)]);
    return [last(url.pathname), ...asked].some((t) => DOES.test(t)) || /\/(cart|basket|bag|wishlist)\/(add|remove|update)(\/|$)/i.test(url.pathname);
  }

  /** True only for what opens a page or fills in a form. Pressing or choosing anything else can send or change something. */
  function safe(el, k) {
    const c = control(el);
    if (k === "field") return !c.hasAttribute("onclick");
    if (["box", "radio", "slider", "choice"].includes(k)) return ["input", "select"].includes(c.localName) && waits(c);
    if (k !== "link" || c.localName !== "a" || starts(c) || ["button", "box", "radio"].includes(role(c))) return false;
    const to = leads(c);
    const written = c.getAttribute("href").trim();
    // A part of this page that is not there: the script behind the link means something else by it.
    if (/^#[^!/]/.test(written)) {
      let part = written.slice(1);
      try {
        part = decodeURIComponent(part);
      } catch {}
      return part === "top" || !!c.ownerDocument.getElementById(part) || c.ownerDocument.getElementsByName(part).length > 0;
    }
    return !!to && !does(to);
  }

  /** What stands around it, from the inside to the outside: the row, the card, the part of the page. */
  function around(el) {
    const out = [];
    for (let box = parent(el), i = 0; box && i < 15 && out.length < 4; box = parent(box), i++) {
      const said = box.nodeType === 1 ? label(words(box, true, 200), 60) : "";
      if (said && said !== out.at(-1)) out.push(said);
    }
    return out;
  }

  function number(el) {
    let n = numbers.get(el);
    if (!n) {
      n = next++;
      numbers.set(el, n);
      things.set(n, new WeakRef(el));
    }
    return n;
  }

  /** The control behind a label, or the thing itself. */
  const control = (el) => (el.localName === "label" ? (el.control ?? el) : el);

  function describe(el, k) {
    const c = control(el);
    const about = [];
    const says = (a) => c.getAttribute?.(a);
    if (k === "field") {
      const value = "value" in c ? c.value : c.innerText;
      if (secret(c)) about.push(value ? "filled" : "empty");
      else if (value) about.push(`"${label(value, 200)}"`);
      else about.push("empty");
    } else if (k === "choice") {
      const all = [...c.options];
      const chosen = all.filter((o) => o.selected).map((o) => `"${label(o.label, 60)}"`);
      const others = all.filter((o) => !o.selected && !o.disabled).map((o) => `"${label(o.label, 40)}"`);
      about.push(chosen.join(" and ") || "nothing chosen");
      if (others.length) about.push(`or ${others.slice(0, 12).join(", ")}${others.length > 12 ? ` and ${others.length - 12} more` : ""}`);
    } else if (k === "box" || k === "radio") {
      about.push((c.checked ?? says("aria-checked") === "true") ? "on" : "off");
    } else if (k === "slider") {
      about.push(label(c.value ?? says("aria-valuenow") ?? "", 40));
    } else if (says("aria-pressed") || says("aria-checked")) {
      about.push((says("aria-pressed") ?? says("aria-checked")) === "true" ? "on" : "off");
    }
    if (says("aria-expanded")) about.push(says("aria-expanded") === "true" ? "open" : "closed");
    if (k === "part" && c.localName === "summary") about.push(c.parentElement?.open ? "open" : "closed");
    if (says("aria-selected") === "true" || (says("aria-current") ?? "false") !== "false") about.push("current");
    if (c.required && !c.value) about.push("required");
    if (says("aria-invalid") === "true") about.push("not accepted");
    if (c.disabled || says("aria-disabled") === "true" || c.matches?.(":disabled")) about.push("disabled");
    return about.join(", ");
  }

  // The page as text ---------------------------------------------------------------------------

  const NOTHING = new Set(["script", "style", "noscript", "template", "head", "meta", "link", "title", "datalist", "object", "embed", "param", "source", "track"]);

  function look() {
    const front = [];
    const back = [];
    const found = [];
    const here = location.hostname.replace(/^www\./, "");
    let to = back;
    let line = "";
    let lead = "";
    let raw = false;
    let nodes = 0;
    let size = 0;

    const flush = () => {
      let text = raw ? line.trimEnd() : line.replace(/[ \t\r\n\f]+/g, " ").replace(/\ue001 ([.,;:!?)])/g, "\ue001$1").trim();
      // What the page itself writes like one of our marks. Then ours get their real brackets.
      text = text.replace(/\[(?=\s*\d+\s+[a-z])/gi, "(").replaceAll(OPEN, "[").replaceAll(SHUT, "]");
      line = "";
      if (!text.trim() || size > 600_000) return;
      to.push(lead + text);
      size += text.length;
      lead = "";
    };
    const say = (text) => {
      if (line.length < 40_000) line += text;
    };
    /** Text of the page. */
    const quote = (text) => say(text.slice(0, 40_000).replace(/[\ue000\ue001]/g, ""));
    const mark = (el, k, inner) => {
      const n = number(el);
      const all = name(el, k);
      const short = label(all, 80);
      const address = leads(control(el));
      const about = describe(el, k);
      const other = address && new URL(address).hostname.replace(/^www\./, "") !== here ? address : "";
      found.push({ n, kind: k, name: short, to: address, secret: k === "field" && secret(control(el)), safe: safe(el, k) });
      // A long link, such as a whole card, is only marked. Its words follow as they stand on the page. So do those of one
      // with other things in it, because they have numbers of their own.
      const long = inner || (["link", "part", "button", "item", "tab"].includes(k) && all.length > 80);
      say(` ${OPEN}${n} ${k}${short && !long ? ` "${short}"` : ""}${about ? `: ${about}` : ""}${other ? ` → ${cut(other, 300)}` : ""}${SHUT} `);
      return long;
    };

    function children(el, hush) {
      const root = el.shadowRoot;
      if (el.localName === "slot") {
        const given = el.assignedNodes({ flatten: true });
        for (const c of given.length ? given : el.childNodes) walk(c, hush);
        return;
      }
      for (const c of (root ?? el).childNodes) walk(c, hush);
    }

    function walk(node, hush) {
      if (++nodes > 80_000) return;
      if (node.nodeType === 3) {
        if (hush || !node.data.trim()) {
          if (!hush && !raw && line) say(" ");
          else if (raw) quote(node.data);
          return;
        }
        const s = style(node.parentElement ?? node.getRootNode().host);
        if (s.visibility !== "visible") return;
        if (s.whiteSpace.startsWith("pre") || s.whiteSpaceCollapse?.startsWith("preserve")) {
          if (!raw) {
            flush();
            raw = true;
          }
          const parts = node.data.slice(0, 700_000).split("\n");
          quote(parts[0]);
          for (const p of parts.slice(1)) {
            flush();
            quote(p);
          }
          return;
        }
        if (raw) {
          flush();
          raw = false;
        }
        quote(node.data);
        return;
      }
      if (node.nodeType !== 1 || NOTHING.has(node.localName)) return;
      const tag = node.localName;
      const s = style(node);
      if (s.display === "none") return;
      if (node.getAttribute("aria-hidden") === "true" || node.inert) return;
      if (s.overflow !== "visible" && (node.offsetWidth === 0 || node.offsetHeight === 0) && s.display !== "contents") return;
      const seen = s.visibility === "visible";
      const inline = s.display.startsWith("inline") || s.display === "contents";
      const dialog = (tag === "dialog" && node.open) || /^(alert)?dialog$/.test(node.getAttribute("role") ?? "") || node.getAttribute("aria-modal") === "true";
      const before = to;
      if (dialog && seen) {
        flush();
        to = front;
        to.push(`--- in front of the page${name(node, "") ? `: ${label(name(node, ""), 80)}` : ""} ---`);
      } else if (!inline || tag === "br") {
        if (s.display === "table-cell") {
          if (line.trim()) say(" | ");
        } else {
          flush();
          if (raw && !s.whiteSpace.startsWith("pre")) raw = false;
        }
      }
      if (/^h[1-6]$/.test(tag)) lead = "#".repeat(+tag[1]) + " ";
      else if (tag === "li" || s.display === "list-item") lead = "- ";

      let deeper = true;
      let quiet = hush;
      if (seen) {
        if (tag === "label" && node.control) {
          // The field carries these words already. Where the field itself is hidden, the label is what can be clicked.
          const c = node.control;
          const drawn = c.getClientRects().length > 0 && style(c).visibility === "visible";
          if (!drawn && kind(c)) {
            mark(node, kind(c), false);
            deeper = false;
          } else quiet = true;
        } else {
          const k = kind(node);
          const inner = !!k && !["field", "choice"].includes(k) && holds(node);
          // With other things in it, it only gets a number if it also has words of its own.
          if (k && (!inner || (["link", "button", "item", "tab"].includes(k) && words(node, true)))) {
            deeper = mark(node, k, inner);
            if (deeper) quiet = false;
          }
        }
        if (tag === "img" && tidy(node.alt)) say(` [picture: ${label(node.alt, 200)}] `);
        else if (tag === "svg") {
          const title = tidy(node.getAttribute("aria-label") || node.querySelector("title")?.textContent);
          if (title && deeper) say(` [picture: ${label(title, 100)}] `);
          deeper = false;
        } else if (tag === "canvas" && node.width * node.height > 10_000) say(" [drawing] ");
        else if (tag === "video" || tag === "audio") {
          say(` [${tag}] `);
          deeper = false;
        } else if (tag === "iframe" || tag === "frame") {
          deeper = false;
          const inside = framed(node)?.body;
          if (inside) {
            flush();
            walk(inside, false);
            flush();
          } else if (node.offsetWidth > 60 && node.offsetHeight > 40) {
            let from = "";
            try {
              from = new URL(node.src).host;
            } catch {}
            say(` [frame${from ? ` of ${from}` : ""}: cannot be read here] `);
          }
        }
      }
      if (tag === "details" && !node.open) {
        const head = [...node.children].find((c) => c.localName === "summary");
        if (head) walk(head, hush);
        deeper = false;
      }
      if (deeper) children(node, quiet);
      if (dialog && seen) {
        flush();
        to.push("--- behind it ---");
        to = before;
      } else if (!inline && s.display !== "table-cell") {
        flush();
        if (/^h[1-6]$/.test(tag) || tag === "li") lead = "";
      }
    }

    if (document.body) walk(document.body, false);
    flush();
    apart(found);
    const status = performance.getEntriesByType("navigation")[0]?.responseStatus ?? 0;
    const focus = numbers.get(active()) ?? 0;
    return whole({ url: location.href, title: cut(document.title, 300), status, lines: [...front, ...back], things: found, next, focus });
  }

  /** Ten buttons may all be called "Delete". What stands beside each of them says which one it is. */
  function apart(found) {
    const groups = new Map();
    for (const f of found) {
      const key = `${f.kind} ${f.name}`;
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key).push(f);
    }
    let room = 400;
    for (const same of groups.values()) {
      if (same.length < 2 && same[0].name) continue;
      for (const f of same) f.twin = true;
      room -= same.length;
      if (room < 0) continue;
      const all = same.map((f) => around(thing(f.n)));
      const differ = (i) => new Set(all.map((a) => a[i] ?? "")).size === same.length;
      const level = [0, 1, 2, 3].find(differ) ?? 0;
      same.forEach((f, i) => {
        f.near = all[i][level] ?? "";
        beside.set(f.n, level);
      });
    }
  }

  // Using it -----------------------------------------------------------------------------------

  function thing(n) {
    const el = things.get(n)?.deref();
    return el?.isConnected ? el : null;
  }
  const gone = { error: "gone" };

  /** What lies on top at this point of the outermost window, through the frames of this site. */
  function top(x, y) {
    for (let doc = document, i = 0; i < 20; i++) {
      let el = doc.elementFromPoint(x, y);
      for (let inner = el?.shadowRoot?.elementFromPoint(x, y); inner && inner !== el; inner = el.shadowRoot?.elementFromPoint(x, y)) el = inner;
      const inside = framed(el);
      if (!inside) return el;
      const f = edge(el);
      x = (x - f.left) / f.across - f.x;
      y = (y - f.top) / f.down - f.y;
      doc = inside;
    }
    return null;
  }

  /** Where the page inside a frame begins, and how much larger or smaller it is drawn. */
  function edge(frame) {
    const r = frame.getBoundingClientRect();
    const s = style(frame);
    return {
      left: r.left, top: r.top, across: r.width / (frame.offsetWidth || r.width) || 1, down: r.height / (frame.offsetHeight || r.height) || 1,
      x: frame.clientLeft + parseFloat(s.paddingLeft), y: frame.clientTop + parseFloat(s.paddingTop),
    };
  }

  /** A point of the frame it is in, as the outermost window sees it. */
  function outside(el, x, y) {
    for (let w = el.ownerDocument.defaultView; w.frameElement; w = w.parent) {
      const f = edge(w.frameElement);
      x = f.left + (x + f.x) * f.across;
      y = f.top + (y + f.y) * f.down;
    }
    return { x, y };
  }

  /** Whether a press on `over` is one on `el`. Nothing that does something of its own may come first. */
  function its(el, over) {
    for (let at = over, i = 0; at && i < 1_000; at = parent(at), i++) {
      if (at === el || (at.localName === "label" && at.control === el) || (el.localName === "label" && el.control === at)) return true;
      if (at.nodeType === 1 && kind(at, true)) return false;
    }
    return false;
  }

  function covered(over) {
    const outer = over?.closest?.("dialog, [role=dialog], [role=alertdialog], [aria-modal=true], [aria-label], [id], section, div") ?? over;
    return whole({ error: "covered", by: outer ? cut(name(outer, "") || words(outer) || outer.id || outer.localName, 120) : "" });
  }

  /** What it is right now, for a comparison with what the user has seen. */
  function now(n) {
    const el = thing(n);
    if (!el) return gone;
    const k = kind(control(el)) ?? "part";
    const near = beside.has(n) ? (around(el)[beside.get(n)] ?? "") : "";
    return whole({ kind: k, name: label(name(el, k), 80), secret: k === "field" && secret(control(el)), safe: safe(el, k), near });
  }

  /** Where to press it, as the outermost window sees it. */
  function place(n) {
    const el = thing(n);
    if (!el) return gone;
    if (control(el).matches?.(":disabled")) return { error: "locked" };
    el.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
    const boxes = [...el.getClientRects()].filter((r) => r.width >= 1 && r.height >= 1).slice(0, 4);
    if (!boxes.length) return { error: "hidden" };
    let first;
    // The middle, and if something else lies there, other places of it.
    for (const box of boxes) {
      for (const [a, b] of [[0.5, 0.5], [0.25, 0.5], [0.75, 0.5], [0.5, 0.25], [0.5, 0.75], [0.1, 0.5], [0.9, 0.5], [0.1, 0.1], [0.9, 0.1], [0.1, 0.9], [0.9, 0.9], [0.5, 0.05], [0.5, 0.95]]) {
        const at = outside(el, box.left + box.width * a, box.top + box.height * b);
        const over = top(at.x, at.y);
        if (its(el, over)) return whole({ ...at, wrong: wrong(el) });
        first ??= over;
      }
    }
    return covered(first);
  }

  /** With the mouse on it: whether a press would still be one on this thing, and what it is now. */
  function under(n, x, y) {
    const el = thing(n);
    if (!el) return gone;
    const over = top(x, y);
    // In a frame that is turned or bent our own sums are wrong. The browser knows better what the mouse is on. (In a page
    // without a doctype, ":hover" alone never fits.)
    const sure = el.ownerDocument === document || [el, el.control, ...(el.labels ?? [])].some((e) => e?.matches?.(":scope:hover"));
    return its(el, over) && sure ? now(n) : covered(over);
  }

  /** A form that is not filled in as the page wants it says so in a bubble, which is not part of the page. */
  function wrong(el) {
    const form = el.form;
    if (!form || form.noValidate || el.formNoValidate || !["submit", "image"].includes(el.type)) return "";
    const bad = Array.from(form.elements).find((c) => c.willValidate && !c.validity.valid);
    return bad ? `${kind(bad) ?? "field"} "${label(name(bad, "field"), 80)}": ${cut(bad.validationMessage, 200)}` : "";
  }

  const tell = (el) => {
    for (const type of ["input", "change"]) el.dispatchEvent(new Event(type, { bubbles: true, composed: true }));
  };

  /** What has the keyboard, seen from the outermost page. A frame of another site counts as a whole. */
  function active() {
    let el = document.activeElement;
    for (let i = 0; i < 40; i++) {
      const inner = el?.shadowRoot?.activeElement ?? framed(el)?.activeElement;
      if (!inner) break;
      el = inner;
    }
    return el;
  }

  /** Gives it the keyboard. False if the page passes that on to something else. */
  function hold(el) {
    if (active() !== el) {
      el.scrollIntoView({ block: "center", behavior: "instant" });
      el.focus({ preventScroll: true });
    }
    const has = active();
    return has === el || (within(has, el) && !/^i?frame$/.test(has.localName));
  }

  const TAKES = { __proto__: null, date: "2026-12-31", time: "23:59", "datetime-local": "2026-12-31T23:59", month: "2026-12", week: "2026-W52", color: "#aabbcc", range: "a number", number: "a number" };

  /** Writes into a field, instead of what is there. All in one go: in between, the page could move the keyboard to a frame
   * of another site, and that would get the text. `open`: this was not known as a field for a password. */
  function fill(n, text, open) {
    const el = thing(n) && control(thing(n));
    if (!el) return gone;
    if (el.disabled || el.readOnly) return { error: "locked" };
    const typed = el.localName === "textarea" || (el.localName === "input" && (TYPED.has(el.type) || el.type === "range"));
    if (!typed && !el.isContentEditable) return { error: "kind" };
    const kept = "value" in el ? el.value : el.innerText;
    const given = hold(el);
    if (open && secret(el)) return { error: "secret" };
    if (typed && TAKES[el.type] && el.type !== "number") {
      el.value = text;
      if (text && !el.value) {
        el.value = kept;
        return { error: "form", wants: TAKES[el.type] };
      }
      tell(el);
      return { done: true };
    }
    if (!given) return { error: "keyboard" };
    if (typed) el.select();
    else el.ownerDocument.getSelection().selectAllChildren(el);
    if (!el.isConnected || !hold(el)) return { error: "keyboard" };
    if (text || kept) el.ownerDocument.execCommand(text ? "insertText" : "delete", false, text);
    if (text && el.type === "number" && !el.value) return { error: "form", wants: TAKES.number };
    return { done: true };
  }

  function choose(n, wanted) {
    const el = thing(n) && control(thing(n));
    if (!el) return gone;
    if (el.localName !== "select") return { error: "kind" };
    if (el.matches(":disabled")) return { error: "locked" };
    const all = [...el.options];
    const want = tidy(wanted).toLowerCase();
    const same = (f) => all.filter((o) => !o.disabled && f(tidy(o.label).toLowerCase(), o.value.toLowerCase()));
    const exact = same((text, value) => text === want || value === want);
    // The words as they were shown, with other signs for quotes and brackets.
    const near = exact.length ? exact : same((text) => want && (text.includes(want) || label(text, 60) === want));
    if (near.length !== 1 && !exact.length) {
      const list = (near.length ? near : all).slice(0, 40).map((o) => `"${label(o.label, 60)}"`);
      return whole({ error: near.length ? "several" : "none", list: list.join(", ") });
    }
    if (!el.multiple) for (const o of all) o.selected = false;
    near[0].selected = true;
    el.focus();
    tell(el);
    return { done: true };
  }

  function focus(n) {
    const el = thing(n) && control(thing(n));
    if (!el) return gone;
    return hold(el) ? { done: true } : { error: "keyboard" };
  }

  /** What a key would reach now. Nothing in particular: neither a kind nor a frame. */
  function focused() {
    const el = active();
    if (!el || el === document.body || el === document.documentElement) return {};
    const k = kind(el, true);
    return whole({ kind: k, name: k ? label(name(el, k), 80) : "", frame: /^i?frame$/.test(el.localName) });
  }

  function scroll(where, n) {
    if (n) {
      const el = thing(n);
      if (!el) return gone;
      el.scrollIntoView({ block: "center", behavior: "instant" });
      return { done: true };
    }
    // Some pages scroll a box inside and never the page itself.
    const page = document.scrollingElement;
    const can = (el) => el.scrollHeight > el.clientHeight + 40;
    const box = page && can(page) ? page : ([...document.querySelectorAll("*")].filter((el) => can(el) && /auto|scroll/.test(style(el).overflowY)).sort((a, b) => b.clientHeight * b.clientWidth - a.clientHeight * a.clientWidth)[0] ?? page);
    if (!box) return { done: true };
    const step = box.clientHeight * 0.9;
    const goal = { __proto__: null, up: box.scrollTop - step, down: box.scrollTop + step, top: 0, bottom: box.scrollHeight }[where];
    box.scrollTo({ top: goal, behavior: "instant" });
    return { done: true, end: box.scrollTop + box.clientHeight >= box.scrollHeight - 2 };
  }

  const has = (text) => tidy(document.body?.innerText).toLowerCase().includes(tidy(text).toLowerCase());

  /** Waits until the page has stood still for a moment, but not longer than `most`. */
  const quiet = (still, most) =>
    new Promise((done) => {
      let timer = setTimeout(end, still);
      const last = setTimeout(end, most);
      const watch = new MutationObserver(() => {
        clearTimeout(timer);
        timer = setTimeout(end, still);
      });
      function end() {
        clearTimeout(timer);
        clearTimeout(last);
        watch.disconnect();
        done(true);
      }
      watch.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
    });

  // For the user, who sees the page as a picture ------------------------------------------------

  /** The mouse pointer that a browser shows here. */
  function hand(x, y) {
    const el = top(x, y);
    if (!el) return "default";
    const said = style(el).cursor;
    if (said !== "auto") return /url\(/.test(said) ? (said.split(",").pop().trim() || "default") : said;
    if (leads(el) || el.closest?.("a[href]")) return "pointer";
    if (el.isContentEditable || el.localName === "textarea" || (el.localName === "input" && TYPED.has(el.type) && el.type !== "color")) return "text";
    if (el.ownerDocument !== document || style(el).userSelect === "none") return "default";
    // Over the letters themselves it is the one for marking words.
    const at = document.caretRangeFromPoint(x, y)?.startContainer;
    if (at?.nodeType !== 3) return "default";
    const letters = document.createRange();
    letters.selectNodeContents(at);
    return [...letters.getClientRects()].some((r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) ? "text" : "default";
  }

  /** Where it is, as the outermost window sees it. */
  function edges(el) {
    const r = el.getBoundingClientRect();
    const [a, b] = [outside(el, r.left, r.top), outside(el, r.right, r.bottom)];
    return { x: a.x, y: a.y, width: b.x - a.x, height: b.y - a.y };
  }

  let opened = null;
  /** A list that opens at this point, or without one the list that has the keyboard. The browser draws its entries outside
   * of the page, where no picture shows them. */
  function list(x, y) {
    const el = x === undefined ? active() : top(x, y)?.closest?.("select");
    if (el?.localName !== "select" || el.multiple || el.size > 1 || el.matches(":disabled")) return null;
    // These draw their entries in the page.
    if (style(el).appearance === "base-select") return null;
    opened = new WeakRef(el);
    el.focus({ preventScroll: true });
    const entry = (o) => ({ text: cut(o.label, 200), off: o.disabled || o.parentElement.disabled === true, group: o.parentElement.localName === "optgroup" ? cut(o.parentElement.label, 100) : "" });
    return whole({ ...edges(el), chosen: el.selectedIndex, entries: [...el.options].slice(0, 2_000).map(entry) });
  }
  function pick(entry) {
    const el = opened?.deref();
    if (!el?.isConnected || !el.options[entry] || el.selectedIndex === entry) return false;
    el.selectedIndex = entry;
    tell(el);
    return true;
  }

  /** What is marked, for the clipboard. `take`: it is cut out, where that is possible. */
  function marked(take) {
    const el = active();
    const field = el?.localName === "textarea" || el?.localName === "input";
    if (field && el.type === "password") return "";
    // Some fields do not tell, such as those for numbers.
    const said = field ? (el.selectionStart === null ? "" : el.value.slice(el.selectionStart, el.selectionEnd)) : String((el?.ownerDocument ?? document).getSelection());
    if (take && said) (el?.ownerDocument ?? document).execCommand("delete");
    return whole(said.slice(0, 2_000_000));
  }

  /** What a person would call it. */
  function called(el) {
    const k = kind(control(el), true);
    if (k) return { choice: "list", part: "part", radio: "option", box: "box" }[k] ?? k;
    const tag = el.localName;
    if (/^h[1-6]$/.test(tag)) return "heading";
    if (["img", "picture", "svg", "canvas"].includes(tag)) return "picture";
    if (["video", "audio", "table", "form"].includes(tag)) return tag;
    if (tag === "nav") return "menu";
    if (tag === "iframe") return "frame";
    const own = [...el.childNodes].some((n) => n.nodeType === 3 && n.data.trim());
    return own ? "text" : "area";
  }

  /** The way to it through the page, as it is written in a style sheet. */
  function trail(el) {
    const out = [];
    for (let n = el, i = 0; n?.nodeType === 1 && i < 7; n = n.parentElement, i++) {
      const tag = n.localName;
      if (tag === "html" || (tag === "body" && i)) break;
      if (n.id) {
        out.unshift(`${tag}#${CSS.escape(n.id)}`);
        break;
      }
      const classes = [...n.classList].slice(0, 3).map((c) => `.${CSS.escape(c)}`).join("");
      const same = [...(n.parentElement?.children ?? [])].filter((c) => c.localName === tag);
      out.unshift(tag + classes + (same.length > 1 ? `:nth-of-type(${same.indexOf(n) + 1})` : ""));
    }
    return out.join(" > ");
  }

  /** How it is written, without scripts, without long pictures in the text, and without what stands in the fields. */
  function written(el, most) {
    // In a document that shows nothing, so that a copy of it starts nothing.
    const copy = document.implementation.createHTMLDocument("").importNode(el, el.querySelectorAll("*").length < 2_000);
    for (const n of [copy, ...copy.querySelectorAll("*")]) {
      if (NOTHING.has(n.localName)) n.textContent = "";
      for (const a of names(n)) {
        const value = Element.prototype.getAttribute.call(n, a) ?? "";
        if (a === "value" && n.localName === "input") n.removeAttribute(a);
        else if (value.length > 300) n.setAttribute(a, `${value.slice(0, 120)}…`);
      }
    }
    return cut(copy.outerHTML, most);
  }

  const LOOKS = ["display", "position", "font-family", "font-size", "font-weight", "line-height", "text-align", "color", "background-color", "background-image", "margin", "padding", "border", "border-radius", "box-shadow", "gap", "opacity"];
  const PLAIN = /^(none|normal|auto|static|block|inline|start|1|0px|0px none .*|rgba\(0, 0, 0, 0\))$/;

  /** What somebody points at. `all`: with everything that helps to find it in the files. */
  function at(x, y, all) {
    let el = top(x, y);
    if (!el || el === el.ownerDocument.documentElement) return null;
    while (el.ownerSVGElement) el = el.ownerSVGElement;
    // The words in a button stand for the button.
    for (let up = el, i = 0; up && i < 5; up = parent(up), i++) {
      if (up.nodeType !== 1 || !kind(up, true)) continue;
      if (!holds(up)) el = up;
      break;
    }
    const k = kind(control(el), true);
    const found = { ...edges(el), kind: called(el), name: label(name(el, k ?? "") || (el.localName === "img" ? el.alt : ""), 60) };
    if (!all) return whole(found);
    const s = style(el);
    const looks = {};
    for (const l of LOOKS) if (!PLAIN.test(s.getPropertyValue(l))) looks[l] = cut(s.getPropertyValue(l), 160);
    const words = cut(el.innerText ?? el.textContent, 400);
    return whole({ ...found, tag: el.localName, trail: trail(el), words, looks, html: written(el, 1_800), url: el.ownerDocument.location.href.slice(0, 1_000), title: cut(document.title, 200), page: innerWidth });
  }

  return { look, now, place, under, fill, choose, focus, focused, scroll, has, quiet, hand, list, pick, marked, at };
}
