//! Голос без слов: «эээ», «ммм», «uh».
//!
//! Обе сети такие звуки молча пропускают: в тексте их нет, и на их месте сеть букв отвечает
//! «ничего нового». Но голос там слышен. Поэтому запинка — это место между словами, где звучит
//! ровный голос, а букв нет. От языка это не зависит.
//!
//! Числа ниже подобраны на живых записях, где запинки отметил человек. На других таких же
//! записях нашлась 21 запинка из 25, и ещё 6 находок были лишними: решать должен слушатель.
use super::{HOP, Word, path::Scores};
use crate::speech::RATE;
use std::ops::Range;

/// Голосу хватает и четверти частоты, а считать вшестнадцатеро меньше.
const THINNING: usize = 4;
const THIN_RATE: usize = RATE as usize / THINNING;
/// Сколько звука видно сразу: два периода самого низкого голоса.
const WINDOW: usize = THIN_RATE / 25;
/// Шаг между измерениями: 10 мс.
const STEP: usize = THIN_RATE / 100;
/// Через сколько отсчётов голос повторяет сам себя: от 400 до 70 раз в секунду.
const PERIODS: Range<usize> = THIN_RATE / 400..THIN_RATE / 70;
/// Насколько соседние периоды похожи у голоса. У дыхания и шума сходства нет.
const VOICED: f32 = 0.7;
/// Насколько запинка бывает тише речи.
const FAINTER_DB: f32 = 15.0;
/// Короче этого — хвост слова или начало следующего.
const SHORTEST: f32 = 0.15;
/// Отметка буквы стоит в середине звука: столько после неё и перед ней ещё звучит само слово.
const AFTER_LETTER: f32 = 0.12;
const BEFORE_LETTER: f32 = 0.06;
/// Голос, прерванный на меньшее время, — одна запинка.
const BREAK: f32 = 0.1;
const STEP_SECONDS: f32 = STEP as f32 / THIN_RATE as f32;
const WINDOW_SECONDS: f32 = WINDOW as f32 / THIN_RATE as f32;
const ROW_SECONDS: f32 = HOP as f32 / RATE as f32;
/// Добавка, без которой тишина делилась бы на ноль.
const QUIET: f32 = 1e-12;

/// Находит запинки между словами и отодвигает от них края соседних слов. `silent` — буквы,
/// которые ничего не значат: пустая и граница слов.
pub(super) fn between_words(
    sound: &[f32],
    words: &mut [Word],
    scores: Scores<'_>,
    silent: [u32; 2],
) -> Vec<Range<f32>> {
    let letters: Vec<f32> = letters_at(scores, silent).collect();
    let thin: Vec<f32> = sound
        .as_chunks::<THINNING>()
        .0
        .iter()
        .map(|part| part.iter().sum::<f32>() / THINNING as f32)
        .collect();
    let Some(speech) = usual_loudness(&thin, &letters) else {
        return Vec::new();
    };
    let floor = speech * 10f32.powf(-FAINTER_DB / 10.0);
    let mut hums = Vec::new();
    for place in 1..words.len() {
        let [before, next] = &mut words[place - 1..=place] else {
            continue;
        };
        let middle = f32::midpoint(before.seconds.end, next.seconds.start);
        let split = letters.partition_point(|letter| *letter <= middle);
        let Some((last, first)) = split
            .checked_sub(1)
            .and_then(|last| Some((letters[last], *letters.get(split)?)))
        else {
            continue;
        };
        // Соседнего слова сеть не расслышала: голос здесь может быть им.
        if last < before.seconds.start || first > next.seconds.end {
            continue;
        }
        let free = last + AFTER_LETTER..first - BEFORE_LETTER;
        for hum in voiced(&thin, free, floor) {
            // Первая запинка кончает слово перед собой, последняя начинает следующее.
            before.seconds.end = before.seconds.end.min(hum.start).max(before.seconds.start);
            next.seconds.start = next.seconds.start.max(hum.end).min(next.seconds.end);
            hums.push(hum);
        }
    }
    hums
}

/// Когда сеть слышала буквы, всё равно какие.
fn letters_at(scores: Scores<'_>, silent: [u32; 2]) -> impl Iterator<Item = f32> {
    let rows = scores.numbers.chunks_exact(scores.width).enumerate();
    rows.filter(move |(_, row)| !silent.contains(&scores.best_letter(row)))
        .map(|(number, _)| number as f32 * ROW_SECONDS)
}

/// Обычная громкость речи: посередине между тихими и громкими буквами.
fn usual_loudness(thin: &[f32], letters: &[f32]) -> Option<f32> {
    let mut powers: Vec<f32> = letters
        .iter()
        .filter_map(|at| Some(power(thin.get(sample(*at)..)?.get(..WINDOW)?)))
        .collect();
    powers.sort_by(f32::total_cmp);
    powers.get(powers.len() / 2).copied()
}

/// Отрезки внутри `free`, где звучит голос не тише `floor`.
fn voiced(thin: &[f32], free: Range<f32>, floor: f32) -> Vec<Range<f32>> {
    let mut hums: Vec<Range<f32>> = Vec::new();
    let mut at = free.start.max(0.0);
    while at < free.end {
        let start = sample(at);
        let is_voice = thin
            .get(start..start + WINDOW + PERIODS.end)
            .is_some_and(|near| power(&near[..WINDOW]) > floor && likeness(near) > VOICED);
        if is_voice {
            let end = (at + WINDOW_SECONDS).min(free.end);
            match hums.last_mut().filter(|hum| at - hum.end <= BREAK) {
                Some(hum) => hum.end = end,
                None => hums.push(at..end),
            }
        }
        at += STEP_SECONDS;
    }
    hums.retain(|hum| hum.end - hum.start >= SHORTEST);
    hums
}

fn sample(seconds: f32) -> usize {
    (seconds * THIN_RATE as f32) as usize
}

fn power(window: &[f32]) -> f32 {
    window.iter().map(|sample| sample * sample).sum::<f32>() / window.len() as f32
}

/// Насколько звук похож сам на себя через один период голоса: единица — повторяется точно.
fn likeness(near: &[f32]) -> f32 {
    let now = &near[..WINDOW];
    let own = power(now);
    PERIODS
        .map(|period| {
            let later = &near[period..period + WINDOW];
            let both = now.iter().zip(later).map(|(one, other)| one * other);
            both.sum::<f32>() / WINDOW as f32 / (own * power(later) + QUIET).sqrt()
        })
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const BLANK: u32 = 0;
    const SPACE: u32 = 1;
    const LETTER: f32 = 7.0;

    /// Слова по полсекунды: первое с нуля, второе с третьей секунды. Между ними — `filling`.
    fn heard(filling: impl Fn(f32) -> f32) -> (Vec<Range<f32>>, Vec<[f32; 2]>) {
        let voice = |time: f32| (TAU * 120.0 * time).sin() + 0.4 * (TAU * 240.0 * time).sin();
        let is_word = |time: f32| time < 0.5 || (3.0..3.5).contains(&time);
        let sound: Vec<f32> = (0..RATE * 4)
            .map(|sample| {
                let time = sample as f32 / RATE as f32;
                if is_word(time) {
                    voice(time)
                } else {
                    filling(time)
                }
            })
            .collect();
        // Ряд: номер самой вероятной буквы и её оценка.
        let rows = 0..RATE * 4 / HOP;
        let numbers: Vec<f32> = rows
            .flat_map(|row| {
                let is_letter = is_word(row as f32 * ROW_SECONDS) && row % 5 == 0;
                [if is_letter { LETTER } else { BLANK as f32 }, -0.1]
            })
            .collect();
        let scores = Scores {
            numbers: &numbers,
            width: 2,
        };
        let word = |seconds| Word {
            seconds,
            text: 0..0,
        };
        let mut words = [word(0.0..0.6), word(2.9..3.5)];
        let hums = between_words(&sound, &mut words, scores, [BLANK, SPACE]);
        let words = words.map(|word| [word.seconds.start, word.seconds.end]);
        (hums, words.to_vec())
    }

    fn drone(time: f32) -> f32 {
        0.5 * (TAU * 110.0 * time).sin()
    }

    #[test]
    fn a_voice_between_words_is_a_hum() {
        let (hums, words) = heard(|time| {
            if (1.0..1.6).contains(&time) {
                drone(time)
            } else {
                0.0
            }
        });
        let [hum] = &hums[..] else {
            panic!("{hums:?}");
        };
        assert!((hum.start - 1.0).abs() < 0.05, "{hum:?}");
        assert!((hum.end - 1.6).abs() < 0.05, "{hum:?}");
        assert_eq!(words, [[0.0, 0.6], [2.9, 3.5]]);
    }

    #[test]
    fn a_hum_close_to_a_word_takes_its_edge() {
        let (hums, words) = heard(|time| if time < 1.0 { drone(time) } else { 0.0 });
        assert_eq!(hums.len(), 1, "{hums:?}");
        assert_eq!(words[0][1], hums[0].start);
        assert!(words[0][1] > 0.45, "{words:?}");
    }

    #[test]
    fn silence_noise_and_a_faint_voice_are_not_hums() {
        assert_eq!(heard(|_| 0.0).0, []);
        // Шум без повторов: дыхание, вентилятор.
        let noise = |time: f32| {
            let sample = (time * RATE as f32).round() as u32;
            let mixed = (sample ^ 0x5bd1).wrapping_mul(0x9e37_79b1);
            let mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x85eb_ca77);
            (mixed >> 16) as f32 / 32_768.0 - 1.0
        };
        assert_eq!(heard(noise).0, []);
        assert_eq!(heard(|time| 0.05 * drone(time)).0, []);
    }

    #[test]
    fn a_word_the_network_missed_is_not_a_hum() {
        let sound: Vec<f32> = (0..RATE * 4)
            .map(|sample| drone(sample as f32 / RATE as f32))
            .collect();
        let rows = 0..RATE * 4 / HOP;
        let letters =
            rows.flat_map(|row| [if row == 5 || row == 170 { LETTER } else { 0.0 }, -0.1]);
        let numbers: Vec<f32> = letters.collect();
        let scores = Scores {
            numbers: &numbers,
            width: 2,
        };
        let word = |seconds| Word {
            seconds,
            text: 0..0,
        };
        let mut words = [word(0.0..0.3), word(1.5..1.8), word(3.3..3.6)];
        let known = words.clone();
        let hums = between_words(&sound, &mut words, scores, [BLANK, SPACE]);
        assert_eq!(hums, []);
        assert_eq!(words, known);
    }

    #[test]
    fn a_short_sound_is_a_part_of_the_word() {
        let short = |time: f32| {
            if (1.0..1.08).contains(&time) {
                drone(time)
            } else {
                0.0
            }
        };
        assert_eq!(heard(short).0, []);
    }
}
