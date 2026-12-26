//! Громкость файла шаг за шагом: где в нём говорят и насколько неровно.
//!
//! Файл слушают один раз, а дальше из этих чисел считается вся автоматика: приглушение музыки
//! под речь и выравнивание голоса. Поэтому она одинакова в плеере, в файле и после перемотки.
use crate::{
    audio::KWeighting,
    time::{MediaRange, MediaTime},
    timeline::{AudioFormat, GainCurve, GainPoint},
};

/// Тише этого считается тишиной.
const SILENCE_LUFS: f32 = -100.0;
/// Кусок, которым стандарт меряет громкость, и сдвиг между кусками, в шагах.
const BLOCK_STEPS: usize = 8;
const BLOCK_HOP: usize = 2;
/// Куски тише этого в громкость файла не входят.
const ABSOLUTE_GATE: f64 = -70.0;
const RELATIVE_GATE: f64 = -10.0;

/// Речь тише собственной громкости файла не больше чем на столько: дальше — шум и дыхание.
const PHRASE_DEPTH: f64 = 14.0;
/// У речи паузы занимают не меньше такой доли времени.
const SPEECH_PAUSES: f64 = 0.08;
/// Тише этого речи не бывает даже в очень тихой записи.
const QUIETEST_SPEECH: f64 = -58.0;
/// Пауза короче этой фразу не рвёт.
const BREATH_STEPS: usize = 8;
/// Звук короче этого — щелчок, а не слово.
const SHORTEST_PHRASE_STEPS: usize = 2;

/// Окно, по которому слышно, что человек заговорил тише: примерно одна фраза.
const LEVEL_WINDOW_STEPS: usize = 30;
/// Как часто ставить точку кривой.
const LEVEL_POINT_STEPS: usize = 5;
/// Насколько весь голос можно поднять или убавить и насколько — отдельную фразу сверх этого.
const WHOLE_CORRECTION_DB: f64 = 24.0;
const PHRASE_CORRECTION_DB: f64 = 10.0;

/// Громкость файла без правок, шаг за шагом.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoudnessProfile {
    /// Громкость каждого шага, LUFS.
    steps: Vec<f32>,
}

impl LoudnessProfile {
    pub const STEPS_PER_SECOND: u32 = 20;

    pub fn new(steps: Vec<f32>) -> Self {
        Self { steps }
    }

    /// Громкость всего файла без пауз. `None` — слушать в нём нечего.
    pub fn loudness(&self) -> Option<f64> {
        let blocks: Vec<f64> = self
            .steps
            .windows(BLOCK_STEPS)
            .step_by(BLOCK_HOP)
            .map(mean_power)
            .filter(|power| lufs(*power) > ABSOLUTE_GATE)
            .collect();
        let gate = lufs(mean(&blocks)?) + RELATIVE_GATE;
        let heard: Vec<f64> = blocks
            .into_iter()
            .filter(|power| lufs(*power) > gate)
            .collect();
        mean(&heard).map(lufs)
    }

    /// Похоже ли это на речь. Человек делает паузы между словами и фразами, а музыка звучит
    /// почти сплошь, поэтому считается доля тихих мест. `None` — судить не по чему.
    pub fn sounds_like_speech(&self) -> Option<bool> {
        Some(self.quiet_share()? > SPEECH_PAUSES)
    }

    /// Доля тихих мест между первым и последним звуком.
    fn quiet_share(&self) -> Option<f64> {
        let threshold = self.loudness()? - PHRASE_DEPTH;
        // Тишина до первого звука и после последнего о самом звуке ничего не говорит.
        let loud = |step: &f32| f64::from(*step) > threshold;
        let first = self.steps.iter().position(loud)?;
        let last = self.steps.iter().rposition(loud)?;
        let sounding = &self.steps[first..=last];
        let quiet = sounding.iter().filter(|step| !loud(step)).count();
        Some(quiet as f64 / sounding.len() as f64)
    }

    /// Отрезки файла, где говорят, по порядку.
    pub fn phrases(&self) -> Vec<MediaRange> {
        self.phrase_steps()
            .into_iter()
            .map(|(start, end)| MediaRange::new(step_time(start), step_time(end)))
            .collect()
    }

    /// Номера шагов каждой фразы: первый и следующий за последним.
    fn phrase_steps(&self) -> Vec<(usize, usize)> {
        let Some(loudness) = self.loudness() else {
            return Vec::new();
        };
        let threshold = (loudness - PHRASE_DEPTH).max(QUIETEST_SPEECH);
        let mut phrases: Vec<(usize, usize)> = Vec::new();
        let spoken = |step: &&f32| f64::from(**step) > threshold;
        for (index, _) in self
            .steps
            .iter()
            .enumerate()
            .filter(|(_, step)| spoken(step))
        {
            match phrases.last_mut() {
                Some((_, end)) if index <= *end + BREATH_STEPS => *end = index + 1,
                _ => phrases.push((index, index + 1)),
            }
        }
        phrases.retain(|(start, end)| end - start >= SHORTEST_PHRASE_STEPS);
        phrases
    }

    /// Кривая во времени файла, с которой голос ровный и громкостью `target_lufs`.
    ///
    /// Между фразами громкость идёт от одной к другой, поэтому шум в паузах не всплывает.
    pub fn levelling(&self, target_lufs: f64) -> GainCurve {
        let Some(loudness) = self.loudness() else {
            return GainCurve::default();
        };
        let whole = (target_lufs - loudness).clamp(-WHOLE_CORRECTION_DB, WHOLE_CORRECTION_DB);
        let mut points = Vec::new();
        for (start, end) in self.phrase_steps() {
            let last = end - 1;
            let inside = (start..last).step_by(LEVEL_POINT_STEPS).chain([last]);
            points.extend(inside.map(|step| {
                let phrase = loudness - self.spoken_loudness((start, end), step);
                let phrase = phrase.clamp(-PHRASE_CORRECTION_DB, PHRASE_CORRECTION_DB);
                GainPoint {
                    at: step_time(step),
                    db: (whole + phrase) as f32,
                }
            }));
        }
        GainCurve::new(points)
    }

    /// Громкость речи вокруг шага. Окно не выходит за свою фразу.
    fn spoken_loudness(&self, (start, end): (usize, usize), step: usize) -> f64 {
        let half = LEVEL_WINDOW_STEPS / 2;
        let from = step.saturating_sub(half).max(start);
        let to = (step + half + 1).min(end);
        lufs(mean_power(&self.steps[from..to]))
    }
}

fn step_time(step: usize) -> MediaTime {
    MediaTime::from_samples(step as i64, LoudnessProfile::STEPS_PER_SECOND)
}

fn lufs(power: f64) -> f64 {
    KWeighting::loudness(power)
}

fn mean_power(steps: &[f32]) -> f64 {
    let sum: f64 = steps
        .iter()
        .map(|step| KWeighting::power(f64::from(*step)))
        .sum();
    sum / steps.len().max(1) as f64
}

fn mean(powers: &[f64]) -> Option<f64> {
    (!powers.is_empty()).then(|| powers.iter().sum::<f64>() / powers.len() as f64)
}

/// Собирает график громкости, пока файл слушают.
pub(super) struct ProfileMeter {
    hearing: KWeighting,
    step_length: usize,
    counted: usize,
    sum: f64,
    steps: Vec<f32>,
}

impl ProfileMeter {
    pub(super) fn new(format: AudioFormat) -> Self {
        Self {
            hearing: KWeighting::new(format),
            step_length: (format.sample_rate / LoudnessProfile::STEPS_PER_SECOND) as usize,
            counted: 0,
            sum: 0.0,
            steps: Vec::new(),
        }
    }

    /// Один отсчёт всех каналов.
    pub(super) fn push(&mut self, frame: &[f32]) {
        self.sum += self.hearing.heard_power(frame);
        self.counted += 1;
        if self.counted == self.step_length {
            self.close();
        }
    }

    fn close(&mut self) {
        let heard = lufs(self.sum / self.counted as f64) as f32;
        self.steps.push(heard.max(SILENCE_LUFS));
        (self.sum, self.counted) = (0.0, 0);
    }

    pub(super) fn finish(mut self) -> LoudnessProfile {
        if self.counted > 0 {
            self.close();
        }
        LoudnessProfile::new(self.steps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{analysis::listen, test_support::*};
    use std::sync::atomic::AtomicBool;

    /// Громкость по секундам: каждое число держится одну секунду.
    fn seconds_of(levels: &[f32]) -> LoudnessProfile {
        let repeat = LoudnessProfile::STEPS_PER_SECOND as usize;
        let steps = levels.iter().flat_map(|level| [*level].repeat(repeat));
        LoudnessProfile::new(steps.collect())
    }

    #[test]
    fn a_file_is_measured_like_the_output() {
        // Синус 997 Гц с пиком −20 dBFS в обоих каналах — это −20 LUFS.
        let path = media(
            "loudness-tone.wav",
            "-f lavfi -i aevalsrc='0.1*sin(2*PI*997*t)|0.1*sin(2*PI*997*t)':s=48000:d=3 -c:a pcm_f32le",
        );
        let profile = listen(&path, 1, &AtomicBool::new(false)).unwrap().loudness;
        assert_eq!(profile.steps.len(), 60);
        let loudness = profile.loudness().unwrap();
        assert!((loudness + 20.0).abs() < 0.1, "{loudness}");
    }

    #[test]
    fn phrases_skip_noise_and_survive_short_breaths() {
        let mut steps = seconds_of(&[-60.0, -20.0, -60.0, -24.0, -60.0]).steps;
        // Вдох посреди фразы и щелчок в тишине.
        steps[28..32].fill(-60.0);
        steps[90] = -20.0;
        let phrases = LoudnessProfile::new(steps).phrases();
        assert_eq!(phrases, [range(1.0, 2.0), range(3.0, 4.0)]);
    }

    #[test]
    fn silence_has_neither_phrases_nor_correction() {
        for profile in [seconds_of(&[-100.0; 4]), LoudnessProfile::default()] {
            assert_eq!(profile.loudness(), None);
            assert!(profile.phrases().is_empty());
            assert!(profile.levelling(-18.0).is_flat());
        }
    }

    #[test]
    fn levelling_brings_every_phrase_to_the_target() {
        let profile = seconds_of(&[-26.0, -26.0, -60.0, -34.0, -34.0, -60.0]);
        let curve = profile.levelling(-18.0);
        let corrected = |at: f64, level: f32| level + curve.db_at(seconds(at));
        for (at, level) in [(0.3, -26.0), (1.5, -26.0), (3.5, -34.0), (4.8, -34.0)] {
            let heard = corrected(at, level);
            assert!((heard + 18.0).abs() < 1.0, "{at}: {heard}");
        }
        // Шум после речи не поднимается сильнее самой фразы.
        assert_eq!(curve.db_at(seconds(5.9)), curve.db_at(seconds(4.95)));
    }

    /// Сверка догадки «речь или нет» на своих файлах:
    /// `FASTICREATOR_LISTEN=файл:файл cargo test -p media-engine --lib what_is_heard -- --ignored --nocapture`.
    #[test]
    #[ignore = "слушает файлы, которые назовут"]
    fn what_is_heard() {
        let Ok(files) = std::env::var("FASTICREATOR_LISTEN") else {
            return;
        };
        for file in files.split(':') {
            let heard = listen(file.as_ref(), 1, &AtomicBool::new(false));
            let profile = heard.unwrap().loudness;
            println!(
                "{:?} {:.1?} LUFS, тихих мест {:.3?}, фраз {}: {file}",
                profile.sounds_like_speech(),
                profile.loudness(),
                profile.quiet_share(),
                profile.phrases().len(),
            );
        }
    }

    #[test]
    fn a_whisper_is_not_raised_without_limit() {
        let curve = seconds_of(&[-55.0; 3]).levelling(-18.0);
        assert_eq!(curve.db_at(seconds(1.0)), WHOLE_CORRECTION_DB as f32);
    }
}
