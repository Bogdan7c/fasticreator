//! Стык, на котором звук переходит от одного источника к другому.
//!
//! Новый источник знает, каким был бы у него последний отданный отсчёт. Разница с тем, что прозвучало на самом
//! деле, вычитается из него и за короткое время сходит на нет, поэтому волна не рвётся. Когда источники равны,
//! разницы нет и ни один отсчёт не меняется.

/// Тише этого скачка не бывает даже у 24-битного звука: сглаживать нечего.
const UNNOTICED: f32 = 1e-7;

#[derive(Default)]
pub(super) struct Seam {
    /// Разница каждого канала на стыке.
    offsets: Vec<f32>,
    passed: u32,
    length: u32,
}

impl Seam {
    pub(super) fn forget(&mut self) {
        self.length = 0;
        self.passed = 0;
    }

    /// Стык начинается: прозвучало `heard`, а новый источник на том же отсчёте отдал бы `own`.
    pub(super) fn begin(&mut self, heard: &[f32], own: &[f32], length: u32) {
        self.offsets.clear();
        let apart = heard.iter().zip(own).map(|(heard, own)| heard - own);
        self.offsets.extend(apart);
        let is_noticed = self.offsets.iter().any(|offset| offset.abs() > UNNOTICED);
        self.passed = 0;
        self.length = if is_noticed { length } else { 0 };
    }

    /// Доводит следующие отсчёты до нового источника.
    pub(super) fn smooth(&mut self, sound: &mut [f32]) {
        let channels = self.offsets.len().max(1);
        for frame in sound.chunks_exact_mut(channels) {
            if self.passed >= self.length {
                return;
            }
            self.passed += 1;
            let left = 1.0 - self.passed as f32 / self.length as f32;
            for (sample, offset) in frame.iter_mut().zip(&self.offsets) {
                *sample += offset * left;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seam_has_no_step_and_ends_on_the_new_source() {
        let mut seam = Seam::default();
        seam.begin(&[0.5], &[0.0], 4);
        let mut sound = [0.0; 3];
        seam.smooth(&mut sound);
        assert_eq!(sound, [0.375, 0.25, 0.125]);
        let mut rest = [0.1; 3];
        seam.smooth(&mut rest);
        assert_eq!(rest, [0.1; 3]);
    }

    #[test]
    fn equal_sources_are_left_alone() {
        let mut seam = Seam::default();
        seam.begin(&[0.5, -0.5], &[0.5, -0.5], 100);
        let mut sound = [0.3, 0.4];
        seam.smooth(&mut sound);
        assert_eq!(sound, [0.3, 0.4]);
    }
}
