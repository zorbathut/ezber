//! The scenes the app's self-drive scripts run on (`app/src/selfdrive.ts`), written on request. For `stage4`: the review deck of the core's tests (a learned card due, two new cards, a suspended one) with one more new card, so that a card never shown is on offer where the script needs a question at once. For `indicator`: the same with 40 more learned cards, all long overdue, so that the indicator's reference rate is known and it is time to work now.

use ezber_core::test_support::{
    AnkiFixture, PackageFixture, card_turkish, note_basic, turkish_export,
};

/// The fourth card of the Turkish deck: new, after the other two in Anki's order.
const SCENE_CARD_NEW_LAST: i64 = 1_710_000_000_007;

fn selfdrive_scene() -> AnkiFixture {
    selfdrive_scene_on(AnkiFixture::review_deck())
}

fn selfdrive_scene_on(mut fixture: AnkiFixture) -> AnkiFixture {
    fixture
        .notes
        .push(note_basic(1_705_000_000_007, "kedi", "cat"));
    fixture.cards.push(card_turkish(
        SCENE_CARD_NEW_LAST,
        1_705_000_000_007,
        Some(7),
    ));
    fixture
}

#[test]
fn the_scene_holds_one_more_new_card_than_the_review_deck() {
    let scene = selfdrive_scene();
    let new = |fixture: &AnkiFixture| fixture.cards.iter().filter(|card| card.kind == 0).count();
    assert_eq!(new(&scene), new(&AnkiFixture::review_deck()) + 1);
}

/// Writes the scene's collection to `collection.anki2` in `EZBER_SELFDRIVE_SCENE_OUT`: `EZBER_SELFDRIVE_SCENE_OUT=<dir> cargo test -p ezber-app --test selfdrive_scene -- --ignored`. Then import it with `ezber-cli`, hand over deck 1700000000001 and load a model (which may build the efficiency table into the index; the scripts do not depend on it).
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_write() {
    let out = std::path::PathBuf::from(
        std::env::var("EZBER_SELFDRIVE_SCENE_OUT")
            .expect("set EZBER_SELFDRIVE_SCENE_OUT to a directory"),
    );
    std::fs::create_dir_all(&out).unwrap();
    selfdrive_scene().write(&out.join("collection.anki2"));
}

/// Writes the `indicator` script's scene likewise: `EZBER_SELFDRIVE_SCENE_OUT=<dir> cargo test -p ezber-app --test selfdrive_scene -- --ignored selfdrive_scene_indicator_write`.
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_indicator_write() {
    let out = std::path::PathBuf::from(
        std::env::var("EZBER_SELFDRIVE_SCENE_OUT")
            .expect("set EZBER_SELFDRIVE_SCENE_OUT to a directory"),
    );
    std::fs::create_dir_all(&out).unwrap();
    selfdrive_scene_on(AnkiFixture::review_deck_wide(40)).write(&out.join("collection.anki2"));
}

/// Writes the `fit` and `autofit` scripts' scene likewise: the review deck's collection with the history of 60 more cards, enough for a fit that trains: `EZBER_SELFDRIVE_SCENE_OUT=<dir> cargo test -p ezber-app --test selfdrive_scene -- --ignored selfdrive_scene_fit_write`. For `fit`, import it, hand over deck 1700000000001 and put the library's defaults in use (`ezber-cli model-default`); for `autofit`, import it and hand the deck over only.
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_fit_write() {
    let out = std::path::PathBuf::from(
        std::env::var("EZBER_SELFDRIVE_SCENE_OUT")
            .expect("set EZBER_SELFDRIVE_SCENE_OUT to a directory"),
    );
    std::fs::create_dir_all(&out).unwrap();
    selfdrive_scene_on(AnkiFixture::trainable()).write(&out.join("collection.anki2"));
}

/// The deck scene's package: the scene's Turkish deck exported, without the scene's last new card and with two cards more.
fn selfdrive_scene_deck_package() -> AnkiFixture {
    let mut export = turkish_export(&selfdrive_scene());
    export.cards.retain(|card| card.id != SCENE_CARD_NEW_LAST);
    export.notes.retain(|note| note.id != 1_705_000_000_007);
    for (offset, (front, back)) in [("kalem", "pen"), ("kitap", "book")]
        .into_iter()
        .enumerate()
    {
        let note = 1_740_000_000_001 + offset as i64;
        export.notes.push(note_basic(note, front, back));
        export.cards.push(card_turkish(
            1_741_000_000_001 + offset as i64,
            note,
            Some(20 + offset as i64),
        ));
    }
    export
}

#[test]
fn the_deck_scene_s_package_lacks_one_card_of_the_scene_and_adds_two() {
    let ids = |fixture: &AnkiFixture| {
        fixture
            .cards
            .iter()
            .map(|card| card.id)
            .collect::<std::collections::BTreeSet<i64>>()
    };
    let scene = ids(&turkish_export(&selfdrive_scene()));
    let package = ids(&selfdrive_scene_deck_package());
    assert_eq!(scene.difference(&package).count(), 1);
    assert_eq!(package.difference(&scene).count(), 2);
}

/// Writes the `deck` script's scene likewise, into `collection.anki2` (the `stage4` scene) and `deck.apkg` (its Turkish deck exported, one card left out and two added): `EZBER_SELFDRIVE_SCENE_OUT=<dir> cargo test -p ezber-app --test selfdrive_scene -- --ignored selfdrive_scene_deck_write`. `scripts/selfdrive-deck.sh` writes it, imports the collection with `ezber-cli` and hands deck 1700000000001 over.
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_deck_write() {
    let out = std::path::PathBuf::from(
        std::env::var("EZBER_SELFDRIVE_SCENE_OUT")
            .expect("set EZBER_SELFDRIVE_SCENE_OUT to a directory"),
    );
    std::fs::create_dir_all(&out).unwrap();
    selfdrive_scene().write(&out.join("collection.anki2"));
    PackageFixture::new(selfdrive_scene_deck_package()).write(&out.join("deck.apkg"));
}

/// A picture for the media scene: a coloured square with its number, big enough to see on a phone.
fn scene_picture(number: usize) -> String {
    let hue = number * 67 % 360;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"240\" height=\"160\"><rect width=\"240\" height=\"160\" fill=\"hsl({hue},70%,55%)\"/><text x=\"120\" y=\"105\" font-size=\"80\" text-anchor=\"middle\" fill=\"white\">{number}</text></svg>"
    )
}

/// A second of a 440 Hz tone, as 8-bit mono WAV at 8 kHz.
fn scene_tone() -> Vec<u8> {
    let rate: u32 = 8_000;
    let samples: Vec<u8> = (0..rate)
        .map(|n| {
            (128.0 + 100.0 * (n as f64 * 440.0 * std::f64::consts::TAU / rate as f64).sin()) as u8
        })
        .collect();
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&8u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(&samples);
    wav
}

/// Writes the scene for trying sync with media likewise, into `collection.anki2` and its media folder `collection.media`: the `stage4` scene with a picture on every note's front and a sound on the first note's back: `EZBER_SELFDRIVE_SCENE_OUT=<dir> cargo test -p ezber-app --test selfdrive_scene -- --ignored selfdrive_scene_media_write`. Import it with `ezber-cli`, hand over deck 1700000000001 and load a model, then sync it up; a device joining shows the cards with their pictures once the media have arrived.
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_media_write() {
    let out = std::path::PathBuf::from(
        std::env::var("EZBER_SELFDRIVE_SCENE_OUT")
            .expect("set EZBER_SELFDRIVE_SCENE_OUT to a directory"),
    );
    let media = out.join("collection.media");
    std::fs::create_dir_all(&media).unwrap();
    let mut scene = selfdrive_scene();
    for (number, note) in scene.notes.iter_mut().enumerate() {
        let name = format!("picture-{number}.svg");
        std::fs::write(media.join(&name), scene_picture(number)).unwrap();
        note.fields[0] = format!("{} <img src=\"{name}\">", note.fields[0]);
    }
    scene.notes[0].fields[1] = format!("{} [sound:tone.wav]", scene.notes[0].fields[1]);
    std::fs::write(media.join("tone.wav"), scene_tone()).unwrap();
    scene.write(&out.join("collection.anki2"));
}
