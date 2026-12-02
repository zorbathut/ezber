//! Rendering an Anki card's question and answer HTML from its note fields and card template, for a deliberately small subset of Anki's template language and of HTML.
//!
//! Everything outside the subset is refused with a typed reason rather than rendered approximately, and a refused card yields no HTML at all: `card_render` returns either a `CardRendered` or an `Unsupported`.
//!
//! The template subset: `{{Field}}`, `{{text:Field}}`, `{{FrontSide}}` on the answer, `{{#Field}}`/`{{^Field}}` conditionals, HTML comments (nothing substituted inside), and the legacy `{{=<% %>=}}` delimiters. Within the subset it behaves as Anki's Rust renderer (`rslib/src/template.rs`) does, with the reviewer's partial rendering (`pylib/anki/template.py`); it was written independently. File:line references are to Anki's source at the version in `corpus/src/anki`.
//!
//! Each side is then produced in Anki's order. First the rendered text is checked for what Anki or its reviewer would process afterwards (LaTeX, MathJax, `[anki:…]` directives, `[[type:…]]`), with sounds standing in as placeholders since Anki checks after turning them into play tags. Then `[sound:…]` tags are removed and listed (the app plays audio outside the card frame). The answer's `{{FrontSide}}` is the question at that point, as in `pylib/anki/template.py:236-240`. Last, the HTML goes through one pass of an HTML5 tokenizer, which decides what a browser would see: elements and attributes are checked against allowlists, media references are resolved as a browser would resolve them against Anki's media folder and rewritten to absolute URLs under a caller-given base, CSS is checked and rewritten likewise, and the token stream is serialised again with its own escaping, so nothing the card wrote is passed through unparsed.
//!
//! Every pass over card text is linear in its length.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::ops::Range;

use html5gum::{DefaultEmitter, Token, Tokenizer};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use unicode_normalization::{UnicodeNormalization, is_nfc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotetypeKind {
    Standard,
    Cloze,
}

/// One note field. Anki keeps field names unique within a note type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field<'a> {
    pub name: &'a str,
    pub value: &'a str,
}

/// Everything one card is rendered from.
#[derive(Clone, Copy, Debug)]
pub struct CardSource<'a> {
    pub kind: NotetypeKind,
    pub fields: &'a [Field<'a>],
    pub format_question: &'a str,
    pub format_answer: &'a str,
    /// The note type's CSS.
    pub css: &'a str,
    /// The card's template ordinal, from 0.
    pub ordinal: u16,
}

// Media URLs

/// The URL prefix local media names are rewritten under, such as `shuharimedia://localhost/`: a scheme, then printable ASCII needing no escaping in an HTML attribute or an unquoted CSS `url()`, ending in `/`. An `http` or `https` base, such as `http://shuharimedia.localhost/`, names its host, which is what the card frame's CSP then allows.
///
/// The contract between rendering and the app's media handler: a media name is a non-empty string other than `.` and `..`, without `/` or `\`, in NFC, and is encoded as its UTF-8 bytes with every byte other than an ASCII letter, digit, `-`, `.`, `_` or `~` written as `%XX` (uppercase hex), so the name is one opaque path segment. A name the base knows the stored content of (`with_versions`) has the URL `<base><sha256>/<encoded name>`: the URL names that content for good, so whatever a webview keeps under it stays right, and a name given other content by a later import gets another URL. A name without stored content has `<base><encoded name>`, which no handler serves. `media_from_url` inverts the first form exactly and refuses any other URL, so the handler can serve whatever it accepts without further checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaBase {
    base: String,
    versions: MediaVersions,
}

/// The stored content of each media name, as the lowercase hex SHA-256 of the file: what a media URL names besides the name (see `MediaBase`). Cheap to clone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaVersions(std::sync::Arc<BTreeMap<String, String>>);

impl MediaVersions {
    pub fn new(versions: BTreeMap<String, String>) -> MediaVersions {
        MediaVersions(std::sync::Arc::new(versions))
    }

    /// The stored content of `name`, if any.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }
}

/// What a media URL names: a stored content and the name it was referenced by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaUrl {
    pub sha256: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "media base {base:?} must be a scheme URL ending in `/` (an http or https one naming its host, without a port or user), of printable ASCII without quotes, backslashes, parentheses or any of < > & = `"
)]
pub struct MediaBaseInvalid {
    pub base: String,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{url:?} is not a media URL this renderer produces")]
pub struct MediaUrlInvalid {
    pub url: String,
}

impl MediaBase {
    pub fn new(base: &str) -> Result<MediaBase, MediaBaseInvalid> {
        let usable = url_scheme(base).is_some()
            && base.ends_with('/')
            && (!url_scheme_http(base) || url_origin(base).is_some())
            && base
                .chars()
                .all(|c| c.is_ascii_graphic() && !"\"'`<>&=\\()".contains(c));
        if usable {
            Ok(MediaBase {
                base: base.to_string(),
                versions: MediaVersions::default(),
            })
        } else {
            Err(MediaBaseInvalid {
                base: base.to_string(),
            })
        }
    }

    /// This base, knowing the stored content of the names in `versions`.
    pub fn with_versions(&self, versions: MediaVersions) -> MediaBase {
        MediaBase {
            base: self.base.clone(),
            versions,
        }
    }

    /// The base itself.
    pub fn as_str(&self) -> &str {
        &self.base
    }

    /// The URL of a media name; see the type's documentation for the forms.
    pub fn url(&self, name: &str) -> String {
        let encoded = utf8_percent_encode(name, MEDIA_NAME_RESERVED);
        match self.versions.get(name) {
            Some(sha256) => format!("{}{sha256}/{encoded}", self.base),
            None => format!("{}{encoded}", self.base),
        }
    }

    /// The stored content and name a URL with a content stands for; refuses any URL of another form, the form of a name without stored content included.
    pub fn media_from_url(&self, url: &str) -> Result<MediaUrl, MediaUrlInvalid> {
        let invalid = || MediaUrlInvalid {
            url: url.to_string(),
        };
        let rest = url.strip_prefix(&self.base).ok_or_else(invalid)?;
        let (sha256, encoded) = rest.split_once('/').ok_or_else(invalid)?;
        if !sha256_hex_valid(sha256) {
            return Err(invalid());
        }
        let name = percent_decode_str(encoded)
            .decode_utf8()
            .map_err(|_| invalid())?;
        let exact = utf8_percent_encode(&name, MEDIA_NAME_RESERVED).to_string() == encoded;
        if media_name_valid(&name) && is_nfc(&name) && exact {
            Ok(MediaUrl {
                sha256: sha256.to_string(),
                name: name.into_owned(),
            })
        } else {
            Err(invalid())
        }
    }

    /// The CSP source that allows this base's URLs and as little else as the form allows: an http(s) base's origin (`http://shuharimedia.localhost`, the form wry gives a custom scheme on Android), never all of `http:`; any other base's whole scheme (`shuharimedia:`).
    pub fn csp_source(&self) -> String {
        if url_scheme_http(&self.base) {
            url_origin(&self.base)
                .expect("checked in MediaBase::new")
                .to_string()
        } else {
            format!(
                "{}:",
                url_scheme(&self.base).expect("checked in MediaBase::new")
            )
        }
    }
}

fn url_scheme_http(url: &str) -> bool {
    url_scheme(url).is_some_and(|scheme| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    })
}

/// `scheme://host` of a URL of that form, up to the path, with a host of letters, digits, `-` and `.` only: it becomes a CSP source, where a port, a user, a wildcard or a `;` would be read as something else.
fn url_origin(url: &str) -> Option<&str> {
    let scheme = url_scheme(url)?;
    let rest = url[scheme.len()..].strip_prefix("://")?;
    let host = rest.split('/').next()?;
    let plain = host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
    (!host.is_empty() && plain).then(|| &url[..scheme.len() + 3 + host.len()])
}

/// Everything but RFC 3986 unreserved characters.
const MEDIA_NAME_RESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// A SHA-256 as the store writes it: 64 lowercase hex digits.
fn sha256_hex_valid(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn media_name_valid(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\'])
}

/// The scheme of an absolute URL, per the URL standard: an ASCII letter, then letters, digits, `+`, `-` or `.`, then `:`.
fn url_scheme(url: &str) -> Option<&str> {
    let end = url.find(':')?;
    let scheme = &url[..end];
    let mut bytes = scheme.bytes();
    (bytes.next()?.is_ascii_alphabetic()
        && bytes.all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)))
    .then_some(scheme)
}

// Rendered cards

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardSide {
    Question,
    Answer,
}

/// One rendered side: its HTML with sounds removed and media rewritten, and the sounds in the order they appeared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideRendered {
    html: String,
    sounds: Vec<String>,
}

impl SideRendered {
    pub fn html(&self) -> &str {
        &self.html
    }

    /// Media names of the side's `[sound:…]` tags, entity-decoded as Anki decodes them and NFC-normalised, in order of appearance. The answer's list leaves out the question's sounds even when the answer shows `{{FrontSide}}`, as Anki's `answer_av_tags` does.
    pub fn sounds(&self) -> &[String] {
        &self.sounds
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardRendered {
    question: SideRendered,
    answer: SideRendered,
    css: String,
    media: BTreeSet<String>,
    ordinal: u16,
    base: MediaBase,
}

/// Anki's reviewer stylesheet, the part that shapes card content (`ts/reviewer/reviewer.scss:8-43`, with `darkgray` 0 from `ts/lib/sass/_color-palette.scss:22`).
const REVIEWER_CSS: &str = "body { margin: 20px; overflow-wrap: break-word; }\nhr { background-color: #737373; margin: 1em 0; border: none; height: 1px; }\nimg { max-width: 100%; max-height: 95vh; }\nli { text-align: start; }\npre { text-align: left; }";

impl CardRendered {
    pub fn question(&self) -> &SideRendered {
        &self.question
    }

    pub fn answer(&self) -> &SideRendered {
        &self.answer
    }

    pub fn side(&self, side: CardSide) -> &SideRendered {
        match side {
            CardSide::Question => &self.question,
            CardSide::Answer => &self.answer,
        }
    }

    /// The note type's CSS with its local `url()` references rewritten.
    pub fn css(&self) -> &str {
        &self.css
    }

    /// Every local media name the card references, on either side, in the CSS or in the template text itself, sounds included.
    pub fn media(&self) -> &BTreeSet<String> {
        &self.media
    }

    pub fn ordinal(&self) -> u16 {
        self.ordinal
    }

    /// A complete HTML document showing one side, for an `<iframe sandbox>` without `allow-scripts`. Set it through the frame's `srcdoc` DOM property (or escape it for the attribute).
    ///
    /// The wrapper is Anki's reviewer's (`qt/aqt/reviewer.py:339`, `qt/aqt/theme.py:189-193`): the side inside `<div id="qa" dir="auto">`, in a body of class `card card<ordinal+1>`, styled by the reviewer's own rules and then the note type CSS. Anki's platform, night-mode and preference classes are not included.
    ///
    /// The document carries its own Content-Security-Policy, ahead of anything the card wrote: images only from the media base (`MediaBase::csp_source`) or `data:`, fonts likewise (a `data:` font fetches nothing), styles inline, and nothing else at all — no scripts, connections, frames, objects, audio or video, `<base>` or form targets. The card's markup is limited by the allowlists to inert elements whose only loads are the rewritten media references, links are neutralised to `#…`, and the note type CSS cannot leave its `<style>` element, so nothing in the card can make the frame fetch or navigate to anything outside the media base. Not guaranteed: that the markup is well-formed (an early `</div>` changes only styling).
    pub fn frame_document(&self, side: CardSide) -> String {
        let source = self.base.csp_source();
        format!(
            "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src {source} data:; font-src {source} data:; media-src 'none'; object-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\">\n<style>{REVIEWER_CSS}</style>\n<style>{}</style>\n</head>\n<body class=\"card card{}\">\n<div id=\"qa\" dir=\"auto\">{}</div>\n</body>\n</html>\n",
            self.css,
            u32::from(self.ordinal) + 1,
            self.side(side).html
        )
    }
}

// Refusals

/// Where a refusal was found. Content checks name the side whose rendered text (template or field) held the construct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardPart {
    Notetype,
    Question,
    Answer,
    Css,
}

impl fmt::Display for CardPart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CardPart::Notetype => "note type",
            CardPart::Question => "question",
            CardPart::Answer => "answer",
            CardPart::Css => "note type CSS",
        })
    }
}

/// Why a card cannot be rendered.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{part}: {reason}")]
pub struct Unsupported {
    pub part: CardPart,
    pub reason: UnsupportedReason,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UnsupportedReason {
    /// Something Anki would show that Shuhari does not render.
    #[error("unsupported: {0}")]
    Feature(Feature),
    /// A template Anki itself would reject, or (for an unclosed tag) render as literal text.
    #[error("broken template: {0}")]
    TemplateBroken(TemplateProblem),
    /// Anki's "front of card is blank": the question references no non-empty field (`template.rs:631-648`).
    #[error("the question references no non-empty field, so Anki would not show the card")]
    QuestionEmpty,
}

/// Filter lists are in written order, outermost first: `{{type:cloze:Text}}` has `["type", "cloze"]`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Feature {
    #[error("cloze note type")]
    NotetypeCloze,
    #[error("filter in {{{{{}:{field}}}}}", .filters.join(":"))]
    Filter { field: String, filters: Vec<String> },
    #[error("filter without a field in {{{{{}:}}}}", .filters.join(":"))]
    FilterWithoutField { filters: Vec<String> },
    #[error("special field {{{{{name}}}}}")]
    FieldSpecial { name: String },
    #[error("card-number field {{{{{name}}}}}")]
    FieldCardNumber { name: String },
    #[error("{{{{FrontSide}}}} on the question")]
    FrontSideOnQuestion,
    #[error("filter on {{{{{}:FrontSide}}}}", .filters.join(":"))]
    FrontSideFiltered { filters: Vec<String> },
    #[error("LaTeX ([latex], [$] or [$$])")]
    Latex,
    #[error("MathJax (\\(…\\) or \\[…\\]), which needs scripts")]
    MathJax,
    #[error("[anki:…] directive")]
    AnkiDirective,
    #[error("[[type:…]] answer box")]
    TypeAnswer,
    #[error("<{name}> element")]
    Element { name: String },
    #[error("{name} attribute on <{element}>")]
    Attribute { element: String, name: String },
    #[error("remote media {url:?}")]
    MediaRemote { url: String },
    #[error("media URL {url:?} with a scheme other than data:")]
    MediaScheme { url: String },
    #[error("media reference {name:?} names no file in the media folder")]
    MediaNameInvalid { name: String },
    #[error("CSS @import")]
    CssImport,
    #[error("</style in the note type CSS")]
    CssStyleClose,
    #[error("backslash escape in CSS")]
    CssEscape,
    #[error("CSS function {name}()")]
    CssFunction { name: String },
    #[error("malformed CSS url()")]
    CssUrlMalformed,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TemplateProblem {
    #[error("no field named {field:?}")]
    FieldUnknown { field: String },
    #[error("two fields named {name:?}")]
    FieldNameDuplicate { name: String },
    #[error("conditional on {field:?}, which is no field")]
    ConditionalFieldUnknown { field: String },
    #[error("{{{{#{field}}}}} or {{{{^{field}}}}} is never closed")]
    ConditionalNotClosed { field: String },
    #[error("{{{{/{field}}}}} closes nothing")]
    ConditionalNotOpen { field: String },
    #[error("{{{{/{closed}}}}} found while {{{{#{open}}}}} or {{{{^{open}}}}} is still open")]
    ConditionalMismatched { open: String, closed: String },
    #[error("a tag is opened and never closed")]
    TagUnclosed,
    #[error("conditionals are nested more than {limit} deep")]
    NestingTooDeep { limit: usize },
}

fn refuse(part: CardPart, feature: Feature) -> Unsupported {
    Unsupported {
        part,
        reason: UnsupportedReason::Feature(feature),
    }
}

fn refuse_broken(part: CardPart, problem: TemplateProblem) -> Unsupported {
    Unsupported {
        part,
        reason: UnsupportedReason::TemplateBroken(problem),
    }
}

// Rendering a card

pub fn card_render(
    source: &CardSource,
    media_base: &MediaBase,
) -> Result<CardRendered, Unsupported> {
    card_render_css(source, media_base, &css_prepare(source.css, media_base))
}

/// A note type's CSS as rendering takes it under one media base: rewritten, with the local media names it references, or the reason it cannot be shown. The same for every card of the note type, so rendering many cards prepares it once per note type (`card_render_css`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CssPrepared(Result<(String, BTreeSet<String>), Feature>);

pub fn css_prepare(css: &str, media_base: &MediaBase) -> CssPrepared {
    let mut names = BTreeSet::new();
    CssPrepared(css_note_type(css, media_base, &mut names).map(|css| (css, names)))
}

/// `card_render` with the note type's CSS prepared already (`css_prepare`, from `source.css` under `media_base`); the result is the same.
pub fn card_render_css(
    source: &CardSource,
    media_base: &MediaBase,
    css_prepared: &CssPrepared,
) -> Result<CardRendered, Unsupported> {
    if source.kind == NotetypeKind::Cloze {
        return Err(refuse(CardPart::Notetype, Feature::NotetypeCloze));
    }
    let mut fields = HashMap::new();
    for field in source.fields {
        if fields.insert(field.name, field.value).is_some() {
            return Err(refuse_broken(
                CardPart::Notetype,
                TemplateProblem::FieldNameDuplicate {
                    name: field.name.to_string(),
                },
            ));
        }
    }

    let question_nodes = template_parse(source.format_question)
        .map_err(|problem| refuse_broken(CardPart::Question, problem))?;
    let question_context = Context {
        fields: &fields,
        ordinal: source.ordinal,
        front_side: None,
        part: CardPart::Question,
    };
    let mut question_raw = String::new();
    question_context.render(&question_nodes, Some(&mut question_raw))?;
    if !question_context.renders_nonempty(&question_nodes) {
        return Err(Unsupported {
            part: CardPart::Question,
            reason: UnsupportedReason::QuestionEmpty,
        });
    }
    let question =
        side_prepare(&question_raw).map_err(|feature| refuse(CardPart::Question, feature))?;

    let answer_nodes = template_parse(source.format_answer)
        .map_err(|problem| refuse_broken(CardPart::Answer, problem))?;
    let answer_context = Context {
        fields: &fields,
        ordinal: source.ordinal,
        front_side: Some(&question.html),
        part: CardPart::Answer,
    };
    let mut answer_raw = String::new();
    answer_context.render(&answer_nodes, Some(&mut answer_raw))?;
    let answer = side_prepare(&answer_raw).map_err(|feature| refuse(CardPart::Answer, feature))?;

    let mut media = BTreeSet::new();
    let question_html = html_sanitize(&question.html, media_base, &mut media)
        .map_err(|feature| refuse(CardPart::Question, feature))?;
    let answer_html = html_sanitize(&answer.html, media_base, &mut media)
        .map_err(|feature| refuse(CardPart::Answer, feature))?;
    let css = match &css_prepared.0 {
        Ok((css, names)) => {
            media.extend(names.iter().cloned());
            css.clone()
        }
        Err(feature) => return Err(refuse(CardPart::Css, feature.clone())),
    };
    media.extend(question.sounds.iter().chain(&answer.sounds).cloned());

    Ok(CardRendered {
        question: SideRendered {
            html: question_html,
            sounds: question.sounds,
        },
        answer: SideRendered {
            html: answer_html,
            sounds: answer.sounds,
        },
        css,
        media,
        ordinal: source.ordinal,
        base: media_base.clone(),
    })
}

// The answer a card is compared by

/// A card's answer as the cards of a deck are compared by (`guessable::GuessableShare`), without rendering: the values of the note fields its answer template puts in (`{{Field}}`, with or without filters, in any branch of a conditional) and its question template does not (where `{{type:Field}}` is the box the answer is typed into, which shows no field, while `{{hint:Field}}` shows it), in the order they first appear in the answer template, each with its sounds removed, a space before each tag of an element laid out as a block (`block_tags_spaced`), HTML tags and comments removed and entities decoded as the `text:` filter does, whitespace collapsed, lowercased and NFC-normalised; the values left non-empty, joined by U+001F. `{{FrontSide}}` adds nothing, being the question; a field the answer only tests in a conditional, and a name that is no field of the note (a special field, a misspelling), are passed over. None for a cloze note type, a template that does not parse, and an answer that comes to nothing (no such field, or nothing but pictures, sounds and markup).
pub fn card_answer_key(source: &CardSource) -> Option<String> {
    if source.kind == NotetypeKind::Cloze {
        return None;
    }
    let mut question = Vec::new();
    replacement_keys(
        &template_parse(source.format_question).ok()?,
        false,
        &mut question,
    );
    let mut answer = Vec::new();
    replacement_keys(
        &template_parse(source.format_answer).ok()?,
        true,
        &mut answer,
    );
    // Sets and a map, so that the work is linear in the templates and the fields however many there are. Of two fields of one name, the first.
    let mut taken: HashSet<&str> = question.into_iter().collect();
    let mut fields: HashMap<&str, &str> = HashMap::new();
    for field in source.fields {
        fields.entry(field.name).or_insert(field.value);
    }
    let mut parts = Vec::new();
    for key in answer {
        if key == "FrontSide" || !taken.insert(key) {
            continue;
        }
        let Some(value) = fields.get(key) else {
            continue;
        };
        let (without_sounds, _, _) = sounds_extract(value);
        let text: String = html_strip(&block_tags_spaced(&without_sounds))
            .split_whitespace()
            .collect::<Vec<&str>>()
            .join(" ")
            .to_lowercase()
            .nfc()
            .collect();
        if !text.is_empty() {
            parts.push(text);
        }
    }
    (!parts.is_empty()).then(|| parts.join("\u{1f}"))
}

/// Elements a browser lays out apart from the text around them, and the line break: in an answer, words their tags stand between are different words (`one<br>two` is two), while inline tags (`<b>`, `<span>`) part none.
const ANSWER_BLOCK_ELEMENTS: [&str; 33] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "br",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "figcaption",
    "figure",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "td",
    "th",
    "tr",
    "ul",
];

/// `html` with a space before each open or close tag of `ANSWER_BLOCK_ELEMENTS` (by name, case-insensitively), for `html_strip` to take the tag and leave the space. The answer key and text for listing a card do this (`html_text_line`); rendering's `text:` filter follows Anki's, which leaves no space.
fn block_tags_spaced(html: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut copied = 0;
    for (at, _) in html.match_indices('<') {
        let rest = &html[at + 1..];
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        let name_len = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
        let name = &rest[..name_len];
        if ANSWER_BLOCK_ELEMENTS
            .iter()
            .any(|element| element.eq_ignore_ascii_case(name))
        {
            out.push_str(&html[copied..at]);
            out.push(' ');
            copied = at;
        }
    }
    if copied == 0 && out.is_empty() {
        return Cow::Borrowed(html);
    }
    out.push_str(&html[copied..]);
    Cow::Owned(out)
}

/// Whether an answer template begins with `{{FrontSide}}`, only whitespace before it; false for a template that does not parse.
pub(crate) fn template_starts_with_front_side(format_answer: &str) -> bool {
    let Ok(nodes) = template_parse(format_answer) else {
        return false;
    };
    let first = nodes
        .iter()
        .find(|node| !matches!(node, Node::Text(text) if text.trim().is_empty()));
    matches!(
        first,
        Some(Node::Replacement {
            key: "FrontSide",
            ..
        })
    )
}

/// The field names of every replacement in `nodes` that shows its field, conditionals' children included, in order. On the question (`typed` false) a `type:` filter shows no field but the box its answer is typed into; on the answer it shows the field, compared with what was typed.
fn replacement_keys<'a>(nodes: &[Node<'a>], typed: bool, out: &mut Vec<&'a str>) {
    for node in nodes {
        match node {
            Node::Text(_) => {}
            Node::Replacement { key, filters } => {
                if typed || !filters.contains(&"type") {
                    out.push(key);
                }
            }
            Node::Conditional { children, .. } => replacement_keys(children, typed, out),
        }
    }
}

// Parsing templates (`template.rs:36-252`)

const ALT_DIRECTIVE: &str = "{{=<% %>=}}";

#[derive(Debug)]
enum Node<'a> {
    /// Template text, HTML comments included.
    Text(&'a str),
    /// `filters` are in application order, innermost first.
    Replacement { key: &'a str, filters: Vec<&'a str> },
    Conditional {
        key: &'a str,
        negated: bool,
        children: Vec<Node<'a>>,
    },
}

enum Handle<'a> {
    Replacement(&'a str),
    Open { key: &'a str, negated: bool },
    Close(&'a str),
}

/// The handle's content is trimmed and loses any leading `{`, so `{{{Field}}}` reads as `{{Field}}` and a `}`; a handle shorter than two bytes is always a replacement, so `{{#}}` names the field `#` (`template.rs:153-168`).
fn handle_classify(content: &str) -> Handle<'_> {
    let content = content.trim_start_matches('{').trim();
    if content.len() < 2 {
        return Handle::Replacement(content);
    }
    if let Some(key) = content.strip_prefix('#') {
        Handle::Open {
            key: key.trim_start(),
            negated: false,
        }
    } else if let Some(key) = content.strip_prefix('^') {
        Handle::Open {
            key: key.trim_start(),
            negated: true,
        }
    } else if let Some(key) = content.strip_prefix('/') {
        Handle::Close(key.trim_start())
    } else {
        Handle::Replacement(content)
    }
}

/// How deep conditionals may nest in a template; one nested deeper is broken. Rendering walks the tree recursively, at every index build on every device, so a template nested without bound would overflow the stack there; this is far above what a person writes.
pub const TEMPLATE_NESTING_MAX: usize = 64;

/// Whether `template` nests its conditionals deeper than `TEMPLATE_NESTING_MAX`, which any build before the limit would render recursively without bound.
pub(crate) fn template_nesting_too_deep(template: &str) -> bool {
    matches!(
        template_parse(template),
        Err(TemplateProblem::NestingTooDeep { .. })
    )
}

struct Open<'a> {
    key: &'a str,
    negated: bool,
    outer: Vec<Node<'a>>,
}

fn template_parse(template: &str) -> Result<Vec<Node<'_>>, TemplateProblem> {
    // A template whose first non-blank text is the directive switches to `<% %>` for good, and loses its leading blanks and every repeat of the directive (`template.rs:136-145`).
    let (text, open_tag, close_tag) = if template.trim_start().starts_with(ALT_DIRECTIVE) {
        (
            template.trim_start().trim_start_matches(ALT_DIRECTIVE),
            "<%",
            "%>",
        )
    } else {
        (template, "{{", "}}")
    };

    let mut comment_end = Finder::new(text, "-->", false);
    let mut nodes = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut text_start = 0;
    let mut at = 0;
    while at < text.len() {
        let here = &text[at..];
        // At each position a tag is tried before a comment, and the first closing delimiter ends the tag (`template.rs:76-108`). Anki reads an unclosed tag as text; we refuse it.
        if let Some(after_open) = here.strip_prefix(open_tag) {
            let Some(length) = after_open.find(close_tag) else {
                return Err(TemplateProblem::TagUnclosed);
            };
            if text_start < at {
                nodes.push(Node::Text(&text[text_start..at]));
            }
            match handle_classify(&after_open[..length]) {
                Handle::Replacement(content) => {
                    let mut parts = content.rsplit(':');
                    let key = parts.next().unwrap_or_default();
                    nodes.push(Node::Replacement {
                        key,
                        filters: parts.collect(),
                    });
                }
                Handle::Open { key, negated } => {
                    if open.len() == TEMPLATE_NESTING_MAX {
                        return Err(TemplateProblem::NestingTooDeep {
                            limit: TEMPLATE_NESTING_MAX,
                        });
                    }
                    open.push(Open {
                        key,
                        negated,
                        outer: std::mem::take(&mut nodes),
                    });
                }
                Handle::Close(key) => match open.pop() {
                    Some(opened) if opened.key == key => {
                        let children = std::mem::replace(&mut nodes, opened.outer);
                        nodes.push(Node::Conditional {
                            key,
                            negated: opened.negated,
                            children,
                        });
                    }
                    Some(opened) => {
                        return Err(TemplateProblem::ConditionalMismatched {
                            open: opened.key.to_string(),
                            closed: key.to_string(),
                        });
                    }
                    None => {
                        return Err(TemplateProblem::ConditionalNotOpen {
                            field: key.to_string(),
                        });
                    }
                },
            }
            at += open_tag.len() + length + close_tag.len();
            text_start = at;
            continue;
        }
        // A complete HTML comment is passed over whole, so nothing inside it is a tag; it stays part of the text.
        if here.starts_with("<!--")
            && let Some(end) = comment_end.find_from(at + "<!--".len())
        {
            at = end + "-->".len();
            continue;
        }
        at += here.chars().next().map_or(1, char::len_utf8);
    }
    if let Some(opened) = open.pop() {
        return Err(TemplateProblem::ConditionalNotClosed {
            field: opened.key.to_string(),
        });
    }
    if text_start < text.len() {
        nodes.push(Node::Text(&text[text_start..]));
    }
    Ok(nodes)
}

// Rendering templates (`template.rs:407-540`)

/// What `add_special_fields` adds to every card's field map unless a note field has the name (`notetype/render.rs:159-190`). `FrontSide` is handled before field lookup.
const FIELDS_SPECIAL: [&str; 7] = [
    "Tags", "Type", "Deck", "Subdeck", "CardFlag", "Card", "CardID",
];

struct Context<'a> {
    fields: &'a HashMap<&'a str, &'a str>,
    ordinal: u16,
    /// The question text, while rendering the answer.
    front_side: Option<&'a str>,
    part: CardPart,
}

impl Context<'_> {
    /// Appends the rendering to `out`; with `out` absent, as for a false conditional's children, still refuses whatever rendering would, as Anki still reports errors there (`template.rs:492-506`).
    fn render(&self, nodes: &[Node], mut out: Option<&mut String>) -> Result<(), Unsupported> {
        for node in nodes {
            match node {
                Node::Text(text) => {
                    if let Some(out) = out.as_deref_mut() {
                        out.push_str(text);
                    }
                }
                Node::Replacement { key, filters } => {
                    let text = self.replacement(key, filters)?;
                    if let Some(out) = out.as_deref_mut() {
                        out.push_str(&text);
                    }
                }
                Node::Conditional {
                    key,
                    negated,
                    children,
                } => {
                    let shown = self.field_nonempty_for_conditional(key)? != *negated;
                    self.render(children, if shown { out.as_deref_mut() } else { None })?;
                }
            }
        }
        Ok(())
    }

    fn replacement(&self, key: &str, filters: &[&str]) -> Result<Cow<'_, str>, Unsupported> {
        let written = || filters.iter().rev().map(|f| f.to_string()).collect();
        // An empty filter name, from two colons, leaves the text alone (`template_filters.rs:93-94`).
        let applied: Vec<&str> = filters.iter().copied().filter(|f| !f.is_empty()).collect();
        // FrontSide wins over a note field of that name, and Anki drops its filters (`template.rs:423-436`).
        if key == "FrontSide" {
            if !applied.is_empty() {
                return Err(self.refuse(Feature::FrontSideFiltered { filters: written() }));
            }
            return match self.front_side {
                Some(text) => Ok(Cow::Borrowed(text)),
                None => Err(self.refuse(Feature::FrontSideOnQuestion)),
            };
        }
        if key.is_empty() && !filters.is_empty() {
            return Err(self.refuse(Feature::FilterWithoutField { filters: written() }));
        }
        let value = self.field_value(key)?;
        match applied.as_slice() {
            [] => Ok(Cow::Borrowed(value)),
            ["text"] => Ok(Cow::Owned(html_strip(value))),
            _ => Err(self.refuse(Feature::Filter {
                field: key.to_string(),
                filters: written(),
            })),
        }
    }

    fn field_value(&self, key: &str) -> Result<&str, Unsupported> {
        if let Some(value) = self.fields.get(key) {
            return Ok(value);
        }
        if FIELDS_SPECIAL.contains(&key) {
            return Err(self.refuse(Feature::FieldSpecial {
                name: key.to_string(),
            }));
        }
        // `notetype/render.rs:124-126`: the card's own number, `c<ordinal+1>`, is a field holding "1".
        if key == format!("c{}", u32::from(self.ordinal) + 1) {
            return Err(self.refuse(Feature::FieldCardNumber {
                name: key.to_string(),
            }));
        }
        Err(refuse_broken(
            self.part,
            TemplateProblem::FieldUnknown {
                field: key.to_string(),
            },
        ))
    }

    fn field_nonempty_for_conditional(&self, key: &str) -> Result<bool, Unsupported> {
        if let Some(value) = self.fields.get(key) {
            return Ok(!field_is_empty(value));
        }
        if FIELDS_SPECIAL.contains(&key) {
            return Err(self.refuse(Feature::FieldSpecial {
                name: key.to_string(),
            }));
        }
        // `template.rs:906-909`: any `c<number>` is a valid conditional (the number parsed as Rust parses a u32, so `c+1` counts).
        if key
            .strip_prefix('c')
            .is_some_and(|n| n.parse::<u32>().is_ok())
        {
            return Err(self.refuse(Feature::FieldCardNumber {
                name: key.to_string(),
            }));
        }
        Err(refuse_broken(
            self.part,
            TemplateProblem::ConditionalFieldUnknown {
                field: key.to_string(),
            },
        ))
    }

    /// Anki's empty-question rule (`template.rs:324-361`, with negated conditionals checked): template text never counts, a replacement counts if its field is non-empty whatever its filters, and a conditional counts through its children when it would show them.
    fn renders_nonempty(&self, nodes: &[Node]) -> bool {
        nodes.iter().any(|node| match node {
            Node::Text(_) => false,
            Node::Replacement { key, .. } => self.field_nonempty(key),
            Node::Conditional {
                key,
                negated,
                children,
            } => self.field_nonempty(key) != *negated && self.renders_nonempty(children),
        })
    }

    fn field_nonempty(&self, key: &str) -> bool {
        self.fields
            .get(key)
            .is_some_and(|value| !field_is_empty(value))
    }

    fn refuse(&self, feature: Feature) -> Unsupported {
        refuse(self.part, feature)
    }
}

/// Anki's `field_is_empty` (`template.rs:542-557`): nothing but ASCII whitespace and `<br>`/`<div>` open or close tags, case-insensitive, with at most one space and one `/` before the `>`. `&nbsp;` and U+00A0 count as content.
fn field_is_empty(value: &str) -> bool {
    let mut rest = value.as_bytes();
    loop {
        match rest.first() {
            None => return true,
            Some(b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') => rest = &rest[1..],
            Some(b'<') => match empty_tag_length(rest) {
                Some(length) => rest = &rest[length..],
                None => return false,
            },
            Some(_) => return false,
        }
    }
}

fn empty_tag_length(tag: &[u8]) -> Option<usize> {
    let mut at = 1;
    if tag.get(at) == Some(&b'/') {
        at += 1;
    }
    let name = &tag[at..];
    at += if bytes_start_ignore_case(name, b"br") {
        2
    } else if bytes_start_ignore_case(name, b"div") {
        3
    } else {
        return None;
    };
    if tag.get(at) == Some(&b' ') {
        at += 1;
    }
    if tag.get(at) == Some(&b'/') {
        at += 1;
    }
    (tag.get(at) == Some(&b'>')).then_some(at + 1)
}

// The `text:` filter (`text.rs:81-90`, `227-245`)

/// HTML as plain text on one line, for listing a card: a space put where a block tag or a line break stood (`block_tags_spaced`), so that two lines read as two words, then its markup removed as the `text:` filter removes it, whitespace collapsed to single spaces.
pub(crate) fn html_text_line(html: &str) -> String {
    html_strip(&block_tags_spaced(html))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Removes, at each `<` in turn, the first of: a complete comment, a `<style…>…</style>` or `<script…>…</script>` element (the name matched as a prefix, case-insensitively), or anything up to the next `>`; a `<` with no `>` after it stays. Then decodes entities.
fn html_strip(html: &str) -> String {
    let mut tag_end = Finder::new(html, ">", false);
    let mut comment_end = Finder::new(html, "-->", false);
    let mut style_end = Finder::new(html, "</style>", true);
    let mut script_end = Finder::new(html, "</script>", true);
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while let Some(found) = html[at..].find('<') {
        let lt = at + found;
        out.push_str(&html[at..lt]);
        // Every alternative ends in `>`, so with none left the rest is text.
        let Some(gt) = tag_end.find_from(lt + 1) else {
            at = lt;
            break;
        };
        let after = &html[lt + 1..];
        at = if after.starts_with("!--")
            && let Some(end) = comment_end.find_from(lt + "<!--".len())
        {
            end + "-->".len()
        } else if str_starts_ignore_case(after, "style")
            && let Some(end) = style_end.find_from(gt + 1)
        {
            end + "</style>".len()
        } else if str_starts_ignore_case(after, "script")
            && let Some(end) = script_end.find_from(gt + 1)
        {
            end + "</script>".len()
        } else {
            gt + 1
        };
    }
    out.push_str(&html[at..]);
    entities_decode(&out).into_owned()
}

/// Anki decodes with `htmlescape::decode_html`, which knows only HTML 4's named entities (not `&apos;`) and fails on any unknown or unterminated entity; on failure the text is kept exactly as it was, and on success U+00A0 becomes a plain space (`text.rs:235-245`).
fn entities_decode(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    match htmlescape::decode_html(text) {
        Ok(decoded) => Cow::Owned(decoded.replace('\u{a0}', " ")),
        Err(_) => Cow::Borrowed(text),
    }
}

// Text checks and sounds

struct SidePrepared {
    /// The rendered text with sounds removed, still to be tokenised.
    html: String,
    sounds: Vec<String>,
}

fn side_prepare(raw: &str) -> Result<SidePrepared, Feature> {
    let (html, checked, sounds) = sounds_extract(raw);
    text_check(&checked)?;
    for sound in &sounds {
        sound_check(sound)?;
    }
    Ok(SidePrepared { html, sounds })
}

/// Stands for a sound in the text the checks see, as Anki's play tag does when its LaTeX pass runs (`pylib/anki/latex.py:68-74` runs after `extract_av_tags`).
const SOUND_PLACEHOLDER: char = '\u{fffc}';

/// Removes every `[sound:name]` (a name of at least one character, ending at the first `]`, `card_rendering/parser.rs:108-116`) and returns the text without them, the text with a placeholder for each, and the names, entity-decoded (`writer.rs:150-157`) and NFC-normalised, in order.
fn sounds_extract(raw: &str) -> (String, String, Vec<String>) {
    const OPEN: &str = "[sound:";
    let mut html = String::with_capacity(raw.len());
    let mut checked = String::with_capacity(raw.len());
    let mut sounds = Vec::new();
    let mut rest = raw;
    while let Some(at) = rest.find(OPEN) {
        let after = &rest[at + OPEN.len()..];
        match after.find(']') {
            // No `]` follows, so no later tag can close either.
            None => break,
            Some(0) => {
                html.push_str(&rest[..at + 1]);
                checked.push_str(&rest[..at + 1]);
                rest = &rest[at + 1..];
            }
            Some(length) => {
                html.push_str(&rest[..at]);
                checked.push_str(&rest[..at]);
                checked.push(SOUND_PLACEHOLDER);
                sounds.push(entities_decode(&after[..length]).nfc().collect());
                rest = &after[length + 1..];
            }
        }
    }
    html.push_str(rest);
    checked.push_str(rest);
    (html, checked, sounds)
}

/// A sound is played from the media folder by name, so it must be a media name; Anki would also stream a URL.
fn sound_check(name: &str) -> Result<(), Feature> {
    if url_scheme(name).is_some_and(|scheme| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    }) {
        return Err(Feature::MediaRemote {
            url: name.to_string(),
        });
    }
    if !media_name_valid(name) {
        return Err(Feature::MediaNameInvalid {
            name: name.to_string(),
        });
    }
    Ok(())
}

/// Refuses what Anki or its reviewer would process after rendering. These see HTML comments too, so a commented-out construct is refused as well.
fn text_check(text: &str) -> Result<(), Feature> {
    if latex_present(text) {
        return Err(Feature::Latex);
    }
    if mathjax_present(text) {
        return Err(Feature::MathJax);
    }
    // Anki parses `[anki:tts …]…[/anki:tts]` into speech (`card_rendering/parser.rs:118-195`) and the reviewer turns `[anki:play:…]` into play buttons.
    if text.contains("[anki:") {
        return Err(Feature::AnkiDirective);
    }
    // `qt/aqt/reviewer.py` `typeAnsFilter` replaces `[[type:…]]` with an answer box.
    if text.contains("[[type:") {
        return Err(Feature::TypeAnswer);
    }
    Ok(())
}

/// `latex.rs:14-24`: an opening marker, at least one character, then its closing marker, case-insensitively and across lines.
fn latex_present(text: &str) -> bool {
    [("[latex]", "[/latex]"), ("[$]", "[/$]"), ("[$$]", "[/$$]")]
        .into_iter()
        .any(|(open, close)| {
            str_find_ignore_case(text, open).is_some_and(|at| {
                let body = &text[at + open.len()..];
                body.chars().next().is_some_and(|first| {
                    str_find_ignore_case(&body[first.len_utf8()..], close).is_some()
                })
            })
        })
}

/// `ts/reviewer/index.ts:46`: the reviewer loads MathJax when the card holds `\(…\)` or `\[…\]`, possibly empty.
fn mathjax_present(text: &str) -> bool {
    [(r"\(", r"\)"), (r"\[", r"\]")]
        .into_iter()
        .any(|(open, close)| {
            text.find(open)
                .is_some_and(|at| text[at + open.len()..].contains(close))
        })
}

// HTML: one tokenizer pass, allowlists, re-serialisation

/// Inert formatting and structure: what Anki's editor produces and what a card needs to lay out text, tables, lists and images, and nothing that loads, runs, embeds, takes input or changes how the rest is parsed (`style` switches the tokenizer to raw text, which this pass follows).
const ELEMENTS_ALLOWED: [&str; 75] = [
    "a",
    "abbr",
    "address",
    "article",
    "aside",
    "b",
    "bdi",
    "bdo",
    "big",
    "blockquote",
    "br",
    "caption",
    "center",
    "cite",
    "code",
    "col",
    "colgroup",
    "dd",
    "del",
    "details",
    "dfn",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "font",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "main",
    "mark",
    "nav",
    "ol",
    "p",
    "pre",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "section",
    "small",
    "span",
    "strike",
    "strong",
    "style",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "tt",
    "u",
    "ul",
    "var",
    "wbr",
];

const ATTRIBUTES_GLOBAL: [&str; 6] = ["class", "dir", "id", "lang", "style", "title"];

/// Whether an element may appear in rendered card HTML.
pub fn html_element_allowed(element: &str) -> bool {
    ELEMENTS_ALLOWED.contains(&element)
}

/// Whether an attribute may appear on an allowed element: the global presentation attributes, `data-*` (inert unless CSS selects on it, so kept), and per element the presentational HTML 4 attributes browsers still honour, plus `img src` and `a href`, which are rewritten.
pub fn html_attribute_allowed(element: &str, attribute: &str) -> bool {
    if ATTRIBUTES_GLOBAL.contains(&attribute) || attribute_is_data(attribute) {
        return true;
    }
    let specific: &[&str] = match element {
        "a" => &["href"],
        "caption" | "div" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => &["align"],
        "col" | "colgroup" => &["align", "span", "valign", "width"],
        "details" => &["open"],
        "font" => &["color", "face", "size"],
        "hr" => &["align", "color", "noshade", "size", "width"],
        "img" => &["align", "alt", "border", "height", "src", "width"],
        "li" => &["type", "value"],
        "ol" => &["reversed", "start", "type"],
        "style" => &["media", "type"],
        "table" => &[
            "align",
            "bgcolor",
            "border",
            "cellpadding",
            "cellspacing",
            "height",
            "width",
        ],
        "tbody" | "thead" | "tfoot" => &["align", "valign"],
        "td" | "th" => &[
            "align", "bgcolor", "colspan", "height", "nowrap", "rowspan", "valign", "width",
        ],
        "tr" => &["align", "bgcolor", "height", "valign"],
        "ul" => &["type"],
        _ => &[],
    };
    specific.contains(&attribute)
}

fn attribute_is_data(attribute: &str) -> bool {
    attribute.strip_prefix("data-").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
    })
}

/// Tokenises `html` as a browser would (switching to raw text after `<style>`; every other element that switches the tokenizer's state is refused), refuses whatever is outside the allowlists, rewrites media references, and serialises the tokens again: text and attribute values escaped, attributes double-quoted, comments and doctypes dropped (neither is displayed), end-tag attributes and self-closing slashes dropped (browsers ignore both on HTML elements).
fn html_sanitize(
    html: &str,
    base: &MediaBase,
    names: &mut BTreeSet<String>,
) -> Result<String, Feature> {
    let mut emitter = DefaultEmitter::default();
    emitter.naively_switch_states(true);
    let mut out = String::with_capacity(html.len());
    let mut style_open = false;
    for token in Tokenizer::new_with_emitter(html, emitter) {
        let token = match token {
            Ok(token) => token,
            Err(never) => match never {},
        };
        match token {
            Token::StartTag(tag) => {
                let element = html_string(&tag.name);
                if !html_element_allowed(&element) {
                    return Err(Feature::Element { name: element });
                }
                out.push('<');
                out.push_str(&element);
                for (name, value) in &tag.attributes {
                    let name = html_string(name);
                    let value = html_string(&value.value);
                    let value = attribute_value(&element, &name, &value, base, names)?;
                    out.push(' ');
                    out.push_str(&name);
                    out.push_str("=\"");
                    attribute_escape_into(&mut out, &value);
                    out.push('"');
                }
                out.push('>');
                style_open = element == "style";
            }
            Token::EndTag(tag) => {
                let element = html_string(&tag.name);
                if !html_element_allowed(&element) {
                    return Err(Feature::Element { name: element });
                }
                out.push_str("</");
                out.push_str(&element);
                out.push('>');
                style_open = false;
            }
            Token::String(text) => {
                let text = html_string(&text.value);
                if style_open {
                    // Raw text: it cannot hold `</style`, which would have ended it, and the rewrite adds none.
                    out.push_str(&css_rewrite(&text, base, names)?);
                } else {
                    text_escape_into(&mut out, &text);
                }
            }
            Token::Comment(_) | Token::Doctype(_) | Token::Error(_) => {}
        }
    }
    Ok(out)
}

fn html_string(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("the tokenizer turns UTF-8 input into UTF-8 tokens")
}

fn attribute_value<'a>(
    element: &str,
    name: &str,
    value: &'a str,
    base: &MediaBase,
    names: &mut BTreeSet<String>,
) -> Result<Cow<'a, str>, Feature> {
    if !html_attribute_allowed(element, name) {
        return Err(Feature::Attribute {
            element: element.to_string(),
            name: name.to_string(),
        });
    }
    Ok(match (element, name) {
        (_, "style") => Cow::Owned(css_rewrite(value, base, names)?),
        ("img", "src") => match media_reference(value, false)? {
            Reference::Local(name) => {
                let url = base.url(&name);
                names.insert(name);
                Cow::Owned(url)
            }
            Reference::Kept => Cow::Borrowed(value),
        },
        // Following a link would load it into the frame, so only a link within the card keeps its target.
        ("a", "href") => {
            if value
                .trim_start_matches(|c: char| c <= ' ')
                .starts_with('#')
            {
                Cow::Borrowed(value)
            } else {
                Cow::Borrowed("#")
            }
        }
        _ => Cow::Borrowed(value),
    })
}

fn text_escape_into(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // Browsers drop NUL from body text.
            '\0' => {}
            _ => out.push(c),
        }
    }
}

fn attribute_escape_into(out: &mut String, value: &str) {
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

// Media references

enum Reference {
    Local(String),
    /// A `data:` URL, or in CSS a fragment reference; it fetches nothing and stays as written.
    Kept,
}

/// Resolves an already entity-decoded `src` or CSS `url()` value as a browser would against Anki's media folder, which Anki serves at the root of its media server. The URL parser strips surrounding C0 controls and spaces and removes every tab and newline; a query or fragment is not part of the path; the server percent-decodes the path once, and the result, NFC-normalised, is the file name. Remote and other absolute URLs, absolute paths and anything that is not a single file name are refused.
fn media_reference(value: &str, fragment_allowed: bool) -> Result<Reference, Feature> {
    let url: String = value
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let invalid = |name: &str| Feature::MediaNameInvalid {
        name: name.to_string(),
    };
    if url.is_empty() {
        return Err(invalid(""));
    }
    if url.starts_with('#') {
        return if fragment_allowed {
            Ok(Reference::Kept)
        } else {
            Err(invalid(&url))
        };
    }
    // Against an http base, `\` is a `/`, so `//host` and `\\host` both name another host.
    let mut leading = url.chars();
    if matches!(leading.next(), Some('/' | '\\')) && matches!(leading.next(), Some('/' | '\\')) {
        return Err(Feature::MediaRemote { url });
    }
    if let Some(scheme) = url_scheme(&url) {
        return if scheme.eq_ignore_ascii_case("data") {
            Ok(Reference::Kept)
        } else if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
            Err(Feature::MediaRemote { url })
        } else {
            Err(Feature::MediaScheme { url })
        };
    }
    let path = &url[..url.find(['?', '#']).unwrap_or(url.len())];
    if path.contains(['/', '\\']) {
        return Err(invalid(&url));
    }
    let Ok(name) = percent_decode_str(path).decode_utf8() else {
        return Err(invalid(&url));
    };
    if !media_name_valid(&name) {
        return Err(invalid(&url));
    }
    Ok(Reference::Local(name.nfc().collect()))
}

// CSS

/// The note type CSS goes into the frame's own `<style>` element, so it must not end it.
fn css_note_type(
    css: &str,
    base: &MediaBase,
    names: &mut BTreeSet<String>,
) -> Result<String, Feature> {
    if str_find_ignore_case(css, "</style").is_some() {
        return Err(Feature::CssStyleClose);
    }
    css_rewrite(css, base, names)
}

/// Functions whose arguments are, or may hold, URLs that `url()` handling would not see: `image-set()` takes bare strings as URLs.
const CSS_FUNCTIONS_REFUSED: [&str; 9] = [
    "-moz-element",
    "-webkit-cross-fade",
    "-webkit-image-set",
    "cross-fade",
    "element",
    "image",
    "image-set",
    "paint",
    "src",
];

/// Tokenises CSS far enough to find everything that can fetch, following CSS Syntax 3: comments and strings are passed over whole; an identifier run directly followed by `(` is a function, and `url(` is resolved like an image source (local names rewritten to `url(<media URL>)`, `data:` and `#fragment` kept, anything else refused); `@import` and the functions above are refused. A backslash anywhere is refused, so no escape can spell any of these differently (`u\72l(`, `@\69mport`).
fn css_rewrite(
    css: &str,
    base: &MediaBase,
    names: &mut BTreeSet<String>,
) -> Result<String, Feature> {
    if css.contains('\\') {
        return Err(Feature::CssEscape);
    }
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut copied = 0;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = css[at + 2..]
                    .find("*/")
                    .map_or(css.len(), |end| at + 2 + end + 2);
            }
            quote @ (b'"' | b'\'') => at = css_string_end(bytes, at + 1, quote),
            b'@' => {
                let end = css_ident_end(bytes, at + 1);
                if css[at + 1..end].eq_ignore_ascii_case("import") {
                    return Err(Feature::CssImport);
                }
                at = end;
            }
            b'#' => at = css_ident_end(bytes, at + 1),
            byte if css_ident_byte(byte) => {
                let end = css_ident_end(bytes, at);
                if bytes.get(end) == Some(&b'(') {
                    let function = css[at..end].to_ascii_lowercase();
                    if function == "url" {
                        let (url_end, argument) = css_url_argument(bytes, end + 1)?;
                        if let Reference::Local(name) = media_reference(&css[argument], true)? {
                            out.push_str(&css[copied..at]);
                            out.push_str("url(");
                            out.push_str(&base.url(&name));
                            out.push(')');
                            names.insert(name);
                            copied = url_end;
                        }
                        at = url_end;
                        continue;
                    }
                    if CSS_FUNCTIONS_REFUSED.contains(&function.as_str()) {
                        return Err(Feature::CssFunction { name: function });
                    }
                }
                at = end;
            }
            _ => at += 1,
        }
    }
    out.push_str(&css[copied..]);
    Ok(out)
}

/// Identifier bytes; every non-ASCII byte counts, so runs end on ASCII and thus on character boundaries.
fn css_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-' || byte >= 0x80
}

fn css_ident_end(bytes: &[u8], from: usize) -> usize {
    from + bytes[from..]
        .iter()
        .take_while(|b| css_ident_byte(**b))
        .count()
}

fn css_newline(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r' | b'\x0c')
}

fn css_whitespace(byte: u8) -> bool {
    byte == b' ' || byte == b'\t' || css_newline(byte)
}

/// The position after a string whose content starts at `from`: after its closing quote, or before the newline or end that leaves it unterminated.
fn css_string_end(bytes: &[u8], from: usize, quote: u8) -> usize {
    match bytes[from..]
        .iter()
        .position(|&b| b == quote || css_newline(b))
    {
        Some(offset) if bytes[from + offset] == quote => from + offset + 1,
        Some(offset) => from + offset,
        None => bytes.len(),
    }
}

/// Parses what follows `url(`: a quoted string or an unquoted URL, optionally surrounded by whitespace, then `)`. Returns the position after the `)` and the argument's range. Anything a browser would read as a bad URL, or as a function with more than one argument, is refused.
fn css_url_argument(bytes: &[u8], from: usize) -> Result<(usize, Range<usize>), Feature> {
    let skip_whitespace = |mut at: usize| {
        while bytes.get(at).is_some_and(|&b| css_whitespace(b)) {
            at += 1;
        }
        at
    };
    let start = skip_whitespace(from);
    match bytes.get(start) {
        Some(&quote @ (b'"' | b'\'')) => {
            let content = start + 1;
            let offset = bytes[content..]
                .iter()
                .position(|&b| b == quote || css_newline(b))
                .ok_or(Feature::CssUrlMalformed)?;
            if bytes[content + offset] != quote {
                return Err(Feature::CssUrlMalformed);
            }
            let close = skip_whitespace(content + offset + 1);
            if bytes.get(close) != Some(&b')') {
                return Err(Feature::CssUrlMalformed);
            }
            Ok((close + 1, content..content + offset))
        }
        _ => {
            let mut at = start;
            loop {
                match bytes.get(at) {
                    Some(b')') => return Ok((at + 1, start..at)),
                    Some(&b) if css_whitespace(b) => {
                        let close = skip_whitespace(at);
                        return if bytes.get(close) == Some(&b')') {
                            Ok((close + 1, start..at))
                        } else {
                            Err(Feature::CssUrlMalformed)
                        };
                    }
                    Some(&b)
                        if b == b'"'
                            || b == b'\''
                            || b == b'('
                            || b < 0x09
                            || b == 0x0b
                            || (0x0e..0x20).contains(&b)
                            || b == 0x7f =>
                    {
                        return Err(Feature::CssUrlMalformed);
                    }
                    Some(_) => at += 1,
                    None => return Err(Feature::CssUrlMalformed),
                }
            }
        }
    }
}

// Searching

/// Repeated searches for one needle in one text, from increasing positions, in linear total time: a search that found nothing, or found a match not yet passed, answers every later search from it.
struct Finder<'a> {
    text: &'a str,
    needle: &'static str,
    ignore_case: bool,
    /// The last search: where it started and what it found.
    last: Option<(usize, Option<usize>)>,
}

impl<'a> Finder<'a> {
    fn new(text: &'a str, needle: &'static str, ignore_case: bool) -> Finder<'a> {
        Finder {
            text,
            needle,
            ignore_case,
            last: None,
        }
    }

    fn find_from(&mut self, from: usize) -> Option<usize> {
        if let Some((searched_from, found)) = self.last
            && searched_from <= from
        {
            match found {
                None => return None,
                Some(at) if at >= from => return Some(at),
                Some(_) => {}
            }
        }
        let rest = &self.text[from..];
        let found = if self.ignore_case {
            str_find_ignore_case(rest, self.needle)
        } else {
            rest.find(self.needle)
        }
        .map(|at| from + at);
        self.last = Some((from, found));
        found
    }
}

// ASCII case-insensitive matching. Anki's regexes are Unicode case-insensitive, which differs only for the long s (ſ) and the Kelvin sign in these ASCII patterns.

fn bytes_start_ignore_case(text: &[u8], prefix: &[u8]) -> bool {
    text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn str_starts_ignore_case(text: &str, prefix: &str) -> bool {
    bytes_start_ignore_case(text.as_bytes(), prefix.as_bytes())
}

/// The byte offset of the first match of an ASCII `needle`; such a match always starts on a character boundary.
fn str_find_ignore_case(text: &str, needle: &str) -> Option<usize> {
    text.as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}
