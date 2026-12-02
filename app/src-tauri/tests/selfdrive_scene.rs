//! The scenes the app's self-drive scripts run on (`app/src/selfdrive.ts`), written on request. For `stage4`: the review deck of the core's tests (a learned card due, two new cards, a suspended one) with one more new card, so that a card never shown is on offer where the script needs a question at once. For `indicator`: the same with 40 more learned cards, all long overdue, so that the indicator's reference rate is known and it is time to work now. For `browse`: the `stage4` scene with a picture on the learned card's back and 30 more cards in the Default deck, which is not handed over.

use shuhari_core::test_support::{
    AnkiFixture, FIXTURE_DECK_DEFAULT, PackageFixture, REVIEW_CARD_LEARNED, card_turkish,
    note_basic, turkish_export,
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

/// Writes the scene's collection to `collection.anki2` in `SHUHARI_SELFDRIVE_SCENE_OUT`: `SHUHARI_SELFDRIVE_SCENE_OUT=<dir> cargo test -p shuhari-app --test selfdrive_scene -- --ignored`. Then import it with `shuhari-cli`, hand over deck 1700000000001 and load a model (which may build the efficiency table into the index; the scripts do not depend on it).
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_write() {
    let out = std::path::PathBuf::from(
        std::env::var("SHUHARI_SELFDRIVE_SCENE_OUT")
            .expect("set SHUHARI_SELFDRIVE_SCENE_OUT to a directory"),
    );
    std::fs::create_dir_all(&out).unwrap();
    selfdrive_scene().write(&out.join("collection.anki2"));
}

/// Writes the `indicator` script's scene likewise: `SHUHARI_SELFDRIVE_SCENE_OUT=<dir> cargo test -p shuhari-app --test selfdrive_scene -- --ignored selfdrive_scene_indicator_write`.
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_indicator_write() {
    let out = std::path::PathBuf::from(
        std::env::var("SHUHARI_SELFDRIVE_SCENE_OUT")
            .expect("set SHUHARI_SELFDRIVE_SCENE_OUT to a directory"),
    );
    std::fs::create_dir_all(&out).unwrap();
    selfdrive_scene_on(AnkiFixture::review_deck_wide(40)).write(&out.join("collection.anki2"));
}

/// Writes the `fit` and `autofit` scripts' scene likewise: the review deck's collection with the history of 60 more cards, enough for a fit that trains: `SHUHARI_SELFDRIVE_SCENE_OUT=<dir> cargo test -p shuhari-app --test selfdrive_scene -- --ignored selfdrive_scene_fit_write`. For `fit`, import it, hand over deck 1700000000001 and put the library's defaults in use (`shuhari-cli model-default`); for `autofit`, import it and hand the deck over only.
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_fit_write() {
    let out = std::path::PathBuf::from(
        std::env::var("SHUHARI_SELFDRIVE_SCENE_OUT")
            .expect("set SHUHARI_SELFDRIVE_SCENE_OUT to a directory"),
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

/// Writes the `deck` script's scene likewise, into `collection.anki2` (the `stage4` scene) and `deck.apkg` (its Turkish deck exported, one card left out and two added): `SHUHARI_SELFDRIVE_SCENE_OUT=<dir> cargo test -p shuhari-app --test selfdrive_scene -- --ignored selfdrive_scene_deck_write`. `scripts/selfdrive-deck.sh` writes it, imports the collection with `shuhari-cli` and hands deck 1700000000001 over.
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_deck_write() {
    let out = std::path::PathBuf::from(
        std::env::var("SHUHARI_SELFDRIVE_SCENE_OUT")
            .expect("set SHUHARI_SELFDRIVE_SCENE_OUT to a directory"),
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

/// Writes the scene for trying sync with media likewise, into `collection.anki2` and its media folder `collection.media`: the `stage4` scene with a picture on every note's front and a sound on the first note's back: `SHUHARI_SELFDRIVE_SCENE_OUT=<dir> cargo test -p shuhari-app --test selfdrive_scene -- --ignored selfdrive_scene_media_write`. Import it with `shuhari-cli`, hand over deck 1700000000001 and load a model, then sync it up; a device joining shows the cards with their pictures once the media have arrived.
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_media_write() {
    let out = std::path::PathBuf::from(
        std::env::var("SHUHARI_SELFDRIVE_SCENE_OUT")
            .expect("set SHUHARI_SELFDRIVE_SCENE_OUT to a directory"),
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

/// The note of the `browse` scene's learned card, the only card due, which the script reviews and then looks at in full.
const BROWSE_NOTE_LEARNED: i64 = 1_705_000_000_001;

/// The `browse` script's scene: the `stage4` scene with a picture on the learned card's back and 30 more new cards in the Default deck, which is not handed over.
fn selfdrive_scene_browse() -> AnkiFixture {
    let mut fixture = selfdrive_scene();
    let learned = fixture
        .notes
        .iter_mut()
        .find(|note| note.id == BROWSE_NOTE_LEARNED)
        .expect("the learned card's note");
    learned.fields[1] = "book<br><img src=\"kitap.png\">".to_string();
    assert!(
        fixture
            .cards
            .iter()
            .any(|card| card.id == REVIEW_CARD_LEARNED && card.nid == BROWSE_NOTE_LEARNED)
    );
    for (index, (front, back)) in [
        ("ev", "house"),
        ("okul", "school"),
        ("araba", "car"),
        ("kapı", "door"),
        ("pencere", "window"),
        ("masa", "table"),
        ("sandalye", "chair"),
        ("kedi", "cat"),
        ("köpek", "dog"),
        ("kuş", "bird"),
        ("balık", "fish"),
        ("ağaç", "tree"),
        ("çiçek", "flower"),
        ("deniz", "sea"),
        ("dağ", "mountain"),
        ("şehir", "city"),
        ("köy", "village"),
        ("yol", "road"),
        ("köprü", "bridge"),
        ("nehir", "river"),
        ("güneş", "sun"),
        ("ay", "moon"),
        ("yıldız", "star"),
        ("bulut", "cloud"),
        ("yağmur", "rain"),
        ("kar", "snow"),
        ("rüzgar", "wind"),
        ("ateş", "fire"),
        ("toprak", "earth"),
        ("İstanbul", "Istanbul"),
    ]
    .into_iter()
    .enumerate()
    {
        let note_id = 1_706_000_000_000 + index as i64;
        fixture.notes.push(note_basic(note_id, front, back));
        let mut card = card_turkish(
            1_716_000_000_000 + index as i64,
            note_id,
            Some(100 + index as i64),
        );
        card.did = FIXTURE_DECK_DEFAULT;
        fixture.cards.push(card);
    }
    fixture
}

/// A PNG of `width` by `height` pixels, colour stripes over a checkerboard, written without a compressor (stored deflate blocks): a real picture for the card frame to show.
fn png_pattern(width: u32, height: u32) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffff_u32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc32(&body).to_be_bytes());
    }
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            let checker = ((x / 10) + (y / 10)) % 2 == 0;
            let stripe = (x * 3 / width) as usize;
            let colours = [[0xd9, 0x48, 0x3b], [0x2e, 0x8b, 0x57], [0x3b, 0x6e, 0xd9]];
            let [r, g, b] = colours[stripe];
            let shade = |c: u8| if checker { c } else { c / 2 + 0x40 };
            raw.extend([shade(r), shade(g), shade(b)]);
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (index, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(index + 1 == blocks.len()));
        let len = block.len() as u16;
        zlib.extend(len.to_le_bytes());
        zlib.extend((!len).to_le_bytes());
        zlib.extend(*block);
    }
    let (mut a, mut b) = (1_u32, 0_u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend(((b << 16) | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

/// Writes the `browse` script's scene likewise, its picture in the collection's media folder: `SHUHARI_SELFDRIVE_SCENE_OUT=<dir> cargo test -p shuhari-app --test selfdrive_scene -- --ignored selfdrive_scene_browse_write`. Then import it, hand over deck 1700000000001 and put the library's defaults in use (`scripts/selfdrive-browse.sh` does all of it).
#[test]
#[ignore = "writes the self-drive scene where it is asked to"]
fn selfdrive_scene_browse_write() {
    let out = std::path::PathBuf::from(
        std::env::var("SHUHARI_SELFDRIVE_SCENE_OUT")
            .expect("set SHUHARI_SELFDRIVE_SCENE_OUT to a directory"),
    );
    std::fs::create_dir_all(out.join("collection.media")).unwrap();
    selfdrive_scene_browse().write(&out.join("collection.anki2"));
    std::fs::write(
        out.join("collection.media").join("kitap.png"),
        png_pattern(240, 160),
    )
    .unwrap();
}
