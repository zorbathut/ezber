//! Rendering Anki cards: the adapter from a collection's rows to `template::CardSource`, and the renderability and media references of every card of a collection.

use std::collections::{BTreeSet, HashMap};

use crate::anki_read::{AnkiCard, AnkiContent, AnkiNote, AnkiNotetype, AnkiNotetypeKind};
use crate::template::{
    CardRendered, CardSource, Field, MediaBase, NotetypeKind, Unsupported, card_render,
};

/// The base `anki_cards_render` renders under: only the media names matter there, never the URLs.
const MEDIA_BASE_LISTING: &str = "ezber-listing:/";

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

pub fn anki_cards_render(content: &AnkiContent) -> AnkiCardsRendered {
    let base = MediaBase::new(MEDIA_BASE_LISTING).expect("the listing base is a valid media base");
    let notes: HashMap<i64, &AnkiNote> = content.notes.iter().map(|note| (note.id, note)).collect();
    let notetypes: HashMap<i64, &AnkiNotetype> = content
        .notetypes
        .iter()
        .map(|notetype| (notetype.id, notetype))
        .collect();
    let mut unsupported = Vec::new();
    let mut media = BTreeSet::new();
    for card in &content.cards {
        let note = notes.get(&card.nid).copied();
        let notetype = note.and_then(|note| notetypes.get(&note.mid).copied());
        match anki_card_render(card, note, notetype, &base) {
            Ok(rendered) => media.extend(rendered.media().iter().cloned()),
            Err(reason) => unsupported.push((card.id, reason)),
        }
    }
    AnkiCardsRendered { unsupported, media }
}
