//! Строки сетки: какие ноты показаны и на какой высоте.
use crate::{
    model::music::{Key, SEMITONES},
    timeline::note_rows::every_row,
};
use egui::{Rangef, Rect};

/// Видимые строки, снизу вверх.
#[derive(Debug, Clone)]
pub(super) struct Rows {
    area: Rect,
    height: f32,
    shown: Vec<i32>,
}

/// Высота, с которой удобно начать: тоника под самой низкой нотой, а пустая сетка открывается в той октаве, где на
/// инструменте обычно играют.
pub(super) fn usual_lowest(key: Key, taken: &[i32], usual_octave: i8) -> f32 {
    let octave = i32::from(SEMITONES);
    let Some(lowest) = taken.iter().min() else {
        return key.middle_tonic() + (i32::from(usual_octave) * octave) as f32;
    };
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
        let rows = rows(false, &[], usual_lowest(key, &[], 0));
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
        assert_eq!(usual_lowest(Music::default().key, &[70, 61], -2), 60.0);
        assert_eq!(usual_lowest(Music::default().key, &[43], 0), 36.0);
        assert_eq!(usual_lowest(Music::default().key, &[], -2), 36.0);
    }

    /// Прокрутить за последнюю ноту нельзя: пустых строк не бывает.
    #[test]
    fn the_ends_of_the_scale_stop_scrolling() {
        assert_eq!(rows(false, &[], 1e9).iter().last().unwrap().0, 127);
        assert_eq!(rows(false, &[], -5.0).lowest(), 0);
    }
}
