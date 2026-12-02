//! Rendering Anki cards: the adapter from a collection's rows to `template::CardSource`, the renderability and media references of every card of a collection, and how each card's answer stands in its deck.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::anki_read::{AnkiCard, AnkiContent, AnkiNote, AnkiNotetype, AnkiNotetypeKind};
use crate::guessable::GuessableShare;
use crate::template::{
    CardRendered, CardSource, CssPrepared, Field, MediaBase, NotetypeKind, Unsupported,
    card_answer_key, card_render, card_render_css, css_prepare, html_text_line,
    template_starts_with_front_side,
};

/// The base `anki_cards_render` renders under: only the media names matter there, never the URLs.
const MEDIA_BASE_LISTING: &str = "shuhari-listing:/";

/// Why a card cannot be shown: the renderer refuses it, or the collection does not hold what rendering it needs.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CardUnsupported {
    #[error("{0}")]
    Render(Unsupported),
    #[error("its note {note_id} is not in the collection")]
    NoteMissing { note_id: i64 },
    #[error("its note type {notetype_id} is not in the collection")]
    NotetypeMissing { notetype_id: i64 },
    #[error("its note type has no template {ord}")]
    TemplateMissing { ord: i64 },
    #[error("its note has {found} fields where its note type has {expected}")]
    FieldCount { expected: usize, found: usize },
}

/// Renders one card from its note and note type, as found (or not) in the same collection.
pub fn anki_card_render(
    card: &AnkiCard,
    note: Option<&AnkiNote>,
    notetype: Option<&AnkiNotetype>,
    media_base: &MediaBase,
) -> Result<CardRendered, CardUnsupported> {
    anki_card_source(card, note, notetype, |source| {
        card_render(source, media_base)
    })?
    .map_err(CardUnsupported::Render)
}

/// Gives `with` the `CardSource` of `card` from its note and note type, as found (or not) in the same collection; why there is none, if not.
fn anki_card_source<T>(
    card: &AnkiCard,
    note: Option<&AnkiNote>,
    notetype: Option<&AnkiNotetype>,
    with: impl FnOnce(&CardSource) -> T,
) -> Result<T, CardUnsupported> {
    let note = note.ok_or(CardUnsupported::NoteMissing { note_id: card.nid })?;
    let notetype = notetype.ok_or(CardUnsupported::NotetypeMissing {
        notetype_id: note.mid,
    })?;
    if note.fields.len() != notetype.fields.len() {
        return Err(CardUnsupported::FieldCount {
            expected: notetype.fields.len(),
            found: note.fields.len(),
        });
    }
    // A cloze note type has one template for all its cards, whose ordinal is the cloze number; the renderer refuses cloze before using either.
    let template = match notetype.kind {
        AnkiNotetypeKind::Normal => notetype.templates.iter().find(|t| t.ord == card.ord),
        AnkiNotetypeKind::Cloze => notetype.templates.first(),
    }
    .ok_or(CardUnsupported::TemplateMissing { ord: card.ord })?;
    let ordinal =
        u16::try_from(card.ord).map_err(|_| CardUnsupported::TemplateMissing { ord: card.ord })?;
    let fields: Vec<Field> = notetype
        .fields
        .iter()
        .zip(&note.fields)
        .map(|(field, value)| Field {
            name: &field.name,
            value,
        })
        .collect();
    let source = CardSource {
        kind: match notetype.kind {
            AnkiNotetypeKind::Normal => NotetypeKind::Standard,
            AnkiNotetypeKind::Cloze => NotetypeKind::Cloze,
        },
        fields: &fields,
        format_question: &template.q_format,
        format_answer: &template.a_format,
        css: &notetype.css,
        ordinal,
    };
    Ok(with(&source))
}

/// What rendering every card of a collection found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnkiCardsRendered {
    /// Cards that cannot be shown, by id.
    pub unsupported: Vec<(i64, CardUnsupported)>,
    /// Every local media name the renderable cards reference (`CardRendered::media`: both sides, CSS and sounds). An unsupported card's references are unknown, since rendering stops at the refusal.
    pub media: BTreeSet<String>,
}

/// Renders many cards under the listing base, preparing each note type's CSS once (`template::css_prepare`): CSS is processed in time linear in its length, and rendering it again for every card of a note type would multiply that by the cards.
pub(crate) struct AnkiListingRenderer {
    base: MediaBase,
    css: HashMap<i64, CssPrepared>,
}

impl AnkiListingRenderer {
    pub(crate) fn new() -> AnkiListingRenderer {
        AnkiListingRenderer {
            base: MediaBase::new(MEDIA_BASE_LISTING)
                .expect("the listing base is a valid media base"),
            css: HashMap::new(),
        }
    }

    /// `anki_card_render` under the listing base.
    pub(crate) fn render(
        &mut self,
        card: &AnkiCard,
        note: Option<&AnkiNote>,
        notetype: Option<&AnkiNotetype>,
    ) -> Result<CardRendered, CardUnsupported> {
        let base = &self.base;
        let css = match notetype {
            Some(notetype) => Some(
                &*self
                    .css
                    .entry(notetype.id)
                    .or_insert_with(|| css_prepare(&notetype.css, base)),
            ),
            None => None,
        };
        anki_card_source(card, note, notetype, |source| match css {
            Some(css) => card_render_css(source, base, css),
            None => card_render(source, base),
        })?
        .map_err(CardUnsupported::Render)
    }
}

impl AnkiListingRenderer {
    /// A card's question as plain text on one line, for listing the card: the rendered question with its markup removed (`template::html_text_line`); when that leaves nothing (a question that is a picture), or the card cannot be rendered, the note's sort field `sort_field` so, and failing that its first field with any text; empty when nothing has any.
    pub(crate) fn question_text(
        &mut self,
        card: &AnkiCard,
        note: Option<&AnkiNote>,
        notetype: Option<&AnkiNotetype>,
        sort_field: Option<&str>,
    ) -> String {
        let rendered = self.render(card, note, notetype).ok();
        question_text_of(rendered.as_ref(), note, sort_field)
    }

    /// A card's question (`question_text`, with no sort field) and answer as plain text on one line each, rendering it once. The answer is the rendered answer's text, from which the question's is taken off the front when the card's answer template begins with `{{FrontSide}}` and the text starts with the question's followed by a space (a word boundary: what follows is not the rest of a word the question began) and more; otherwise all of it, which may repeat the question but never loses text. Empty for a card that cannot be rendered.
    pub(crate) fn texts(
        &mut self,
        card: &AnkiCard,
        note: Option<&AnkiNote>,
        notetype: Option<&AnkiNotetype>,
    ) -> (String, String) {
        let rendered = self.render(card, note, notetype).ok();
        let question = question_text_of(rendered.as_ref(), note, None);
        let Some(rendered) = rendered else {
            return (question, String::new());
        };
        let answer = html_text_line(rendered.answer().html());
        let shown = html_text_line(rendered.question().html());
        // The card rendered, so it has a source.
        let front_side = anki_card_source(card, note, notetype, |source| {
            template_starts_with_front_side(source.format_answer)
        })
        .unwrap_or(false);
        let rest = answer
            .strip_prefix(shown.as_str())
            .filter(|rest| front_side && !shown.is_empty() && rest.starts_with(' '))
            .map(str::trim)
            .filter(|rest| !rest.is_empty());
        let answer = match rest {
            Some(rest) => rest.to_string(),
            None => answer,
        };
        (question, answer)
    }
}

fn question_text_of(
    rendered: Option<&CardRendered>,
    note: Option<&AnkiNote>,
    sort_field: Option<&str>,
) -> String {
    if let Some(rendered) = rendered {
        let text = html_text_line(rendered.question().html());
        if !text.is_empty() {
            return text;
        }
    }
    sort_field
        .into_iter()
        .chain(
            note.into_iter()
                .flat_map(|note| note.fields.iter().map(String::as_str)),
        )
        .map(html_text_line)
        .find(|text| !text.is_empty())
        .unwrap_or_default()
}

pub fn anki_cards_render(content: &AnkiContent) -> AnkiCardsRendered {
    let notes: HashMap<i64, &AnkiNote> = content.notes.iter().map(|note| (note.id, note)).collect();
    let notetypes: HashMap<i64, &AnkiNotetype> = content
        .notetypes
        .iter()
        .map(|notetype| (notetype.id, notetype))
        .collect();
    let mut renderer = AnkiListingRenderer::new();
    let mut unsupported = Vec::new();
    let mut media = BTreeSet::new();
    for card in &content.cards {
        let note = notes.get(&card.nid).copied();
        let notetype = note.and_then(|note| notetypes.get(&note.mid).copied());
        match renderer.render(card, note, notetype) {
            Ok(rendered) => media.extend(rendered.media().iter().cloned()),
            Err(reason) => unsupported.push((card.id, reason)),
        }
    }
    AnkiCardsRendered { unsupported, media }
}

/// How the answer of each card of a collection that has one (`template::card_answer_key`) stands in its home deck (`guessable::GuessableShare`), by card id. Every card of the deck with an answer counts, whatever its history, its suspension or whether it can be rendered; a card whose note or note type is missing has no answer.
pub fn anki_answer_shares(content: &AnkiContent) -> BTreeMap<i64, GuessableShare> {
    let notes: HashMap<i64, &AnkiNote> = content.notes.iter().map(|note| (note.id, note)).collect();
    let notetypes: HashMap<i64, &AnkiNotetype> = content
        .notetypes
        .iter()
        .map(|notetype| (notetype.id, notetype))
        .collect();
    // Each deck's cards with an answer, and how many have each answer.
    let mut decks: HashMap<i64, (u64, HashMap<String, u64>)> = HashMap::new();
    let mut answers = Vec::new();
    for card in &content.cards {
        let note = notes.get(&card.nid).copied();
        let notetype = note.and_then(|note| notetypes.get(&note.mid).copied());
        // A card that cannot be made into a source has no answer to compare, as one whose answer comes to nothing.
        if let Ok(Some(answer)) = anki_card_source(card, note, notetype, card_answer_key) {
            let deck = decks.entry(card.deck_home()).or_default();
            deck.0 += 1;
            *deck.1.entry(answer.clone()).or_default() += 1;
            answers.push((card.id, card.deck_home(), answer));
        }
    }
    answers
        .into_iter()
        .map(|(card_id, deck_id, answer)| {
            let (deck_answered, counts) = &decks[&deck_id];
            (
                card_id,
                GuessableShare {
                    answer_cards: counts[&answer],
                    deck_answered: *deck_answered,
                },
            )
        })
        .collect()
}
