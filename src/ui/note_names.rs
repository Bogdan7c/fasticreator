//! Имена нот, как их пишут музыканты.
use crate::model::music::{Key, SEMITONES};

/// Бемоль записан буквой «b»: так его пишут и в аккордах, а знака «♭» в шрифте окна нет.
pub(super) const NAMES: [&str; SEMITONES as usize] = [
    "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
];

/// Нота вместе с октавой. Средняя «до» у музыкантов — C4.
pub(super) fn full_name(pitch: i32) -> String {
    let octave = i32::from(SEMITONES);
    let name = NAMES[pitch.rem_euclid(octave) as usize];
    format!("{name}{}", pitch.div_euclid(octave) - 1)
}

/// В сетке вместе с октавой названа только тоника: по ней видно, как высоко сетка.
pub(super) fn name_of(pitch: i32, key: Key) -> String {
    if is_tonic(pitch, key) {
        full_name(pitch)
    } else {
        NAMES[pitch.rem_euclid(i32::from(SEMITONES)) as usize].to_owned()
    }
}

pub(super) fn is_tonic(pitch: i32, key: Key) -> bool {
    pitch.rem_euclid(i32::from(SEMITONES)) == i32::from(key.tonic())
}
