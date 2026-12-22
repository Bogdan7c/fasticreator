//! Как порезать длинную запись на куски, которые модель слушает целиком: резать по тихим местам,
//! чтобы не разорвать слово.
use super::RATE;
use std::ops::Range;

/// Громкость меряется такими шагами.
const STEP: usize = RATE as usize / 50;
/// Кусок не длиннее этого. До тридцати секунд модели оставлен запас: у самого края она
/// любит обрывать фразу.
const LONGEST: usize = 28 * RATE as usize / STEP;
/// Место разреза ищется не раньше этого: короткий кусок стоит столько же, сколько полный.
const SHORTEST: usize = 14 * RATE as usize / STEP;
/// Пауза, ширина которой сравнивается: короче неё бывает и тишина внутри слова.
const PAUSE: usize = 15;
/// Тише этого — цифровая тишина: слушать там нечего.
const NOTHING: f32 = 1e-6;
/// Столько тишины остаётся перед первым звуком.
const LEAD: usize = 10;
/// Насколько поздний разрез лучше раннего: в столько раз мощность может быть больше на каждый
/// шаг. За десять секунд набегает около двух децибел.
const LATER_IS_BETTER: f32 = 1.001;

/// Режет запись с частотой [`RATE`]. Места без единого звука в куски не попадают.
pub fn cut(sound: &[f32]) -> Vec<Range<usize>> {
    let power: Vec<f32> = sound.chunks(STEP).map(mean_power).collect();
    let mut pieces = Vec::new();
    let mut from = 0;
    while let Some(quiet) = power[from..].iter().position(|power| *power > NOTHING) {
        let start = from + quiet.saturating_sub(LEAD);
        let end = if power.len() - start <= LONGEST {
            power.len()
        } else {
            quietest(&power, start + SHORTEST..start + LONGEST)
        };
        pieces.push(start * STEP..(end * STEP).min(sound.len()));
        from = end;
    }
    pieces
}

/// Середина самой тихой паузы записи, номером отсчёта. У слишком короткой записи — её конец.
pub fn quiet_place(sound: &[f32]) -> usize {
    let power: Vec<f32> = sound.chunks(STEP).map(mean_power).collect();
    if power.len() <= PAUSE {
        return sound.len();
    }
    quietest(&power, 0..power.len()) * STEP
}

fn mean_power(samples: &[f32]) -> f32 {
    let finite = samples.iter().filter(|sample| sample.is_finite());
    finite.map(|sample| sample * sample).sum::<f32>() / samples.len() as f32
}

/// Середина самой тихой паузы.
fn quietest(power: &[f32], within: Range<usize>) -> usize {
    let first = within.start;
    let places = within.start..within.end - PAUSE;
    let loudness = |place: usize| {
        let pause: f32 = power[place..place + PAUSE].iter().sum();
        // Крохотная добавка: в полной тишине тоже выигрывает поздний разрез.
        (pause + NOTHING) / LATER_IS_BETTER.powi((place - first) as i32)
    };
    let best = places.min_by(|one, other| loudness(*one).total_cmp(&loudness(*other)));
    best.unwrap_or(within.end) + PAUSE / 2
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: usize = RATE as usize;

    /// Ровный гул, в котором эти места молчат.
    fn hum(seconds: usize, quiet: &[Range<f32>]) -> Vec<f32> {
        (0..seconds * SECOND)
            .map(|sample| {
                let time = sample as f32 / RATE as f32;
                let is_quiet = quiet.iter().any(|range| range.contains(&time));
                if is_quiet {
                    0.0
                } else {
                    (sample as f32 * 0.3).sin() * 0.2
                }
            })
            .collect()
    }

    fn seconds(piece: &Range<usize>) -> (f32, f32) {
        (
            piece.start as f32 / RATE as f32,
            piece.end as f32 / RATE as f32,
        )
    }

    #[test]
    fn cuts_land_in_pauses() {
        let pieces = cut(&hum(60, &[10.0..10.5, 20.0..20.5, 24.0..24.1, 45.0..45.4]));
        assert_eq!(pieces.len(), 3);
        let (_, first) = seconds(&pieces[0]);
        let (_, second) = seconds(&pieces[1]);
        assert!((20.0..20.5).contains(&first), "{first}");
        assert!((45.0..45.4).contains(&second), "{second}");
    }

    #[test]
    fn nothing_audible_is_lost_and_nothing_is_too_long() {
        let sound = hum(200, &[]);
        let pieces = cut(&sound);
        assert_eq!(
            (pieces[0].start, pieces.last().unwrap().end),
            (0, sound.len())
        );
        assert!(pieces.windows(2).all(|pair| pair[0].end == pair[1].start));
        assert!(pieces.iter().all(|piece| piece.len() <= 28 * SECOND));
    }

    #[test]
    fn the_quiet_place_is_inside_the_pause() {
        let place = quiet_place(&hum(20, &[3.0..3.1, 12.0..12.5]));
        assert!(
            (12 * SECOND..12 * SECOND + SECOND / 2).contains(&place),
            "{place}"
        );
        assert_eq!(quiet_place(&[0.1; 100]), 100);
    }

    #[test]
    fn silence_is_not_listened_to() {
        assert_eq!(cut(&[]), []);
        assert_eq!(cut(&hum(100, &[0.0..100.0])), []);
        let pieces = cut(&hum(100, &[0.0..70.0]));
        assert_eq!(pieces.len(), 2);
        assert!((69.7..70.0).contains(&seconds(&pieces[0]).0));
    }
}
