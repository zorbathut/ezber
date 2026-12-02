//! Card rendering. Template-language expectations are Anki's behaviour, as read in its renderer (`rslib/src/template.rs`, `template_filters.rs`, `text.rs`, `notetype/render.rs`, `card_rendering/`, `pylib/anki/template.py`), and each such test names the Anki rule it pins. What the rendered HTML may contain and load is decided by the HTML5 tokenizer, as in a browser.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use html5gum::{DefaultEmitter, Token, Tokenizer};
use shuhari_core::anki_read::AnkiCollection;
use shuhari_core::anki_render::anki_card_render;
use shuhari_core::template::{
    CardPart, CardRendered, CardSide, CardSource, Feature, Field, MediaBase, MediaUrl,
    MediaVersions, NotetypeKind, TEMPLATE_NESTING_MAX, TemplateProblem, Unsupported,
    UnsupportedReason, card_answer_key, card_render, card_render_css, css_prepare,
    html_attribute_allowed, html_element_allowed,
};

const BASE: &str = "shuharimedia://localhost/";

fn base() -> MediaBase {
    MediaBase::new(BASE).unwrap()
}

fn render_full(
    kind: NotetypeKind,
    fields: &[(&str, &str)],
    question: &str,
    answer: &str,
    css: &str,
    ordinal: u16,
) -> Result<CardRendered, Unsupported> {
    let fields: Vec<Field> = fields
        .iter()
        .map(|&(name, value)| Field { name, value })
        .collect();
    card_render(
        &CardSource {
            kind,
            fields: &fields,
            format_question: question,
            format_answer: answer,
            css,
            ordinal,
        },
        &base(),
    )
}

fn render(
    fields: &[(&str, &str)],
    question: &str,
    answer: &str,
) -> Result<CardRendered, Unsupported> {
    render_full(NotetypeKind::Standard, fields, question, answer, "", 0)
}

fn render_css(css: &str) -> Result<CardRendered, Unsupported> {
    render_full(
        NotetypeKind::Standard,
        &[("Front", "x")],
        "{{Front}}",
        "",
        css,
        0,
    )
}

fn question_html(fields: &[(&str, &str)], question: &str) -> String {
    render(fields, question, "")
        .unwrap()
        .question()
        .html()
        .to_string()
}

/// The question HTML of a card whose question is the one field `Front`.
fn front_html(value: &str) -> String {
    question_html(&[("Front", value)], "{{Front}}")
}

fn front_refusal(value: &str) -> Unsupported {
    refusal(&[("Front", value)], "{{Front}}", "")
}

/// Renders `answer` with a non-empty question, so that only the answer is under test.
fn answer_html(fields: &[(&str, &str)], answer: &str) -> String {
    let mut fields = fields.to_vec();
    fields.push(("TestQuestion", "q"));
    render(&fields, "{{TestQuestion}}", answer)
        .unwrap()
        .answer()
        .html()
        .to_string()
}

fn refusal(fields: &[(&str, &str)], question: &str, answer: &str) -> Unsupported {
    render(fields, question, answer).unwrap_err()
}

fn feature(part: CardPart, feature: Feature) -> Unsupported {
    Unsupported {
        part,
        reason: UnsupportedReason::Feature(feature),
    }
}

fn broken(part: CardPart, problem: TemplateProblem) -> Unsupported {
    Unsupported {
        part,
        reason: UnsupportedReason::TemplateBroken(problem),
    }
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn media(name: &str) -> String {
    format!("{BASE}{name}")
}

// Substitution

#[test]
fn substitution_inserts_the_field_html() {
    assert_eq!(
        question_html(&[("Front", "<b>x</b> &amp; y")], "[{{Front}}]"),
        "[<b>x</b> &amp; y]"
    );
}

/// `classify_handle` trims the whole handle and drops leading `{`, so `{{{Front}}}` is `{{Front}}` followed by a literal `}`.
#[test]
fn substitution_trims_the_handle_and_drops_leading_braces() {
    assert_eq!(
        question_html(&[("Front", "x")], "{{ Front }}|{{{Front}}}"),
        "x|x}"
    );
}

/// `parse_inner` splits a replacement on `:` and does not trim the parts.
#[test]
fn substitution_does_not_trim_the_field_name_after_a_filter() {
    assert_eq!(
        refusal(&[("Front", "x")], "{{text: Front}}", ""),
        broken(
            CardPart::Question,
            TemplateProblem::FieldUnknown {
                field: " Front".into()
            }
        )
    );
}

/// The Basic note type's answer, as in Anki's `notetype/render.rs` test `can_render_fully`, re-serialised.
#[test]
fn frontside_renders_the_question_on_the_answer() {
    let card = render(
        &[("Front", "front"), ("Back", "back")],
        "{{Front}}",
        "{{FrontSide}}\n\n<hr id=answer>\n\n{{Back}}",
    )
    .unwrap();
    assert_eq!(card.question().html(), "front");
    assert_eq!(card.answer().html(), "front\n\n<hr id=\"answer\">\n\nback");
}

/// `pylib/anki/template.py` `render`: FrontSide is the question text after AV extraction, so the question's sounds are not answer sounds.
#[test]
fn frontside_carries_the_question_without_its_sounds() {
    let card = render(
        &[("Front", "hi[sound:q.mp3]"), ("Back", "[sound:a.mp3]there")],
        "{{Front}}",
        "{{FrontSide}}|{{Back}}",
    )
    .unwrap();
    assert_eq!(card.question().html(), "hi");
    assert_eq!(card.question().sounds(), strings(&["q.mp3"]));
    assert_eq!(card.answer().html(), "hi|there");
    assert_eq!(card.answer().sounds(), strings(&["a.mp3"]));
}

#[test]
fn frontside_media_is_rewritten_exactly_once() {
    let card = render(
        &[("Front", r#"<img src="x.png">"#)],
        "{{Front}}",
        "{{FrontSide}}",
    )
    .unwrap();
    assert_eq!(
        card.answer().html(),
        format!(r#"<img src="{}">"#, media("x.png"))
    );
}

/// Anki renders `{{FrontSide}}` on the question as an empty string; we refuse it.
#[test]
fn frontside_on_the_question_is_refused() {
    assert_eq!(
        refusal(&[("Front", "x")], "{{Front}}{{FrontSide}}", ""),
        feature(CardPart::Question, Feature::FrontSideOnQuestion)
    );
}

/// `render_into` matches FrontSide before looking at filters and drops them; we refuse rather than ignore them.
#[test]
fn frontside_with_a_filter_is_refused() {
    assert_eq!(
        refusal(&[("Front", "x")], "{{Front}}", "{{text:FrontSide}}"),
        feature(
            CardPart::Answer,
            Feature::FrontSideFiltered {
                filters: strings(&["text"])
            }
        )
    );
}

// Conditionals

#[test]
fn conditionals_follow_field_emptiness() {
    assert_eq!(
        answer_html(
            &[("Full", "x"), ("Empty", "")],
            "{{#Full}}A{{/Full}}{{^Full}}B{{/Full}}{{#Empty}}C{{/Empty}}{{^Empty}}D{{/Empty}}"
        ),
        "AD"
    );
}

#[test]
fn conditionals_nest() {
    assert_eq!(
        answer_html(
            &[("Full", "x"), ("Empty", "")],
            "{{#Full}}1{{#Empty}}2{{/Empty}}{{^Empty}}3{{#Full}}4{{/Full}}{{/Empty}}{{/Full}}"
        ),
        "134"
    );
}

/// `classify_handle` trims after the sigil too.
#[test]
fn conditional_handles_are_trimmed() {
    assert_eq!(
        answer_html(&[("Full", "x")], "{{# Full }}A{{/ Full }}"),
        "A"
    );
}

/// `field_is_empty`: only ASCII whitespace and bare `<br>`/`<div>` open or close tags (one optional space, optional `/`), case-insensitively.
#[test]
fn field_emptiness_matches_ankis_rule() {
    let empty = [
        "",
        " ",
        "\t\r\n\u{b}\u{c}",
        "<br>",
        "<BR>",
        "<br/>",
        "<br />",
        "</br>",
        "<div></div>",
        "<div />",
        "<DiV>",
        " <div> <br> </div>\n",
    ];
    let full = [
        "x",
        "&nbsp;",
        "\u{a0}",
        "\u{2003}",
        "<br  />",
        "<br/ >",
        "<div class=x></div>",
        "<p></p>",
        "<b></b>",
        "<img src=a.png>",
        "<!---->",
    ];
    let probe = "{{#F}}full{{/F}}{{^F}}empty{{/F}}";
    for value in empty {
        assert_eq!(answer_html(&[("F", value)], probe), "empty", "{value:?}");
    }
    for value in full {
        assert_eq!(answer_html(&[("F", value)], probe), "full", "{value:?}");
    }
}

// The empty-question rule (`render_card`, `renders_with_fields`)

#[test]
fn question_referencing_only_empty_fields_is_refused() {
    assert_eq!(
        refusal(&[("Front", " <br> ")], "{{Front}}", ""),
        Unsupported {
            part: CardPart::Question,
            reason: UnsupportedReason::QuestionEmpty
        }
    );
}

/// `template_is_empty` ignores template text: only a non-empty field reference makes a question non-empty.
#[test]
fn question_of_static_text_is_empty() {
    assert_eq!(
        refusal(&[("Front", "x")], "Static text", "").reason,
        UnsupportedReason::QuestionEmpty
    );
}

#[test]
fn question_empty_rule_looks_inside_negated_conditionals() {
    assert_eq!(
        refusal(&[("Front", "")], "{{^Front}}no front{{/Front}}", "").reason,
        UnsupportedReason::QuestionEmpty
    );
    assert_eq!(
        question_html(
            &[("Front", ""), ("Back", "b")],
            "{{^Front}}{{Back}}{{/Front}}"
        ),
        "b"
    );
}

/// Emptiness is judged on the raw field, so a field that `text:` strips to nothing still counts.
#[test]
fn question_empty_rule_ignores_filters() {
    assert_eq!(
        question_html(&[("Front", r#"<img src="a.png">"#)], "{{text:Front}}"),
        ""
    );
}

// Broken templates

#[test]
fn unknown_field_is_refused() {
    assert_eq!(
        refusal(&[("Front", "x")], "{{Nope}}", ""),
        broken(
            CardPart::Question,
            TemplateProblem::FieldUnknown {
                field: "Nope".into()
            }
        )
    );
}

/// `render_into` renders a false conditional's children into a discarded buffer, so errors there still count.
#[test]
fn unknown_field_is_refused_inside_a_false_conditional() {
    let fields = [("Front", "x"), ("Empty", "")];
    assert_eq!(
        refusal(&fields, "{{Front}}{{#Empty}}{{Nope}}{{/Empty}}", ""),
        broken(
            CardPart::Question,
            TemplateProblem::FieldUnknown {
                field: "Nope".into()
            }
        )
    );
    assert_eq!(
        refusal(
            &fields,
            "{{Front}}{{#Empty}}{{^Nope}}{{/Nope}}{{/Empty}}",
            ""
        ),
        broken(
            CardPart::Question,
            TemplateProblem::ConditionalFieldUnknown {
                field: "Nope".into()
            }
        )
    );
}

/// Anki has no `{{!comment}}`: `classify_handle` makes it a replacement of the field `!note`.
#[test]
fn mustache_comment_is_an_unknown_field() {
    assert_eq!(
        refusal(&[("Front", "x")], "{{Front}}{{!note}}", ""),
        broken(
            CardPart::Question,
            TemplateProblem::FieldUnknown {
                field: "!note".into()
            }
        )
    );
    assert_eq!(
        refusal(&[("Front", "x")], "{{Front}}{{}}", ""),
        broken(
            CardPart::Question,
            TemplateProblem::FieldUnknown { field: "".into() }
        )
    );
}

/// Conditionals nested to the limit render; one level more is refused as broken, on either side, before a tree that deep is built: rendering walks it recursively.
#[test]
fn conditionals_nested_beyond_the_limit_are_refused() {
    let nested = |depth: usize| {
        format!(
            "{}{{{{Front}}}}{}",
            "{{#Front}}".repeat(depth),
            "{{/Front}}".repeat(depth)
        )
    };
    let fields = [("Front", "x")];
    assert_eq!(
        question_html(&fields, &nested(TEMPLATE_NESTING_MAX)),
        "x",
        "nested exactly to the limit"
    );
    let problem = TemplateProblem::NestingTooDeep {
        limit: TEMPLATE_NESTING_MAX,
    };
    assert_eq!(
        refusal(&fields, &nested(TEMPLATE_NESTING_MAX + 1), ""),
        broken(CardPart::Question, problem.clone())
    );
    assert_eq!(
        refusal(&fields, "{{Front}}", &nested(TEMPLATE_NESTING_MAX + 1)),
        broken(CardPart::Answer, problem)
    );
    // Far deeper than any stack would take recursively, refused just the same.
    assert!(matches!(
        refusal(&fields, &nested(200_000), "").reason,
        UnsupportedReason::TemplateBroken(TemplateProblem::NestingTooDeep { .. })
    ));
    assert_eq!(
        card_answer_key(&CardSource {
            kind: NotetypeKind::Standard,
            fields: &[Field {
                name: "Front",
                value: "x"
            }],
            format_question: "",
            format_answer: &nested(TEMPLATE_NESTING_MAX + 1),
            css: "",
            ordinal: 0,
        }),
        None,
        "no answer key from a template nested too deep"
    );
}

#[test]
fn unbalanced_conditionals_are_refused() {
    let fields = [("Front", "x"), ("Back", "y")];
    let cases = [
        (
            "{{#Front}}x",
            TemplateProblem::ConditionalNotClosed {
                field: "Front".into(),
            },
        ),
        (
            "{{Front}}{{/Front}}",
            TemplateProblem::ConditionalNotOpen {
                field: "Front".into(),
            },
        ),
        (
            "{{#Front}}{{#Back}}{{/Front}}{{/Back}}",
            TemplateProblem::ConditionalMismatched {
                open: "Back".into(),
                closed: "Front".into(),
            },
        ),
        // A comment hides the closing tag, as in Anki's `parsing` test.
        (
            "{{#Front}}<!--{{/Front}}-->",
            TemplateProblem::ConditionalNotClosed {
                field: "Front".into(),
            },
        ),
    ];
    for (template, problem) in cases {
        assert_eq!(
            refusal(&fields, "{{Front}}", template),
            broken(CardPart::Answer, problem),
            "{template}"
        );
    }
}

/// Anki renders an unclosed `{{` as text; we refuse it.
#[test]
fn unclosed_tag_is_refused() {
    assert_eq!(
        refusal(&[("Front", "x"), ("Back", "y")], "{{Front}} {{Back", ""),
        broken(CardPart::Question, TemplateProblem::TagUnclosed)
    );
}

#[test]
fn duplicate_field_names_are_refused() {
    assert_eq!(
        refusal(&[("Front", "x"), ("Front", "y")], "{{Front}}", ""),
        broken(
            CardPart::Notetype,
            TemplateProblem::FieldNameDuplicate {
                name: "Front".into()
            }
        )
    );
}

// HTML comments and delimiters

/// `next_token` lexes `<!--…-->` as a comment, so nothing inside is substituted (an unknown field there would be refused); comments are then dropped from the output, which displays the same.
#[test]
fn nothing_is_substituted_inside_html_comments() {
    assert_eq!(
        question_html(&[("Front", "x")], "{{Front}}<!-- {{Nope}} {{#X}} -->"),
        "x"
    );
}

/// `tokens`: a template starting (after whitespace) with `{{=<% %>=}}` uses `<% %>`, and `{{` is then plain text.
#[test]
fn alternate_delimiters_are_honoured() {
    assert_eq!(
        question_html(
            &[("Front", "x")],
            "  {{=<% %>=}}<%Front%> {{Front}} <%#Front%>y<%/Front%>"
        ),
        "x {{Front}} y"
    );
}

// Filters

/// `strip_html` then `decode_entities`, which turns a decoded no-break space into a plain space; the result is HTML again.
#[test]
fn text_filter_strips_html_and_decodes_entities() {
    assert_eq!(
        question_html(
            &[("Front", "<b>a</b>&nbsp;&amp;&lt;i&gt;&#x41;&#66;")],
            "{{text:Front}}"
        ),
        "a &amp;<i>AB"
    );
}

/// The `HTML` regex removes comments, `<style>` and `<script>` elements whole, then any `<…>`.
#[test]
fn text_filter_removes_comments_style_and_script_whole() {
    assert_eq!(
        question_html(
            &[(
                "Front",
                "x<style>p{}</style>y<SCRIPT>z</script>w<!-- c -->v"
            )],
            "{{text:Front}}"
        ),
        "xywv"
    );
}

#[test]
fn text_filter_keeps_a_lone_angle_bracket_and_falls_back_to_the_tag_rule() {
    assert_eq!(
        question_html(&[("Front", "a < b")], "{{text:Front}}"),
        "a &lt; b"
    );
    assert_eq!(
        question_html(&[("Front", "<!-- c <b>x")], "{{text:Front}}"),
        "x"
    );
}

/// Anki decodes with `htmlescape::decode_html`, which fails on any unknown or unterminated entity (`&apos;` is not in its HTML 4 table) and then leaves the whole text undecoded: here `&lt;b&gt;` stays text instead of becoming a tag.
#[test]
fn text_filter_decodes_entities_all_or_nothing() {
    assert_eq!(
        question_html(&[("Front", "&lt;b&gt;x")], "{{text:Front}}"),
        "<b>x"
    );
    assert_eq!(
        question_html(&[("Front", "&lt;b&gt;x&apos;")], "{{text:Front}}"),
        "&lt;b&gt;x'"
    );
    assert_eq!(
        question_html(&[("Front", "AT&T &amp;")], "{{text:Front}}"),
        "AT&amp;T &amp;"
    );
}

#[test]
fn text_filter_replaces_no_break_spaces_only_when_decoding_ran() {
    assert_eq!(
        question_html(&[("Front", "a\u{a0}b")], "{{text:Front}}"),
        "a\u{a0}b"
    );
    assert_eq!(
        question_html(&[("Front", "a\u{a0}b&amp;")], "{{text:Front}}"),
        "a b&amp;"
    );
}

/// `apply_filter`: an empty filter name (two colons) leaves the text alone.
#[test]
fn empty_filter_is_the_identity() {
    assert_eq!(
        question_html(&[("Front", "<b>x</b>")], "{{:Front}}"),
        "<b>x</b>"
    );
    assert_eq!(
        question_html(&[("Front", "<b>x</b>")], "{{text::Front}}"),
        "x"
    );
}

#[test]
fn filters_other_than_text_are_refused() {
    let cases: [(&str, &[&str]); 12] = [
        ("{{cloze:Front}}", &["cloze"]),
        ("{{type:Front}}", &["type"]),
        ("{{type:cloze:Front}}", &["type", "cloze"]),
        ("{{hint:Front}}", &["hint"]),
        ("{{furigana:Front}}", &["furigana"]),
        ("{{kanji:Front}}", &["kanji"]),
        ("{{kana:Front}}", &["kana"]),
        ("{{tts en_US:Front}}", &["tts en_US"]),
        ("{{myfilter:Front}}", &["myfilter"]),
        ("{{text:text:Front}}", &["text", "text"]),
        ("{{text:hint:Front}}", &["text", "hint"]),
        ("{{hint:text:Front}}", &["hint", "text"]),
    ];
    for (template, filters) in cases {
        assert_eq!(
            refusal(&[("Front", "x")], template, ""),
            feature(
                CardPart::Question,
                Feature::Filter {
                    field: "Front".into(),
                    filters: strings(filters)
                }
            ),
            "{template}"
        );
    }
}

/// `render_into` passes an empty string to the filters of a field-less replacement such as `{{tts en_US:}}`.
#[test]
fn filter_without_a_field_is_refused() {
    assert_eq!(
        refusal(&[("Front", "x")], "{{Front}}{{tts en_US:}}", ""),
        feature(
            CardPart::Question,
            Feature::FilterWithoutField {
                filters: strings(&["tts en_US"])
            }
        )
    );
}

#[test]
fn cloze_note_types_are_refused() {
    assert_eq!(
        render_full(NotetypeKind::Cloze, &[("Text", "x")], "{{Text}}", "", "", 0).unwrap_err(),
        feature(CardPart::Notetype, Feature::NotetypeCloze)
    );
}

// Special fields (`notetype/render.rs` `add_special_fields`)

#[test]
fn special_fields_are_refused_by_name() {
    for name in [
        "Tags", "Type", "Deck", "Subdeck", "CardFlag", "Card", "CardID",
    ] {
        let expected = feature(
            CardPart::Question,
            Feature::FieldSpecial { name: name.into() },
        );
        assert_eq!(
            refusal(
                &[("Front", "x")],
                &format!("{{{{Front}}}}{{{{{name}}}}}"),
                ""
            ),
            expected,
            "{name}"
        );
        assert_eq!(
            refusal(
                &[("Front", "x")],
                &format!("{{{{Front}}}}{{{{#{name}}}}}x{{{{/{name}}}}}"),
                ""
            ),
            expected,
            "#{name}"
        );
    }
}

/// `add_special_fields` uses `or_insert`, so a note field of the same name wins.
#[test]
fn note_fields_shadow_special_fields() {
    assert_eq!(question_html(&[("Tags", "mine")], "{{Tags}}"), "mine");
}

/// `render_card` adds a field `c<ordinal+1>` holding "1", and `is_cloze_conditional` makes any `c<number>` a valid conditional.
#[test]
fn card_number_fields_are_refused() {
    let fields = [("Front", "x")];
    let number = |name: &str| {
        feature(
            CardPart::Question,
            Feature::FieldCardNumber { name: name.into() },
        )
    };
    assert_eq!(refusal(&fields, "{{Front}}{{c1}}", ""), number("c1"));
    assert_eq!(
        refusal(&fields, "{{Front}}{{#c1}}x{{/c1}}", ""),
        number("c1")
    );
    assert_eq!(
        refusal(&fields, "{{Front}}{{^c9}}x{{/c9}}", ""),
        number("c9")
    );
    assert_eq!(
        refusal(&fields, "{{Front}}{{c2}}", ""),
        broken(
            CardPart::Question,
            TemplateProblem::FieldUnknown { field: "c2".into() }
        )
    );
    assert_eq!(
        render_full(
            NotetypeKind::Standard,
            &fields,
            "{{Front}}{{c2}}",
            "",
            "",
            1
        )
        .unwrap_err(),
        number("c2")
    );
}

// Text Anki or its reviewer would process after rendering

/// `latex.rs` `LATEX`: an opening marker, at least one character, then the matching closing marker, case-insensitively. Anki runs it after sounds became play tags, so a body holding only a sound still counts.
#[test]
fn latex_markers_are_refused() {
    for value in [
        "[latex]x[/latex]",
        "[$]x[/$]",
        "[$$]x[/$$]",
        "a [LaTeX]x[/LATEX] b",
        "[latex][/latex]x[/latex]",
        "[latex][sound:a.mp3][/latex]",
    ] {
        assert_eq!(
            front_refusal(value),
            feature(CardPart::Question, Feature::Latex),
            "{value:?}"
        );
    }
}

#[test]
fn latex_markers_without_a_body_or_a_close_render() {
    for value in ["[latex][/latex]", "[latex]x", "[$][/$]"] {
        assert_eq!(front_html(value), value);
    }
}

/// `ts/reviewer/index.ts` `mathjaxRegex`: `\(…\)` or `\[…\]`, possibly empty.
#[test]
fn mathjax_delimiters_are_refused() {
    for value in [r"\(x\)", r"\[x\]", r"\(\)"] {
        assert_eq!(
            refusal(&[("Front", "x"), ("Back", value)], "{{Front}}", "{{Back}}"),
            feature(CardPart::Answer, Feature::MathJax),
            "{value:?}"
        );
    }
    assert_eq!(front_html(r"a \( alone"), r"a \( alone");
}

/// `qt/aqt/reviewer.py` `typeAnsFilter` rewrites `[[type:…]]` wherever it appears.
#[test]
fn type_answer_markers_are_refused() {
    assert_eq!(
        front_refusal("[[type:F]]"),
        feature(CardPart::Question, Feature::TypeAnswer)
    );
}

#[test]
fn anki_directives_are_refused() {
    for value in ["[anki:tts lang=en_US]hi[/anki:tts]", "[anki:play:q:0]"] {
        assert_eq!(
            front_refusal(value),
            feature(CardPart::Question, Feature::AnkiDirective),
            "{value}"
        );
    }
}

// Sounds (`card_rendering/parser.rs` `sound_node`, `writer.rs` `write_sound`)

#[test]
fn sounds_are_removed_and_listed_in_order() {
    let card = render(
        &[
            ("Front", "a[sound:one.mp3]b"),
            ("Back", "c[sound:two&amp;three.mp3]d[sound:e\u{301}.ogg]"),
        ],
        "{{Front}}{{Back}}[sound:_tick.mp3]",
        "",
    )
    .unwrap();
    assert_eq!(card.question().html(), "abcd");
    assert_eq!(
        card.question().sounds(),
        strings(&["one.mp3", "two&three.mp3", "\u{e9}.ogg", "_tick.mp3"])
    );
}

/// `sound_node` needs at least one character other than `]` before the closing `]`.
#[test]
fn incomplete_sound_tags_stay_text() {
    let card = render(&[("Front", "[sound:]x[sound:y")], "{{Front}}", "").unwrap();
    assert_eq!(card.question().html(), "[sound:]x[sound:y");
    assert!(card.question().sounds().is_empty());
}

#[test]
fn sounds_outside_the_media_folder_are_refused() {
    assert_eq!(
        front_refusal("[sound:http://e.com/a.mp3]"),
        feature(
            CardPart::Question,
            Feature::MediaRemote {
                url: "http://e.com/a.mp3".into()
            }
        )
    );
    for name in ["../a.mp3", "a/b.mp3", r"a\b.mp3", ".."] {
        assert_eq!(
            front_refusal(&format!("[sound:{name}]")),
            feature(
                CardPart::Question,
                Feature::MediaNameInvalid { name: name.into() }
            ),
            "{name}"
        );
    }
}

// Images: what a browser would load, resolved against the media folder

#[test]
fn image_sources_are_rewritten_to_the_media_base() {
    let cases = [
        (r#"<img src="a b.jpg">"#, "a%20b.jpg"),
        ("<IMG SRC=plain.png>", "plain.png"),
        (r#"<img src="caf&eacute;.jpg">"#, "caf%C3%A9.jpg"),
        ("<img src=\"cafe\u{301}.jpg\">", "caf%C3%A9.jpg"),
        (r#"<img src="日本.png">"#, "%E6%97%A5%E6%9C%AC.png"),
        // HTML5 attribute decoding: `&amp;` is `&`, `&co` is no entity, and HTML5 knows `&apos;`.
        (
            r#"<img src="Tom&amp;Jerry&co.png">"#,
            "Tom%26Jerry%26co.png",
        ),
        (r#"<img src="it&apos;s.png">"#, "it%27s.png"),
        // A query or fragment is not part of the file name.
        (r#"<img src="x.png?v=2">"#, "x.png"),
        (r#"<img src="x.png#frag">"#, "x.png"),
        // The path is percent-decoded once, as the media server does; an invalid escape stays.
        (r#"<img src="a%20b.png">"#, "a%20b.png"),
        (r#"<img src="100%.png">"#, "100%25.png"),
        // The URL parser strips surrounding blanks and every tab or newline.
        (r#"<img src = "x.png">"#, "x.png"),
        ("<img src=\" x.png\n\">", "x.png"),
        ("<img src=\"x\n.png\">", "x.png"),
    ];
    for (value, encoded) in cases {
        assert_eq!(
            front_html(value),
            format!(r#"<img src="{}">"#, media(encoded)),
            "{value}"
        );
    }
}

/// Only the `src` attribute is a source; a `data-src` beside it is inert data, and a `src=` inside another attribute's value is text.
#[test]
fn image_source_is_the_src_attribute_alone() {
    let card = render(
        &[("Front", r#"<img data-src="lazy.png" src="real.png">"#)],
        "{{Front}}",
        "",
    )
    .unwrap();
    assert_eq!(
        card.question().html(),
        format!(r#"<img data-src="lazy.png" src="{}">"#, media("real.png"))
    );
    assert_eq!(card.media(), &set(&["real.png"]));
    assert_eq!(
        front_html("<img alt='x src=y' src=z.png>t"),
        format!(r#"<img alt="x src=y" src="{}">t"#, media("z.png"))
    );
    assert_eq!(
        front_html(r#"<img alt="a>b" src="q.png">"#),
        format!(r#"<img alt="a>b" src="{}">"#, media("q.png"))
    );
}

#[test]
fn image_media_names_are_decoded_and_normalised() {
    let card = render(
        &[(
            "Front",
            "<img src=\"caf&eacute;.jpg\"><img src=\"cafe\u{301}.jpg\"><img src=\"a&amp;b.png\">",
        )],
        "{{Front}}",
        "",
    )
    .unwrap();
    assert_eq!(card.media(), &set(&["a&b.png", "caf\u{e9}.jpg"]));
}

#[test]
fn data_urls_are_kept() {
    for value in [
        r#"<img src="data:image/png;base64,AAAA">"#,
        r#"<img src="DATA:image/png;base64,AAAA">"#,
    ] {
        let card = render(&[("Front", value)], "{{Front}}", "").unwrap();
        assert_eq!(card.question().html(), value);
        assert!(card.media().is_empty(), "{value}");
    }
}

#[test]
fn image_sources_outside_the_media_folder_are_refused() {
    let remote = |url: &str| feature(CardPart::Question, Feature::MediaRemote { url: url.into() });
    let scheme = |url: &str| feature(CardPart::Question, Feature::MediaScheme { url: url.into() });
    let invalid = |name: &str| {
        feature(
            CardPart::Question,
            Feature::MediaNameInvalid { name: name.into() },
        )
    };
    let cases = [
        ("http://e.com/a.png", remote("http://e.com/a.png")),
        ("HTTPS://e.com/a.png", remote("HTTPS://e.com/a.png")),
        ("//e.com/a.png", remote("//e.com/a.png")),
        (r"\\e.com\a.png", remote(r"\\e.com\a.png")),
        (
            "shuharimedia://localhost/other.png",
            scheme("shuharimedia://localhost/other.png"),
        ),
        ("file:///etc/passwd", scheme("file:///etc/passwd")),
        ("javascript:alert(1)", scheme("javascript:alert(1)")),
        ("/abs.png", invalid("/abs.png")),
        ("sub/dir.png", invalid("sub/dir.png")),
        (r"a\b.png", invalid(r"a\b.png")),
        ("sub%2Fdir.png", invalid("sub%2Fdir.png")),
        (".", invalid(".")),
        ("..", invalid("..")),
        ("%2e%2e", invalid("%2e%2e")),
        ("", invalid("")),
        ("  ", invalid("")),
        ("#x", invalid("#x")),
        ("?v=1", invalid("?v=1")),
        ("%FF.png", invalid("%FF.png")),
    ];
    for (src, expected) in cases {
        assert_eq!(
            front_refusal(&format!(r#"<img src="{src}">"#)),
            expected,
            "{src:?}"
        );
    }
}

// Elements and attributes: an allowlist

#[test]
fn elements_outside_the_allowlist_are_refused() {
    let cases = [
        ("<script>x</script>", "script"),
        ("<SCRIPT src=x.js></SCRIPT>", "script"),
        ("</script>", "script"),
        ("<noscript>x</noscript>", "noscript"),
        ("<meta http-equiv=refresh content=0>", "meta"),
        ("<base href=x>", "base"),
        ("<link rel=stylesheet href=x.css>", "link"),
        ("<iframe src=x></iframe>", "iframe"),
        ("<frameset>", "frameset"),
        ("<embed src=x>", "embed"),
        ("<object data=x.svg></object>", "object"),
        ("<audio src=x.mp3></audio>", "audio"),
        ("<video poster=p.png></video>", "video"),
        ("<svg><image href=\"x.png\"></image></svg>", "svg"),
        ("<math></math>", "math"),
        ("<form><input name=x></form>", "form"),
        ("<textarea>x</textarea>", "textarea"),
        ("<metadata>x</metadata>", "metadata"),
        ("<body background=x.png>", "body"),
    ];
    for (value, name) in cases {
        assert_eq!(
            front_refusal(value),
            feature(CardPart::Question, Feature::Element { name: name.into() }),
            "{value}"
        );
    }
}

#[test]
fn attributes_outside_the_allowlist_are_refused() {
    let cases = [
        (r#"<img src="a.png" srcset="a2.png 2x">"#, "img", "srcset"),
        (r#"<img alt="a>" srcset="x.png">"#, "img", "srcset"),
        (
            r#"<table background="x.png"></table>"#,
            "table",
            "background",
        ),
        (r#"<b onclick="x()">y</b>"#, "b", "onclick"),
        (r#"<a target="_blank" href="x">y</a>"#, "a", "target"),
        (r#"<span src="x.png">y</span>"#, "span", "src"),
    ];
    for (value, element, name) in cases {
        assert_eq!(
            front_refusal(value),
            feature(
                CardPart::Question,
                Feature::Attribute {
                    element: element.into(),
                    name: name.into()
                }
            ),
            "{value}"
        );
    }
}

#[test]
fn allowed_formatting_is_reserialised() {
    let value = r#"<div class="a" style="color:red"><font color=red face="Arial">x</font><br/><table border=1><tr><td colspan=2>y</td></tr></table><span data-editor-shrink="true">z</span></div>"#;
    assert_eq!(
        front_html(value),
        r#"<div class="a" style="color:red"><font color="red" face="Arial">x</font><br><table border="1"><tr><td colspan="2">y</td></tr></table><span data-editor-shrink="true">z</span></div>"#
    );
}

/// Links cannot be followed usefully from the sandboxed frame, and must not load anything into it, so every link becomes `href="#"` unless it already points within the card.
#[test]
fn links_are_neutralised() {
    assert_eq!(
        front_html(
            r##"<a href="https://e.com/x">x</a><a href="javascript:y()">y</a><a href="#top">z</a>"##
        ),
        r##"<a href="#">x</a><a href="#">y</a><a href="#top">z</a>"##
    );
}

#[test]
fn text_mentioning_markup_words_is_plain_text() {
    for value in [
        "see url(x.png) or @import",
        "a poster=b src=c",
        "&lt;script&gt;",
    ] {
        assert_eq!(front_html(value), value, "{value}");
    }
}

// CSS in card content

#[test]
fn css_in_card_content_has_its_urls_rewritten() {
    let cases = [
        (
            r#"<div style="background:url(x.png)">x</div>"#,
            format!(r#"<div style="background:url({})">x</div>"#, media("x.png")),
        ),
        // The attribute is entity-decoded before it is CSS.
        (
            r#"<div style="background:&#117;rl(x.png)">x</div>"#,
            format!(r#"<div style="background:url({})">x</div>"#, media("x.png")),
        ),
        (
            "<style>.a{background:url('y z.png')}</style>",
            format!(
                "<style>.a{{background:url({})}}</style>",
                media("y%20z.png")
            ),
        ),
        // A comment splits `u/**/rl(` and hides what it holds.
        (
            r#"<div style="background:u/**/rl(x.png);/* url(http://e/) */color:red">x</div>"#,
            r#"<div style="background:u/**/rl(x.png);/* url(http://e/) */color:red">x</div>"#
                .to_string(),
        ),
    ];
    for (value, expected) in cases {
        assert_eq!(front_html(value), expected, "{value}");
    }
}

#[test]
fn css_in_card_content_outside_the_subset_is_refused() {
    let cases = [
        (r#"<div style="u\72l(x.png)">x</div>"#, Feature::CssEscape),
        (
            r#"<div style="background:url(http://e.com/x.png)">x</div>"#,
            Feature::MediaRemote {
                url: "http://e.com/x.png".into(),
            },
        ),
        (r#"<style>@import "x.css";</style>"#, Feature::CssImport),
        (
            r#"<style>.a{background:image-set("x.png" 1x)}</style>"#,
            Feature::CssFunction {
                name: "image-set".into(),
            },
        ),
    ];
    for (value, expected) in cases {
        assert_eq!(
            front_refusal(value),
            feature(CardPart::Question, expected),
            "{value}"
        );
    }
}

// Note type CSS

#[test]
fn note_type_css_urls_are_rewritten_to_the_media_base() {
    let css = concat!(
        "a{background:url(x.png)}",
        "b{background:url( \"q r.png\" )}",
        "c{background:URL('r.png')}",
        "e{fill:url(#grad)}",
        "f{background:url(data:image/png;base64,AA)}",
        "g{background:url(\"e\u{301}.png\")}",
        "h{background:url(\"a&amp;b.png\")}",
        "i{background:url(v.png?x=1)}",
        "@font-face{font-family:f;src:url(_font.ttf)}",
    );
    let card = render_css(css).unwrap();
    assert_eq!(
        card.css(),
        format!(
            "a{{background:url({})}}b{{background:url({})}}c{{background:url({})}}e{{fill:url(#grad)}}f{{background:url(data:image/png;base64,AA)}}g{{background:url({})}}h{{background:url({})}}i{{background:url({})}}@font-face{{font-family:f;src:url({})}}",
            media("x.png"),
            media("q%20r.png"),
            media("r.png"),
            media("%C3%A9.png"),
            media("a%26amp%3Bb.png"),
            media("v.png"),
            media("_font.ttf"),
        )
    );
    assert_eq!(
        card.media(),
        &set(&[
            "_font.ttf",
            "a&amp;b.png",
            "q r.png",
            "r.png",
            "v.png",
            "x.png",
            "\u{e9}.png"
        ])
    );
}

#[test]
fn note_type_css_outside_the_subset_is_refused() {
    let cases = [
        ("@import url(_x.css);", Feature::CssImport),
        ("@IMPORT '_x.css';", Feature::CssImport),
        ("a{}</style><b>", Feature::CssStyleClose),
        ("a{}</STYLE >", Feature::CssStyleClose),
        (r"a{background:url(a\ b.png)}", Feature::CssEscape),
        (r"a{background:u\72l(x.png)}", Feature::CssEscape),
        (r"@\69mport 'x.css';", Feature::CssEscape),
        (
            "a{background:-webkit-image-set(url(x.png) 1x)}",
            Feature::CssFunction {
                name: "-webkit-image-set".into(),
            },
        ),
        (
            "a{background:url(https://e.com/x.png)}",
            Feature::MediaRemote {
                url: "https://e.com/x.png".into(),
            },
        ),
        ("a{background:url(a b.png)}", Feature::CssUrlMalformed),
        ("a{background:url(\"a\" b)}", Feature::CssUrlMalformed),
        (
            "a{background:url()}",
            Feature::MediaNameInvalid { name: "".into() },
        ),
    ];
    for (css, expected) in cases {
        assert_eq!(
            render_css(css).unwrap_err(),
            feature(CardPart::Css, expected),
            "{css}"
        );
    }
}

#[test]
fn media_names_are_collected_from_both_sides_templates_and_css() {
    let card = render_full(
        NotetypeKind::Standard,
        &[
            (
                "Front",
                r#"<img src="b.png"><img src="a.png">[sound:c.mp3]"#,
            ),
            ("Back", r#"<img src="b.png">[sound:d.mp3]"#),
        ],
        r#"{{Front}}<img src="_logo.png">"#,
        "{{FrontSide}}{{Back}}",
        "@font-face { font-family: f; src: url(_font.ttf); }",
        0,
    )
    .unwrap();
    assert_eq!(
        card.media(),
        &set(&["_font.ttf", "_logo.png", "a.png", "b.png", "c.mp3", "d.mp3"])
    );
}

// Media base and the URL contract

#[test]
fn media_base_must_be_a_scheme_url_ending_in_a_slash_without_markup_characters() {
    assert!(MediaBase::new(BASE).is_ok());
    for bad in [
        "",
        "shuharimedia://localhost",
        "localhost/",
        "1x://a/",
        "a b://x/",
        "x://a b/",
        "x://\"/",
        "x://'/",
        "x://</",
        "x://&/",
        "x://(/",
        "x://\\/",
    ] {
        assert!(MediaBase::new(bad).is_err(), "{bad:?}");
    }
}

/// A SHA-256 as the store writes it, standing for some content.
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

const URL_NAMES: [&str; 7] = [
    "a b.png",
    "x#y?z%.png",
    "日本.png",
    "it's.png",
    "Tom&Jerry.png",
    "~-_.png",
    "\u{e9}.png",
];

/// The base knowing the content of every name of `URL_NAMES` as `SHA`.
fn base_versioned() -> MediaBase {
    base().with_versions(MediaVersions::new(
        URL_NAMES
            .iter()
            .map(|name| (name.to_string(), SHA.to_string()))
            .collect(),
    ))
}

#[test]
fn media_urls_name_the_content_and_round_trip() {
    let base = base_versioned();
    for name in URL_NAMES {
        let url = base.url(name);
        let encoded = url
            .strip_prefix(&format!("{BASE}{SHA}/"))
            .unwrap_or_else(|| panic!("{url} names the content first"));
        assert!(
            encoded
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b)),
            "{url}"
        );
        assert_eq!(
            base.media_from_url(&url).unwrap(),
            MediaUrl {
                sha256: SHA.to_string(),
                name: name.to_string()
            },
            "{url}"
        );
    }
}

#[test]
fn a_name_without_stored_content_has_a_url_no_handler_serves() {
    let base = base_versioned();
    let url = base.url("missing.png");
    assert_eq!(url, format!("{BASE}missing.png"));
    assert!(base.media_from_url(&url).is_err());
    assert_eq!(
        base.media_from_url(&base.url("a b.png")).unwrap().name,
        "a b.png"
    );
    assert_eq!(
        MediaBase::new(BASE).unwrap().url("a b.png"),
        format!("{BASE}a%20b.png"),
        "a base given no content knows none"
    );
}

#[test]
fn media_urls_we_could_not_have_produced_are_refused() {
    let base = base_versioned();
    let upper = SHA.to_ascii_uppercase();
    let short = &SHA[1..];
    for url in [
        BASE.to_string(),
        format!("{BASE}a.png"),
        format!("{BASE}{SHA}"),
        format!("{BASE}{SHA}/"),
        format!("{BASE}{SHA}/a%2Fb.png"),
        format!("{BASE}{SHA}/a%2fb.png"),
        format!("{BASE}{SHA}/a b.png"),
        format!("{BASE}{SHA}/a%41.png"),
        format!("{BASE}{SHA}/%2E%2E"),
        format!("{BASE}{SHA}/.."),
        format!("{BASE}{SHA}/../a.png"),
        format!("{BASE}{SHA}/sub/a.png"),
        format!("{BASE}{SHA}/e%CC%81.png"),
        format!("{BASE}{SHA}/%FF.png"),
        format!("{BASE}{upper}/a.png"),
        format!("{BASE}{short}/a.png"),
        format!("{BASE}{SHA}0/a.png"),
        format!("{BASE}..%2F{SHA}/a.png"),
        format!("{BASE}{}/a.png", "g".repeat(64)),
        format!("other://localhost/{SHA}/a.png"),
    ] {
        assert!(base.media_from_url(&url).is_err(), "{url}");
    }
}

#[test]
fn rendering_names_each_image_by_its_stored_content() {
    let source = |fields: &[Field<'static>]| -> CardRendered {
        card_render(
            &CardSource {
                kind: NotetypeKind::Standard,
                fields,
                format_question: "{{Front}}",
                format_answer: "{{FrontSide}}",
                css: ".card { background: url(\"a b.png\") }",
                ordinal: 0,
            },
            &base_versioned(),
        )
        .unwrap()
    };
    let card = source(&[Field {
        name: "Front",
        value: r#"<img src="a b.png"><img src="missing.png">"#,
    }]);
    assert_eq!(
        card.question().html(),
        format!(r#"<img src="{BASE}{SHA}/a%20b.png"><img src="{BASE}missing.png">"#)
    );
    assert!(
        card.frame_document(CardSide::Question)
            .contains(&format!("url({BASE}{SHA}/a%20b.png)")),
        "CSS references name the content too"
    );
}

// The frame document

/// `qt/aqt/reviewer.py` `revHtml` and `theme.py` `body_classes_for_card_ord`: the side goes in `<div id="qa" dir="auto">` inside a body of class `card card<ordinal+1>`, after the reviewer's own styles and the note type CSS.
#[test]
fn frame_document_wraps_a_side_like_ankis_reviewer() {
    let card = render_full(
        NotetypeKind::Standard,
        &[("Front", "hi"), ("Back", "there")],
        "{{Front}}",
        "{{FrontSide}}<hr id=answer>{{Back}}",
        ".card{color:red}",
        1,
    )
    .unwrap();
    let document = card.frame_document(CardSide::Question);
    assert!(document.starts_with("<!doctype html>"), "{document}");
    let position = |needle: &str| {
        document
            .find(needle)
            .unwrap_or_else(|| panic!("{needle:?} missing from {document}"))
    };
    let charset = position(r#"<meta charset="utf-8">"#);
    let policy = position(
        r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src shuharimedia: data:; font-src shuharimedia: data:; media-src 'none'; object-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">"#,
    );
    let reviewer = position("max-height: 95vh");
    let style = position("<style>.card{color:red}</style>");
    let body = position(r#"<body class="card card2">"#);
    let content = position(r#"<div id="qa" dir="auto">hi</div>"#);
    assert!(
        charset < policy && policy < reviewer && reviewer < style && style < body && body < content
    );
    assert!(
        card.frame_document(CardSide::Answer)
            .contains(r#"<div id="qa" dir="auto">hi<hr id="answer">there</div>"#)
    );
}

/// The base wry serves the media scheme under on Android (`http://<scheme>.localhost/`).
const BASE_HTTP: &str = "http://shuharimedia.localhost/";

fn render_front_under(value: &str, base: &str) -> Result<CardRendered, Unsupported> {
    card_render(
        &CardSource {
            kind: NotetypeKind::Standard,
            fields: &[Field {
                name: "Front",
                value,
            }],
            format_question: "{{Front}}",
            format_answer: "",
            css: "",
            ordinal: 0,
        },
        &MediaBase::new(base).unwrap(),
    )
}

#[test]
fn frame_document_allows_media_from_an_http_base_s_origin_not_from_all_of_http() {
    let card = render_front_under(r#"<img src="a.png">"#, BASE_HTTP).unwrap();
    assert_eq!(
        card.question().html(),
        r#"<img src="http://shuharimedia.localhost/a.png">"#
    );
    assert!(card.frame_document(CardSide::Question).contains(
        r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src http://shuharimedia.localhost data:; font-src http://shuharimedia.localhost data:; media-src 'none'; object-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">"#
    ));
    // A card's own URL on that origin is remote, as any http URL is: only the renderer's rewriting points there.
    let url = "http://shuharimedia.localhost/b.png";
    assert_eq!(
        render_front_under(&format!(r#"<img src="{url}">"#), BASE_HTTP).unwrap_err(),
        feature(CardPart::Question, Feature::MediaRemote { url: url.into() })
    );
}

#[test]
fn an_http_media_base_names_its_host() {
    assert!(MediaBase::new(BASE_HTTP).is_ok());
    assert!(MediaBase::new("https://media.example/x/").is_ok());
    // The host goes into the card frame's CSP as a source: a name only, no port, user or anything a policy would read otherwise.
    for bad in [
        "http:/x/",
        "http:///",
        "https:x/",
        "HTTP:///",
        "http://a;b/",
        "http://a:8080/",
        "http://u@a/",
        "http://u:p@a/",
        "http://a,b/",
        "http://*.a/",
    ] {
        assert!(MediaBase::new(bad).is_err(), "{bad:?}");
    }
}

// Linear time on hostile input

const HOSTILE_BYTES: usize = 1 << 20;
const HOSTILE_LIMIT: Duration = Duration::from_secs(5);

fn hostile(unit: &str) -> String {
    unit.repeat(HOSTILE_BYTES / unit.len())
}

fn time(label: &str, run: impl FnOnce()) {
    let start = Instant::now();
    run();
    let elapsed = start.elapsed();
    println!("{label}: {elapsed:?}");
    assert!(elapsed < HOSTILE_LIMIT, "{label} took {elapsed:?}");
}

/// Each input is about 1 MiB; a quadratic scan would take hours, so the bound only catches that, not ordinary slowness.
#[test]
fn hostile_inputs_render_in_linear_time() {
    let fields_units = [
        "<img a",
        "<img '>'",
        "<a",
        "[sound:",
        "<img src=x.png>",
        "<!--",
        "[latex]",
        r"\(",
        "<style>",
        "&",
        "<b>",
    ];
    for unit in fields_units {
        let value = hostile(unit);
        time(&format!("field {unit:?}"), || {
            let _ = render(&[("Front", &value)], "{{Front}}", "{{FrontSide}}");
        });
    }
    for unit in ["<x", "<!--", "<style>", "<script", "<!-- <style>"] {
        let value = hostile(unit);
        time(&format!("text: {unit:?}"), || {
            let _ = render(&[("Front", &value)], "{{text:Front}}", "");
        });
    }
    for unit in ["<!--", "{{#a}}", "x"] {
        let template = format!("{{{{Front}}}}{}", hostile(unit));
        time(&format!("template {unit:?}"), || {
            let _ = render(&[("Front", "x")], &template, "");
        });
    }
    for unit in ["a{b:url(x.png)}", "/*", "url(", "\"", "a{b:url(\"x"] {
        let css = hostile(unit);
        time(&format!("css {unit:?}"), || {
            let _ = render_css(&css);
        });
    }
    let style = format!(
        "<div style=\"{}\">x</div>",
        hostile("background:url(x.png);")
    );
    time("style attribute", || {
        let _ = render(&[("Front", &style)], "{{Front}}", "");
    });
}

/// The answer a card is compared by is worked out for every card at every import and rebuild, so it too must be linear: in the templates' replacements (all different, on both sides), in the note's fields, and in a field's markup.
#[test]
fn hostile_inputs_give_an_answer_key_in_linear_time() {
    let names: Vec<String> = (0..HOSTILE_BYTES / 12)
        .map(|index| format!("f{index}"))
        .collect();
    let fields: Vec<Field> = names
        .iter()
        .map(|name| Field { name, value: "x" })
        .collect();
    let template: String = names.iter().map(|name| format!("{{{{{name}}}}}")).collect();
    let half: String = names[..names.len() / 2]
        .iter()
        .map(|name| format!("{{{{{name}}}}}"))
        .collect();
    time("answer key, many replacements", || {
        let _ = card_answer_key(&CardSource {
            kind: NotetypeKind::Standard,
            fields: &fields,
            format_question: &half,
            format_answer: &template,
            css: "",
            ordinal: 0,
        });
    });
    for unit in ["<div>", "<br>", "<b>", "<", "[sound:", "&", "<!--", " "] {
        let value = hostile(unit);
        time(&format!("answer key, field {unit:?}"), || {
            let _ = answer_key_basic(&value);
        });
    }
}

// Properties over generated cards

/// A small deterministic generator (an LCG) of field values from fragments that exercise markup, entities, sounds, CSS and media references.
struct Generator(u64);

impl Generator {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn value(&mut self) -> String {
        const FRAGMENTS: &[&str] = &[
            "<b>",
            "</b>",
            "<div class=\"x\">",
            "</div>",
            "<img src=\"a.png\">",
            "<img src='b c.png'>",
            "<img src=x.png?v=1>",
            "<span style=\"color:red\">",
            "</span>",
            "text",
            " ",
            "&amp;",
            "&lt;",
            "&",
            "<",
            ">",
            "\"",
            "'",
            "=",
            "[sound:s.mp3]",
            "[sound:",
            "]",
            "<!--",
            "-->",
            "<style>",
            "</style>",
            "a{background:url(i.png)}",
            "url(",
            "<br>",
            "<script>",
            "<svg>",
            "{{",
            "}}",
            "<img data-x=\"1\" src=\"d.png\">",
            "<a href=\"http://e.com\">",
            "</a>",
            "<table><tr><td>",
            "\u{e9}",
            "e\u{301}",
            "%",
            "#",
            "?",
            "<img src=\"http://e/x.png\">",
            "<img srcset=x>",
            "<p",
            "\n",
            "\t",
            "<x",
            "style=",
            "&#117;rl(",
            "</",
            "<img src=\"&#x2F;x\">",
            "<img src=data:image/png;base64,AA>",
            "[latex]",
            "[/latex]",
            "\\",
            "<!doctype html>",
            "<font color=red>",
            "\0",
            "<hr/>",
            "<a href=#x>",
            "&nbsp;",
            "<ruby>漢<rt>kan</rt></ruby>",
            "<style>a{}",
        ];
        let count = self.next() % 12;
        (0..count)
            .map(|_| FRAGMENTS[(self.next() as usize) % FRAGMENTS.len()])
            .collect()
    }
}

struct Tokens {
    text: String,
    tags: Vec<(String, Vec<(String, String)>)>,
}

/// What a browser's tokenizer sees in `html`: the text outside `<style>`, and each start tag with its attributes.
fn tokens(html: &str) -> Tokens {
    let mut emitter = DefaultEmitter::default();
    emitter.naively_switch_states(true);
    let utf8 = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    let mut out = Tokens {
        text: String::new(),
        tags: Vec::new(),
    };
    let mut in_style = false;
    for token in Tokenizer::new_with_emitter(html, emitter) {
        match token.unwrap() {
            Token::StartTag(tag) => {
                let name = utf8(&tag.name);
                in_style = name == "style";
                let attributes = tag
                    .attributes
                    .iter()
                    .map(|(key, value)| (utf8(key), utf8(&value.value)))
                    .collect();
                out.tags.push((name, attributes));
            }
            Token::EndTag(_) => in_style = false,
            Token::String(text) if !in_style => out.text.push_str(&utf8(&text.value)),
            _ => {}
        }
    }
    out.text.retain(|c| c != '\0');
    out
}

/// For every generated card: rendering never panics; an accepted card's HTML holds only allowed elements and attributes; every image source is under the media base or a `data:` URL; every link points within the card; and the text is what the field's text was.
#[test]
fn generated_cards_render_only_allowed_markup_and_keep_their_text() {
    let mut generator = Generator(0x5eed);
    let mut accepted = 0;
    for _ in 0..5000 {
        let value = generator.value();
        let Ok(card) = render(
            &[("Front", &value)],
            "{{Front}}",
            "{{FrontSide}}<hr>{{Front}}",
        ) else {
            continue;
        };
        accepted += 1;
        for side in [CardSide::Question, CardSide::Answer] {
            let html = card.side(side).html();
            let seen = tokens(html);
            for (element, attributes) in &seen.tags {
                assert!(
                    html_element_allowed(element),
                    "{element} in {html:?} from {value:?}"
                );
                for (name, attribute) in attributes {
                    assert!(
                        html_attribute_allowed(element, name),
                        "{element} {name} in {html:?}"
                    );
                    if element == "img" && name == "src" {
                        assert!(
                            attribute.starts_with(BASE)
                                || attribute.to_ascii_lowercase().starts_with("data:"),
                            "{attribute:?} in {html:?} from {value:?}"
                        );
                    }
                    if element == "a" && name == "href" {
                        assert!(attribute.starts_with('#'), "{attribute:?}");
                    }
                }
            }
        }
        if !value.contains("[sound:") {
            assert_eq!(
                tokens(card.question().html()).text,
                tokens(&value).text,
                "{value:?}"
            );
        }
    }
    println!("accepted {accepted} of 5000");
    assert!(
        accepted > 500,
        "the generator should produce many acceptable cards, got {accepted}"
    );
}

// Real data

/// Renders every card of a real collection and reports refusals by reason, the media found, and the elements and attributes used. `SHUHARI_TEMPLATE_COLLECTION` names the `.anki2` file; `SHUHARI_TEMPLATE_MEDIA` optionally names its `collection.media` directory (only read), and then every image URL must name a file there; `SHUHARI_TEMPLATE_EXPECT=collection-2026-11-10` asserts that snapshot's known counts.
#[test]
#[ignore]
fn template_renders_every_card_of_a_real_collection() {
    let path = PathBuf::from(
        std::env::var("SHUHARI_TEMPLATE_COLLECTION")
            .expect("set SHUHARI_TEMPLATE_COLLECTION to an Anki collection file"),
    );
    let media_dir = std::env::var("SHUHARI_TEMPLATE_MEDIA")
        .ok()
        .map(PathBuf::from);
    let expect = std::env::var("SHUHARI_TEMPLATE_EXPECT").ok();
    let content = AnkiCollection::open(&path).unwrap().content().unwrap();
    let notes: HashMap<i64, _> = content.notes.iter().map(|n| (n.id, n)).collect();
    let notetypes: HashMap<i64, _> = content.notetypes.iter().map(|t| (t.id, t)).collect();
    let base = base();

    let mut unsupported: BTreeMap<String, usize> = BTreeMap::new();
    let mut rendered = 0;
    let mut notes_with_images = BTreeSet::new();
    let mut notes_with_sounds = BTreeSet::new();
    let mut media = BTreeSet::new();
    let mut image_names = BTreeSet::new();
    let mut elements: BTreeMap<String, usize> = BTreeMap::new();
    let mut attributes: BTreeMap<String, usize> = BTreeMap::new();
    let mut samples: BTreeMap<String, CardRendered> = BTreeMap::new();
    for card in &content.cards {
        let note = notes[&card.nid];
        let notetype = notetypes[&note.mid];
        match anki_card_render(card, Some(note), Some(notetype), &base) {
            Ok(out) => {
                rendered += 1;
                for side in [CardSide::Question, CardSide::Answer] {
                    for (element, attrs) in tokens(out.side(side).html()).tags {
                        *elements.entry(element.clone()).or_default() += 1;
                        for (name, value) in attrs {
                            *attributes.entry(format!("{element}.{name}")).or_default() += 1;
                            if element == "img" && name == "src" {
                                notes_with_images.insert(note.id);
                                if let Some(encoded) = value.strip_prefix(BASE) {
                                    image_names.insert(
                                        percent_encoding::percent_decode_str(encoded)
                                            .decode_utf8()
                                            .unwrap()
                                            .into_owned(),
                                    );
                                }
                            }
                        }
                    }
                }
                if !out.question().sounds().is_empty() || !out.answer().sounds().is_empty() {
                    notes_with_sounds.insert(note.id);
                }
                media.extend(out.media().iter().cloned());
                samples.entry(notetype.name.clone()).or_insert(out);
            }
            Err(refusal) => *unsupported.entry(refusal.to_string()).or_default() += 1,
        }
    }

    println!("cards: {}", content.cards.len());
    println!("rendered: {rendered}");
    println!("unsupported: {}", unsupported.values().sum::<usize>());
    for (reason, count) in &unsupported {
        println!("  {count} × {reason}");
    }
    println!("notes with images: {}", notes_with_images.len());
    println!("notes with sounds: {}", notes_with_sounds.len());
    println!("distinct media names: {}", media.len());
    println!("elements (start tags, both sides): {elements:?}");
    println!("attributes (both sides): {attributes:?}");
    let mut present = None;
    if let Some(dir) = &media_dir {
        let count = media.iter().filter(|name| dir.join(name).is_file()).count();
        println!("media names present in {}: {count}", dir.display());
        present = Some(count);
        let missing: Vec<_> = image_names
            .iter()
            .filter(|name| !dir.join(name).is_file())
            .collect();
        assert!(missing.is_empty(), "image URLs naming no file: {missing:?}");
    }
    for (notetype, card) in &samples {
        println!("--- sample of {notetype}, ordinal {}", card.ordinal());
        println!("question: {}", elide(card.question().html()));
        println!("answer: {}", elide(card.answer().html()));
        println!(
            "sounds: {} + {}, media names: {}",
            card.question().sounds().len(),
            card.answer().sounds().len(),
            card.media().len()
        );
    }
    if let Some(expect) = expect {
        assert_eq!(
            expect, "collection-2026-11-10",
            "no expectations recorded for {expect}"
        );
        assert!(unsupported.is_empty(), "{unsupported:#?}");
        assert_eq!(content.cards.len(), 775);
        assert_eq!(rendered, 775);
        assert_eq!(notes_with_images.len(), 451);
        assert_eq!(notes_with_sounds.len(), 4);
        assert_eq!(media.len(), 455);
        if let Some(present) = present {
            assert_eq!(present, 455);
        }
    }
}

/// Replaces text between tags and attribute values with `…`, keeping the markup's shape and the media base.
fn elide(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut quote: Option<char> = None;
    let mut eliding = false;
    let mut rest = html;
    while let Some(c) = rest.chars().next() {
        if in_tag && quote.is_none() && (c == '"' || c == '\'') {
            quote = Some(c);
            out.push(c);
            if let Some(stripped) = rest[1..].strip_prefix(BASE) {
                out.push_str(BASE);
                out.push('…');
                rest = stripped;
                continue;
            }
            out.push('…');
        } else if Some(c) == quote {
            quote = None;
            out.push(c);
        } else if quote.is_some() {
        } else if c == '<' {
            in_tag = true;
            eliding = false;
            out.push(c);
        } else if c == '>' {
            in_tag = false;
            out.push(c);
        } else if in_tag {
            out.push(c);
        } else if c.is_whitespace() {
            out.push(c);
            eliding = false;
        } else if !eliding {
            out.push('…');
            eliding = true;
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

// The answer a card is compared by

fn answer_key(
    kind: NotetypeKind,
    fields: &[(&str, &str)],
    question: &str,
    answer: &str,
) -> Option<String> {
    let fields: Vec<Field> = fields
        .iter()
        .map(|&(name, value)| Field { name, value })
        .collect();
    card_answer_key(&CardSource {
        kind,
        fields: &fields,
        format_question: question,
        format_answer: answer,
        css: "",
        ordinal: 0,
    })
}

fn answer_key_basic(back: &str) -> Option<String> {
    answer_key(
        NotetypeKind::Standard,
        &[("Front", "soru"), ("Back", back)],
        "{{Front}}",
        "{{FrontSide}}\n\n<hr id=answer>\n\n{{Back}}",
    )
}

#[test]
fn a_basic_card_s_answer_is_its_back() {
    assert_eq!(answer_key_basic("book"), Some("book".to_string()));
    // The front is not part of it: two cards with one back and different fronts share it.
    assert_eq!(
        answer_key(
            NotetypeKind::Standard,
            &[("Front", "kitap"), ("Back", "book")],
            "{{Front}}",
            "{{FrontSide}}<hr id=answer>{{Back}}",
        ),
        answer_key_basic("book")
    );
}

#[test]
fn a_photo_card_s_answer_is_its_name() {
    assert_eq!(
        answer_key(
            NotetypeKind::Standard,
            &[("Photo", "<img src=\"ali.jpg\">"), ("Name", "Ali Veli")],
            "{{Photo}}",
            "{{FrontSide}}<hr id=answer>{{Name}}",
        ),
        Some("ali veli".to_string())
    );
}

#[test]
fn a_field_on_both_sides_is_not_part_of_the_answer() {
    assert_eq!(
        answer_key(
            NotetypeKind::Standard,
            &[("Front", "kitap"), ("Back", "book")],
            "{{Front}}",
            "{{Front}}<hr id=answer>{{Back}}",
        ),
        Some("book".to_string())
    );
    // Without `{{FrontSide}}` the question's fields are still the question's.
    assert_eq!(
        answer_key(
            NotetypeKind::Standard,
            &[("Front", "kitap"), ("Back", "book")],
            "{{Front}} {{Back}}",
            "{{Front}}<hr id=answer>{{Back}}",
        ),
        None
    );
    assert_eq!(
        answer_key(
            NotetypeKind::Standard,
            &[("Front", "kitap")],
            "{{Front}}",
            "{{FrontSide}}",
        ),
        None
    );
}

#[test]
fn several_answer_fields_are_kept_apart_in_the_answer_template_s_order() {
    let key = |extra: &str, back: &str| {
        answer_key(
            NotetypeKind::Standard,
            &[("Front", "x"), ("Back", back), ("Extra", extra)],
            "{{Front}}",
            "{{FrontSide}}<hr id=answer>{{Extra}} {{Back}}{{#Extra}}<br>{{Extra}}{{/Extra}}",
        )
    };
    assert_eq!(key("a", "b"), Some("a\u{1f}b".to_string()));
    assert_ne!(key("a b", "c"), key("a", "b c"));
    // An empty field adds nothing, so cards differing only in an empty extra share their answer.
    assert_eq!(key("", "b"), Some("b".to_string()));
    assert_eq!(key("<br>", "b"), key("", "b"));
}

#[test]
fn a_field_the_answer_only_tests_in_a_conditional_is_not_part_of_it() {
    assert_eq!(
        answer_key(
            NotetypeKind::Standard,
            &[("Front", "x"), ("Back", "b"), ("Hint", "h")],
            "{{Front}}",
            "{{FrontSide}}{{#Hint}}<hr>{{/Hint}}{{Back}}",
        ),
        Some("b".to_string())
    );
}

#[test]
fn a_cloze_card_has_no_answer() {
    assert_eq!(
        answer_key(
            NotetypeKind::Cloze,
            &[
                ("Text", "{{c1::Ankara}} is the capital"),
                ("Back Extra", "Turkey")
            ],
            "{{cloze:Text}}",
            "{{cloze:Text}}<br>{{Back Extra}}",
        ),
        None
    );
}

#[test]
fn an_answer_of_nothing_but_pictures_sounds_or_markup_is_none() {
    for back in [
        "",
        " ",
        "<br>",
        "<div></div>",
        "<img src=\"house.jpg\">",
        "[sound:ev.mp3]",
        "<img src=a.png> [sound:b.mp3] &nbsp;",
        "<!-- note -->",
    ] {
        assert_eq!(answer_key_basic(back), None, "{back:?}");
    }
    // A picture or a sound beside text leaves the text.
    assert_eq!(
        answer_key_basic("<img src=\"house.jpg\">house [sound:ev.mp3]"),
        Some("house".to_string())
    );
}

#[test]
fn an_answer_is_compared_without_html_entities_case_or_spacing() {
    assert_eq!(
        answer_key_basic("<b>Paris</b>&nbsp;&amp;\n <i>LYON</i>"),
        Some("paris & lyon".to_string())
    );
    for back in [
        "Paris",
        "paris",
        "  PARIS\n",
        "<div>paris</div>",
        "pa<b></b>ris",
        "&#80;aris",
    ] {
        assert_eq!(
            answer_key_basic(back),
            Some("paris".to_string()),
            "{back:?}"
        );
    }
    // Composed and decomposed forms are one answer; letters that differ are not.
    assert_eq!(answer_key_basic("Çay"), answer_key_basic("C\u{327}ay"));
    assert_ne!(answer_key_basic("çay"), answer_key_basic("cay"));
}

#[test]
fn an_answer_template_that_cannot_be_read_gives_no_answer() {
    assert_eq!(
        answer_key(
            NotetypeKind::Standard,
            &[("Front", "x"), ("Back", "b")],
            "{{Front}}",
            "{{#Back}}{{Back}}",
        ),
        None
    );
    // A name that is no field of the note (a special field, a misspelling) is passed over.
    assert_eq!(
        answer_key(
            NotetypeKind::Standard,
            &[("Front", "x"), ("Back", "b")],
            "{{Front}}",
            "{{Deck}} {{Bakc}} {{text:Back}}",
        ),
        Some("b".to_string())
    );
}

#[test]
fn a_typed_answer_box_on_the_question_does_not_show_its_field_but_a_hint_does() {
    let key = |question: &str, answer: &str| {
        answer_key(
            NotetypeKind::Standard,
            &[("Front", "kitap"), ("Back", "Book")],
            question,
            answer,
        )
    };
    // `{{type:Back}}` on the question is the box the answer is typed into, so the answer is the back.
    assert_eq!(
        key(
            "{{Front}}<br>{{type:Back}}",
            "{{FrontSide}}<hr id=answer>{{type:Back}}"
        ),
        Some("book".to_string())
    );
    assert_eq!(
        key(
            "{{Front}} {{type:nc:Back}}",
            "{{Front}}<hr id=answer>{{Back}}"
        ),
        Some("book".to_string())
    );
    // A hint is on the question, behind a click: the field is shown there.
    assert_eq!(
        key(
            "{{Front}} {{hint:Back}}",
            "{{FrontSide}}<hr id=answer>{{Back}}"
        ),
        None
    );
}

#[test]
fn front_side_on_the_answer_is_the_question_even_beside_a_field_of_that_name() {
    // Anki gives `{{FrontSide}}` the question whatever the note's fields are called.
    assert_eq!(
        answer_key(
            NotetypeKind::Standard,
            &[("Front", "kitap"), ("FrontSide", "ön"), ("Back", "book")],
            "{{Front}}",
            "{{FrontSide}}<hr id=answer>{{Back}}",
        ),
        Some("book".to_string())
    );
}

#[test]
fn block_tags_and_line_breaks_part_the_words_of_an_answer_and_inline_tags_do_not() {
    for back in [
        "one<br>two",
        "one<BR/>two",
        "<div>one</div><div>two</div>",
        "one<p>two</p>",
        "<ul><li>one</li><li>two</li></ul>",
        "one<hr>two",
        "one\ntwo",
        "<table><tr><td>one</td><td>two</td></tr></table>",
        "one<h2>two</h2>",
    ] {
        assert_eq!(
            answer_key_basic(back),
            Some("one two".to_string()),
            "{back:?}"
        );
    }
    for back in [
        "o<b>ne</b>two",
        "one<span>two</span>",
        "o<i></i>netwo",
        "one<brx>two",
    ] {
        assert_ne!(
            answer_key_basic(back),
            Some("one two".to_string()),
            "{back:?}"
        );
    }
    assert_eq!(
        answer_key_basic("o<b>ne</b>two"),
        Some("onetwo".to_string())
    );
    assert_eq!(
        answer_key_basic("one<pre>two</pre>"),
        Some("one two".to_string())
    );
}

/// The answer key of each of these backs, frozen: the key is part of the meaning of the record word `first-sight-common-answer` (`event::EventSchedulerGuessable`), and shares `html_strip`, `sounds_extract` and Unicode's tables with the renderer. A failure here means records written under that word would stop being worked out again as they were decided: the change needs a new word (and the old key kept for the old one), not a new line in this table.
const ANSWER_KEYS_FROZEN: &[(&str, Option<&str>)] = &[
    ("Paris", Some("paris")),
    ("  PARIS \n", Some("paris")),
    (
        "<b>Paris</b>&nbsp;&amp;\n <i>LYON</i>",
        Some("paris & lyon"),
    ),
    ("&#80;aris", Some("paris")),
    ("&lt;b&gt;", Some("<b>")),
    ("&apos;s", Some("&apos;s")),
    ("&unknown; x", Some("&unknown; x")),
    ("pa<b></b>ris", Some("paris")),
    ("one<br>two", Some("one two")),
    ("<div>one</div><div>two</div>", Some("one two")),
    ("one<BR/>two", Some("one two")),
    ("<ul><li>a</li><li>b</li></ul>", Some("a b")),
    ("a<span>b</span>", Some("ab")),
    ("a <!-- note --> b", Some("a b")),
    ("<style>x{}</style>yes", Some("yes")),
    ("house [sound:ev.mp3]", Some("house")),
    ("[sound:ev.mp3]", None),
    ("<img src=\"house.jpg\">", None),
    ("", None),
    ("<br><div></div>", None),
    ("Çay", Some("çay")),
    ("C\u{327}ay", Some("çay")),
    ("İstanbul", Some("i\u{307}stanbul")),
    ("ISTANBUL", Some("istanbul")),
    ("Straße", Some("straße")),
    ("ΣΟΦΟΣ", Some("σοφος")),
    ("a\u{a0}b", Some("a b")),
    ("a\u{3000}b", Some("a b")),
];

#[test]
fn the_answer_key_is_frozen() {
    for (back, key) in ANSWER_KEYS_FROZEN {
        assert_eq!(answer_key_basic(back).as_deref(), *key, "{back:?}");
    }
    // Several fields: in the answer template's order, parted by U+001F.
    assert_eq!(
        answer_key(
            NotetypeKind::Standard,
            &[("Front", "x"), ("Back", "B"), ("Extra", "E")],
            "{{Front}}",
            "{{FrontSide}}<hr id=answer>{{Extra}}{{Back}}",
        )
        .as_deref(),
        Some("e\u{1f}b")
    );
}

/// A note type's CSS prepared once renders every card of it exactly as rendering the card alone does, refusals included.
#[test]
fn css_prepared_once_renders_as_css_processed_per_card() {
    let fields = [Field {
        name: "Front",
        value: "x <img src=\"a.jpg\">",
    }];
    for css in [
        "",
        ".card { background: url(\"paper.jpg\"); }",
        ".card { background: url(data:image/png;base64,AA); } .b { background: url(#x) }",
        "@import url(other.css);",
        ".a { content: \"</style>\" }",
        ".a { background: url(paper.jpg) } .b { background: url(a.jpg) }",
    ] {
        for (question, answer) in [
            ("{{Front}}", "{{FrontSide}}<hr>{{Front}}"),
            ("{{Nowhere}}", ""),
        ] {
            let source = CardSource {
                kind: NotetypeKind::Standard,
                fields: &fields,
                format_question: question,
                format_answer: answer,
                css,
                ordinal: 0,
            };
            assert_eq!(
                card_render_css(&source, &base(), &css_prepare(css, &base())),
                card_render(&source, &base()),
                "{css:?} {question:?}"
            );
        }
    }
}
