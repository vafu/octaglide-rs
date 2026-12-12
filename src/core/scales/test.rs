//! Scale catalog and quantisation tests.

use super::bank::MAX_SCALES;
use super::{BANK_COUNT, BANKS, ROOT_COUNT, ScaleLibrary, nearest_pitch, split_key_detune};

#[test]
fn builtin_catalog_covers_every_declared_slot() {
    assert_eq!(BANK_COUNT, 5, "four built-in banks plus one user bank");
    assert_eq!(MAX_SCALES, 35);
    for (index, bank) in BANKS.iter().enumerate() {
        assert!(!bank.name.is_empty(), "bank {index} has a name");
        assert_eq!(bank.count(), 7, "bank {index} declares seven slots");
    }

    let library = ScaleLibrary::builtin();
    for bank in 0..BANK_COUNT as u8 {
        for scale in 0..BANKS[bank as usize].count() as u8 {
            let def = library
                .get(bank, scale)
                .unwrap_or_else(|| panic!("slot {bank}/{scale} resolves"));
            assert_eq!(def.len(), 7, "built-in scales are heptatonic");
            assert_eq!(def.degree(0), Some(0), "degrees start at the tonic");
            let mut previous = 0;
            for i in 0..def.len() {
                let degree = def.degree(i).expect("declared degree");
                assert!(degree < def.period_cents, "degree inside the period");
                assert!(degree >= previous, "degrees ascend");
                previous = degree;
            }
        }
    }
}

#[test]
fn modes_rotate_their_parent() {
    let library = ScaleLibrary::builtin();
    let degrees = |bank: u8, scale: u8| -> [Option<u16>; 7] {
        let def = library.get(bank, scale).expect("declared slot");
        [
            def.degree(0),
            def.degree(1),
            def.degree(2),
            def.degree(3),
            def.degree(4),
            def.degree(5),
            def.degree(6),
        ]
    };

    assert_eq!(
        degrees(0, 1),
        [
            Some(0),
            Some(200),
            Some(300),
            Some(500),
            Some(700),
            Some(900),
            Some(1000)
        ],
        "Dorian from Major"
    );
    assert_eq!(
        degrees(2, 4),
        [
            Some(0),
            Some(100),
            Some(400),
            Some(500),
            Some(700),
            Some(800),
            Some(1000)
        ],
        "Phrygian Dominant from Harmonic Minor"
    );
    assert_eq!(
        degrees(3, 1),
        [
            Some(0),
            Some(200),
            Some(300),
            Some(500),
            Some(600),
            Some(900),
            Some(1000)
        ],
        "Dorian b5 from Harmonic Major"
    );
}

#[test]
fn undeclared_slots_do_not_resolve() {
    let library = ScaleLibrary::builtin();
    assert!(library.get(0, 7).is_none(), "Major has seven slots");
    assert!(
        library.get(BANK_COUNT as u8, 0).is_none(),
        "no bank past the table"
    );
    assert!(
        library.get(BANK_COUNT as u8 - 1, 6).is_some(),
        "user slots are seeded"
    );
}

#[test]
fn root_names_cover_an_octave() {
    assert_eq!(ROOT_COUNT, 12);
    assert_eq!(super::ROOT_NAMES.len(), ROOT_COUNT as usize);
}

#[test]
fn nearest_pitch_is_idempotent_for_every_key() {
    let library = ScaleLibrary::builtin();
    for bank in 0..BANK_COUNT as u8 {
        for scale in 0..BANKS[bank as usize].count() as u8 {
            let def = library.get(bank, scale).expect("declared slot");
            for root in [0, 3, 9] {
                let root_cents = root * 100;
                for key in 0..128u8 {
                    let pitch = nearest_pitch(def, root_cents, key as i32 * 100);
                    assert_eq!(
                        nearest_pitch(def, root_cents, pitch),
                        pitch,
                        "slot {bank}/{scale} root {root} key {key} is stable"
                    );
                }
            }
        }
    }
}

#[test]
fn nearest_pitch_breaks_ties_downward() {
    let library = ScaleLibrary::builtin();
    let ionian = library.get(0, 0).expect("Ionian");

    assert_eq!(nearest_pitch(ionian, 0, 6000), 6000, "C is in C Ionian");
    assert_eq!(
        nearest_pitch(ionian, 0, 6100),
        6000,
        "C# ties C/D and goes down"
    );
    assert_eq!(
        nearest_pitch(ionian, 0, 6300),
        6200,
        "D# ties D/E and goes down"
    );
    assert_eq!(
        nearest_pitch(ionian, 0, 6600),
        6500,
        "F# ties F/G and goes down"
    );
}

#[test]
fn split_key_detune_reports_the_residue() {
    assert_eq!(split_key_detune(6000), (60, 0));
    assert_eq!(split_key_detune(6150), (62, -50));
    assert_eq!(split_key_detune(6149), (61, 49));
    assert_eq!(
        split_key_detune(-100),
        (0, -100),
        "below MIDI clamps to key 0"
    );
    assert_eq!(
        split_key_detune(12800),
        (127, 100),
        "above MIDI clamps to 127"
    );
}
