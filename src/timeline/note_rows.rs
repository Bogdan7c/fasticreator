//! Строки сетки нот: какие высоты в ней есть и куда нота шагнёт. Этим пользуются и сетка, и клавиши.
use crate::model::music::Key;

/// Ноты, которые бывают у инструментов.
const PITCHES: std::ops::RangeInclusive<i32> = 0..=127;

/// Все строки сетки: ноты лада и те, что уже стоят мимо него, — спрятать поставленное нельзя.
pub fn every_row(key: Key, every_note: bool, taken: &[i32]) -> Vec<i32> {
    let is_row = |pitch: &i32| every_note || key.holds(*pitch as f32) || taken.contains(pitch);
    PITCHES.filter(is_row).collect()
}

/// Нота, которая стоит на `steps` строк выше: у лада строки идут не через полутон.
pub fn step_from((key, every_note): (Key, bool), taken: &[i32], pitch: f32, steps: i32) -> f32 {
    let all = every_row(key, every_note, taken);
    let own = pitch.round() as i32;
    let index = all.partition_point(|row| *row < own) as i32 + steps;
    let index = index.clamp(0, all.len() as i32 - 1);
    // Доля полутона остаётся при ноте.
    all[index as usize] as f32 + (pitch - own as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::music::Music;

    #[test]
    fn steps_follow_the_scale_and_stop_at_the_ends() {
        let grid = (Music::default().key, false);
        assert_eq!(step_from(grid, &[], 60.0, 1), 63.0);
        assert_eq!(step_from(grid, &[], 63.25, -1), 60.25);
        assert_eq!(step_from(grid, &[], 60.0, 500), 127.0);
        assert_eq!(step_from(grid, &[], 60.0, -500), 0.0);
    }
}
