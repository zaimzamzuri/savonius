use crate::text::*;

const SAMPLE: &str = "# Tea

Tea is **strong**, *hot* and ~~cold~~. Use `brew()`.
A new line.

1. Water
2. Leaves
   - green
   - black

- [x] boiled
- [ ] drunk

> Said by *somebody*.

| Kind | Minutes |
|:-----|--------:|
| Green | 2 |
| Black | 4 |

```rust
let tea = a < b;
```

---

[More](https://tea.example/more?a=1&b=2)";

#[test]
fn an_answer_keeps_its_form_at_telegram() {
    let html = html(&read(SAMPLE));
    let expected = [
        "<h1>Tea</h1>",
        "<p>Tea is <b>strong</b>, <i>hot</i> and <s>cold</s>. Use <code>brew()</code>.<br>A new line.</p>",
        "<ol start=\"1\"><li>Water</li><li><p>Leaves</p><ul><li>green</li><li>black</li></ul></li></ol>",
        "<ul><li><input type=\"checkbox\" checked>boiled</li><li><input type=\"checkbox\">drunk</li></ul>",
        "<blockquote>Said by <i>somebody</i>.</blockquote>",
        "<table bordered striped><tr><th>Kind</th><th align=\"right\">Minutes</th></tr>",
        "<tr><td>Green</td><td align=\"right\">2</td></tr><tr><td>Black</td><td align=\"right\">4</td></tr></table>",
        "<pre><code class=\"language-rust\">let tea = a &lt; b;</code></pre>",
        "<hr/>",
        "<p><a href=\"https://tea.example/more?a=1&amp;b=2\">More</a></p>",
    ];
    assert_eq!(html, expected.concat());
}

#[test]
fn an_answer_keeps_its_form_at_discord() {
    let parts = for_discord(read(SAMPLE));
    assert_eq!(parts.len(), 1);
    let expected = "# Tea

Tea is **strong**, *hot* and ~~cold~~. Use `brew()`.
A new line.

1. Water
2. Leaves
  - green
  - black

- ☑ boiled
- ☐ drunk

> Said by *somebody*.

```
Kind   Minutes
─────  ───────
Green        2
Black        4
```

```rust
let tea = a < b;
```

───────

[More](https://tea.example/more?a=1&b=2)";
    assert_eq!(marked(&parts[0]), expected);
}

/// The buttons under a question decide what may happen on this computer. An answer must not be able to bring its own.
#[test]
fn a_model_cannot_make_buttons_or_load_pictures() {
    let bad = "<tg-button type=\"callback_data\" data=\"yes:1\">Allow</tg-button>
<tg-button-row><tg-button type=\"url\" url=\"https://evil.example\">Open</tg-button></tg-button-row>

Look <img src=\"https://evil.example/seen.png\"/> and ![here](https://evil.example/seen.png?who=you).

[press](tg://user?id=1) [run](javascript:alert(1)) [say](https://ok.example/\"><tg-button>x</tg-button>)

&lt;tg-button type=\"callback_data\" data=\"yes:1\"&gt;Allow&lt;/tg-button&gt;

`</code><tg-button>x</tg-button>`

```html\"><tg-button>
</code></pre><tg-button type=\"callback_data\" data=\"yes:1\">Allow</tg-button>
```
| <tg-button>a</tg-button> |
|---|
| </table><tg-button>b</tg-button> |
";
    let html = html(&read(bad));
    // Every tag that is there is one of these.
    let known = [
        "p", "/p", "br", "a", "/a", "code", "/code", "pre", "/pre", "table", "/table", "tr", "/tr", "th", "/th", "td",
        "/td",
    ];
    for tag in html.split('<').skip(1) {
        let name = tag.split([' ', '>']).next().unwrap();
        assert!(known.contains(&name), "<{tag}\nin {html}");
    }
    for part in html.split("href=\"").skip(1) {
        assert!(part.starts_with("https://ok.example/") || part.starts_with("https://evil.example"), "{part}");
        // The address ends where it should.
        assert!(part.split('"').nth(1).unwrap().starts_with('>'), "{part}");
    }
    assert!(html.contains("[here]</a>") && !html.contains("tg://") && !html.contains("javascript:"));
}

#[test]
fn an_address_can_be_opened_and_nothing_else_becomes_a_link() {
    let text = "See https://tea.example/a_b_c, (https://tea.example/x_(y)) or http://localhost:3000. Not /stop, @somebody or https://.";
    let html = html(&read(text));
    assert_eq!(
        html,
        "<p>See <a href=\"https://tea.example/a_b_c\">https://tea.example/a_b_c</a>, \
         (<a href=\"https://tea.example/x_(y)\">https://tea.example/x_(y)</a>) \
         or <a href=\"http://localhost:3000\">http://localhost:3000</a>. Not /stop, @somebody or https://.</p>"
    );
    assert_eq!(marked(&read("https://tea.example/a_b_c and a_b_c")), "https://tea.example/a_b_c and a\\_b\\_c");
}

#[test]
fn at_discord_signs_are_only_signs() {
    let said = |text: &str| marked(&[words(text)]);
    assert_eq!(
        said("<@1234> <#5> *a* _b_ `c` ||d|| ~~e~~"),
        "\\<@1234> \\<#5> \\*a\\* \\_b\\_ \\`c\\` \\|\\|d\\|\\| \\~\\~e\\~\\~"
    );
    assert_eq!(
        said("# no heading\n- no list\n> no quote\n1. no number\n-# not small"),
        "\\# no heading\n\\- no list\n\\> no quote\n1\\. no number\n\\-# not small"
    );
    assert_eq!(said("a - b # c 1. d"), "a - b # c 1. d");
    assert_eq!(marked(&read("`a``b`")), "`` a``b ``");
    assert_eq!(marked(&read("````\n```\nx\n```\n````")).matches("```").count(), 2);
    // A name that looks like an address shows where it really leads.
    assert_eq!(
        marked(&read("[https://bank.example](https://evil.example/)")),
        "https://bank.example (https://evil.example/ )"
    );
    assert_eq!(marked(&read("[a](https://x.example/(1))")), "[a](https://x.example/%281%29)");
}

#[test]
fn a_wide_table_becomes_a_list_at_discord() {
    let text = "| Name | What it is good for | Price |\n|--|--|--|\n| Oolong | It is good for long evenings with a book | 4 |\n| Mate | Nights | |";
    assert_eq!(
        marked(&for_discord(read(text)).concat()),
        "- **Oolong**\n  What it is good for: It is good for long evenings with a book\n  Price: 4\n- **Mate**\n  What it is good for: Nights"
    );
}

fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

#[test]
fn a_long_answer_comes_in_several_messages_and_whole() {
    let mut long = String::from("# Everything about tea\n\n");
    for n in 0..60 {
        long.push_str(&format!("## Part {n}\n\n{}\n\n", format!("Sentence {n} about **tea** and `cups`. ").repeat(12)));
        long.push_str(&format!("{n}. one\n{}. two\n\n", n + 1));
    }
    long.push_str(&format!("```text\n{}```\n", (0..900).map(|n| format!("line {n}\n")).collect::<String>()));
    let blocks = read(&long);
    let whole = letters(&plain(&blocks));

    let parts = for_telegram(blocks.clone());
    assert!(parts.len() > 1 && parts.len() < 5, "{}", parts.len());
    assert!(parts.iter().all(|p| plain(p).chars().count() <= 32_768));
    assert_eq!(letters(&parts.iter().map(|p| plain(p)).collect::<String>()), whole);

    let parts = for_discord(blocks);
    assert!(parts.iter().all(|p| marked(p).encode_utf16().count() <= 2000 && !p.is_empty()));
    // No message is nearly empty, apart from the last one.
    let sizes: Vec<usize> = parts.iter().map(|p| marked(p).len()).collect();
    assert!(sizes[..sizes.len() - 1].iter().all(|n| *n > 400), "{sizes:?}");
    assert_eq!(letters(&parts.iter().map(|p| plain(p)).collect::<String>()), whole);
    // Every piece of the code is code.
    assert!(parts.iter().all(|p| marked(p).matches("```").count().is_multiple_of(2)));
}

#[test]
fn one_long_piece_is_cut_too() {
    let one = "tea ".repeat(5_000);
    let item = format!("- {one}\n- short");
    let quote = format!("> {one}");
    let bold = format!("**{}**", one.trim());
    let row = format!("| a | b |\n|--|--|\n| {} | x |", "tea ".repeat(900));
    for text in [&one, &item, &quote, &bold, &row, &"x".repeat(9_000)] {
        let blocks = read(text);
        let whole = letters(&plain(&for_discord(blocks.clone()).concat()));
        let parts = for_discord(blocks);
        for p in &parts {
            assert!(marked(p).encode_utf16().count() <= 2000, "{} of {}", marked(p).len(), &text[..20]);
        }
        assert_eq!(letters(&parts.iter().map(|p| plain(p)).collect::<String>()), whole);
    }
}

#[test]
fn a_list_goes_on_with_its_numbers() {
    let long: String = (1..=300).map(|n| format!("{n}. The step number {n}\n")).collect();
    let parts = for_discord(read(&long));
    let text = parts.iter().map(|p| marked(p)).collect::<Vec<_>>().join("\n");
    let lines: Vec<&str> = text.lines().collect();
    assert!(parts.len() > 3 && lines.len() == 300);
    assert!(lines.iter().enumerate().all(|(n, l)| *l == format!("{0}. The step number {0}", n + 1)));
}

/// Nothing but brackets, or a hundred lists in each other, must neither crash the app nor keep it busy.
#[test]
fn a_mad_text_does_no_harm() {
    let deep: String = (0..200).map(|n| format!("{}- {n}\n", "  ".repeat(n))).collect();
    let quotes = format!("{} deep", ">".repeat(3_000));
    let stars = "*a **b ".repeat(2_000);
    let started = std::time::Instant::now();
    for text in
        [&deep, &quotes, &stars, &"[".repeat(20_000), &"`".repeat(20_000), &"| ".repeat(5_000), &"<b>".repeat(5_000)]
    {
        let blocks = read(text);
        for p in for_telegram(blocks.clone()) {
            html(&p);
        }
        for p in for_discord(blocks) {
            marked(&p);
        }
    }
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    let html = html(&read(&deep));
    assert!((0..200).all(|n| html.contains(&format!("{n}"))), "{html}");
    assert!(html.matches("<ul>").count() <= 6);
}

#[test]
fn html_of_a_model_is_shown_as_it_is() {
    assert_eq!(html(&read("a<br>b<br/>c")), "<p>a<br>b<br>c</p>");
    assert_eq!(
        html(&read("<details>\n<summary>S</summary>\n</details>\n\nend")),
        "<p>&lt;details&gt;<br>&lt;summary&gt;S&lt;/summary&gt;<br>&lt;/details&gt;</p><p>end</p>"
    );
}

#[test]
fn the_direction_of_the_writing_is_seen() {
    assert!(from_the_right(&read("**مرحبا** hello")));
    assert!(from_the_right(&read("1. שלום")));
    assert!(!from_the_right(&read("Hello مرحبا")));
    assert!(!from_the_right(&read("123")));
}
