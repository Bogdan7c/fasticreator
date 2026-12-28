//! Строки сетки: какие ноты показаны и на какой высоте.
use crate::model::music::{Key, SEMITONES};
use egui::{Rangef, Rect};

/// Ноты, которые бывают у инструментов.
const PITCHES: std::ops::RangeInclusive<i32> = 0..=127;

/// Видимые строки, снизу вверх.
#[derive(Debug, Clone)]
pub(super) struct Rows {
    area: Rect,
    height: f32,
    shown: Vec<i32>,
}

/// Все строки сетки: ноты лада и те, что уже стоят мимо него, — спрятать поставленное нельзя.
fn every_row(key: Key, every_note: bool, taken: &[i32]) -> Vec<i32> {
    let is_row = |pitch: &i32| every_note || key.holds(*pitch as f32) || taken.contains(pitch);
    PITCHES.filter(is_row).collect()
}

/// Высота, с которой удобно начать: тоника под самой низкой нотой, а пустая сетка открывается в средней октаве.
pub(super) fn usual_lowest(key: Key, taken: &[i32]) -> f32 {
    let Some(lowest) = taken.iter().min() else {
        return key.middle_tonic();
    };
    let octave = i32::from(SEMITONES);
    let above = (lowest - i32::from(key.tonic())).rem_euclid(octave);
    (lowest - above).max(0) as f32
}

impl Rows {
    pub fn new(
        area: Rect,
        height: f32,
        (key, every_note): (Key, bool),
        taken: &[i32],
        lowest: f32,
    ) -> Self {
        let all = every_row(key, every_note, taken);
        let count = ((area.height() / height).floor() as usize).clamp(1, all.len());
        let from = all.partition_point(|pitch| (*pitch as f32) < lowest);
        let from = from.min(all.len() - count);
        Self {
            area,
            // Строки занимают сетку целиком: полоска без ноты снизу выглядела бы ошибкой.
            height: area.height() / count as f32,
            shown: all[from..from + count].to_vec(),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (i32, Rangef)> {
        let bottom = |index: usize| self.area.bottom() - index as f32 * self.height;
        let shown = self.shown.iter().enumerate();
        shown.map(move |(index, pitch)| (*pitch, Rangef::new(bottom(index + 1), bottom(index))))
    }

    pub fn lowest(&self) -> i32 {
        self.shown[0]
    }

    fn index_at(&self, y: f32) -> usize {
        let index = ((self.area.bottom() - y) / self.height).floor().max(0.0);
        (index as usize).min(self.shown.len() - 1)
    }

    /// Нота под рукой. Выше и ниже сетки — крайняя.
    pub fn pitch_at(&self, y: f32) -> i32 {
        self.shown[self.index_at(y)]
    }

    /// На сколько строк рука ушла от строки `pressed`.
    pub fn steps_between(&self, pressed: i32, y: f32) -> i32 {
        let shown = self.shown.iter().position(|pitch| *pitch == pressed);
        shown.map_or(0, |from| self.index_at(y) as i32 - from as i32)
    }

    /// Строка ноты. `None` — она прокручена за край.
    pub fn span_of(&self, pitch: f32) -> Option<Rangef> {
        let pitch = pitch.round() as i32;
        self.iter().find(|(row, _)| *row == pitch).map(|(_, y)| y)
    }
}

/// Нота, которая стоит на `steps` строк выше: у лада строки идут не через полутон.
pub(super) fn step_from(
    (key, every_note): (Key, bool),
    taken: &[i32],
    pitch: f32,
    steps: i32,
) -> f32 {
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
    use crate::{model::music::Music, ui::note_names::name_of};
    use egui::{pos2, vec2};

    fn rows(every_note: bool, taken: &[i32], lowest: f32) -> Rows {
        let area = Rect::from_min_size(pos2(0.0, 100.0), vec2(500.0, 162.0));
        Rows::new(
            area,
            18.0,
            (Music::default().key, every_note),
            taken,
            lowest,
        )
    }

    #[test]
    fn a_new_grid_shows_the_scale_from_its_tonic() {
        let key = Music::default().key;
        let rows = rows(false, &[], usual_lowest(key, &[]));
        let names: Vec<_> = rows.iter().map(|(pitch, _)| name_of(pitch, key)).collect();
        // Девять строк макета, снизу вверх.
        assert_eq!(names, ["C4", "Eb", "F", "G", "Bb", "C5", "Eb", "F", "G"]);
        assert_eq!(rows.pitch_at(261.0), 60);
        assert_eq!(rows.pitch_at(101.0), 79);
        assert_eq!((rows.pitch_at(-50.0), rows.pitch_at(900.0)), (79, 60));
        assert_eq!(rows.span_of(60.3), Some(Rangef::new(244.0, 262.0)));
        assert_eq!(rows.span_of(20.0), None);
    }

    #[test]
    fn a_note_outside_the_scale_keeps_its_row() {
        assert!(rows(false, &[61], 60.0).span_of(61.0).is_some());
        assert!(rows(false, &[], 60.0).span_of(61.0).is_none());
        assert!(rows(true, &[], 60.0).span_of(61.0).is_some());
        assert_eq!(usual_lowest(Music::default().key, &[70, 61]), 60.0);
        assert_eq!(usual_lowest(Music::default().key, &[43]), 36.0);
    }

    #[test]
    fn steps_follow_the_scale_and_stop_at_the_ends() {
        let grid = (Music::default().key, false);
        assert_eq!(step_from(grid, &[], 60.0, 1), 63.0);
        assert_eq!(step_from(grid, &[], 63.25, -1), 60.25);
        assert_eq!(step_from(grid, &[], 60.0, 500), 127.0);
        assert_eq!(step_from(grid, &[], 60.0, -500), 0.0);
    }

    /// Прокрутить за последнюю ноту нельзя: пустых строк не бывает.
    #[test]
    fn the_ends_of_the_scale_stop_scrolling() {
        assert_eq!(rows(false, &[], 1e9).iter().last().unwrap().0, 127);
        assert_eq!(rows(false, &[], -5.0).lowest(), 0);
    }
}
