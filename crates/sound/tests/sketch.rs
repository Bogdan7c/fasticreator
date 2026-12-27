//! Набросок ролика из одной партитуры и встроенных узлов: слышны ли в числах начало, нарастание и финал. Красоты числа
//! не доказывают, её проверяют на слух: `FASTICREATOR_SKETCH=путь.wav cargo test -p sound --test sketch` пишет файл.
#[path = "../samples/sketch/mod.rs"]
mod sketch;
mod support;

use sketch::*;
use std::sync::LazyLock;
use support::*;

/// Сорок секунд музыки считаются один раз на все проверки.
static SOUND: LazyLock<Sound> = LazyLock::new(|| {
    let sketch = sketch();
    let frames = (sketch.seconds * f64::from(RATE)) as usize;
    let mut player = Player::new(&sketch.graph, &sketch.score, RATE);
    let latency = player.timing().latency as usize;
    let mut sound = player.play(0, frames + latency, &[LONGEST], SILENCE);
    sound.frames.drain(..latency);
    sound
});

fn part([from, to]: [f64; 2]) -> Sound {
    SOUND.part(from, to)
}

/// Громкость растёт от части к части, перед ударом всё смолкает, а удар — самое громкое место.
#[test]
fn it_grows_falls_silent_and_strikes() {
    let level = |range| part(range).loudness_db();
    let (intro, early) = (level(INTRO), level(EARLY_BUILD));
    let (middle, late) = (level(MIDDLE_BUILD), level(LATE_BUILD));
    let (pause, blow) = (level(PAUSE), level(BLOW));
    let told = format!("{intro:.1} {early:.1} {middle:.1} {late:.1} | {pause:.1} | {blow:.1}");
    assert!(
        early > intro + 8.0 && middle > early + 2.0 && late > middle + 2.0,
        "{told}"
    );
    assert!(pause < late - 35.0 && blow > late + 2.5, "{told}");
    // Удар приходит из тишины сразу, на своём месте.
    let before = SOUND.part(BLOW[0] - 0.02, BLOW[0]).loudness_db();
    let after = SOUND.part(BLOW[0], BLOW[0] + 0.02).loudness_db();
    assert!(after > before + 35.0, "{before:.1} и {after:.1}");
}

/// Пики целы: ни один отсчёт не дошёл до полного размаха, и испорченных чисел нет.
#[test]
fn its_peaks_are_whole() {
    assert!(SOUND.is_finite());
    assert!((0.7..0.99).contains(&SOUND.peak()), "{}", SOUND.peak());
    // Слушают только целый звук: испорченный в файл не попадёт.
    if let Ok(path) = std::env::var("FASTICREATOR_SKETCH") {
        std::fs::write(path, wave_file(&SOUND)).unwrap();
    }
}

/// Звук полон: в разгаре и в ударе слышны и низ, и середина, и воздух сверху.
#[test]
fn it_fills_the_whole_range() {
    for (about, range) in [("разгар", LATE_BUILD), ("удар", BLOW)] {
        let spectrum = part(range).spectrum();
        let whole = spectrum.band(20.0, 20_000.0);
        for [from, to] in [
            [30.0, 120.0],
            [120.0, 500.0],
            [500.0, 2000.0],
            [2000.0, 6000.0],
            [6000.0, 16_000.0],
        ] {
            let share = decibels(spectrum.band(from, to) / whole);
            assert!(share > -40.0, "{about}, {from}–{to} Гц: {share:.1} дБ");
        }
    }
}

/// Стерео живое, но не разваливается: каналы разные, а сложенные вместе не гасят друг друга.
#[test]
fn it_is_wide_and_survives_mono() {
    for range in [INTRO, LATE_BUILD, BLOW] {
        let sound = part(range);
        let (left, right) = (sound.channel(0), sound.channel(1));
        let power = |samples: &[f64]| samples.iter().map(|one| one * one).sum::<f64>();
        let along: f64 = left
            .iter()
            .zip(&right)
            .map(|(one, other)| one * other)
            .sum();
        let likeness = along / (power(&left) * power(&right)).sqrt();
        assert!((0.1..0.99).contains(&likeness), "{range:?}: {likeness:.3}");
        let balance = decibels((power(&left) / power(&right)).sqrt());
        assert!(balance.abs() < 1.5, "{range:?}: перекос {balance:.1} дБ");
    }
}

/// Начало дышит: между каплями и ветром есть тишина. В конце остаётся одна ясная нота, ре, и она уходит в тишину.
#[test]
fn it_breathes_and_ends_on_one_clear_note() {
    let moments =
        (0..18).map(|step| SOUND.part(f64::from(step) * 0.5, f64::from(step) * 0.5 + 0.5));
    let levels: Vec<f64> = moments.map(|moment| moment.loudness_db()).collect();
    let quietest = levels.iter().copied().fold(0.0, f64::min);
    let loudest = levels.iter().copied().fold(-120.0, f64::max);
    assert!(quietest < -50.0 && loudest > -32.0, "{levels:.1?}");
    let last = SOUND.part(LAST_NOTE + 0.3, LAST_NOTE + 2.3).spectrum();
    let (hertz, loudness) = last.loudest(100.0, 5000.0);
    assert!(
        (hertz - sound::Pitch(74.0).hertz()).abs() < 3.0,
        "{hertz:.1} Гц"
    );
    let others = last
        .loudest(100.0, 540.0)
        .1
        .max(last.loudest(640.0, 1100.0).1);
    assert!(
        others < loudness * 0.25,
        "{:.1} дБ рядом",
        decibels(others / loudness)
    );
    let end = SOUND.part(SECONDS - 0.5, SECONDS).loudness_db();
    assert!(end < -80.0, "{end:.1} дБ в самом конце");
}

/// Щелчков нет там, где ничего не начинается: ни в паузе, ни в хвосте после последней ноты. Щелчок — это весь верх
/// сразу, а верх здесь давно стих.
#[test]
fn nothing_clicks_where_nothing_begins() {
    for range in [PAUSE, [LAST_NOTE + 1.0, SECONDS]] {
        let middle = part(range).middle();
        let moments = middle.windows(512).step_by(256);
        let above = moments.map(|moment| Spectrum::of(moment, RATE).band(9000.0, 24_000.0));
        let worst = decibels(above.fold(0.0, f64::max));
        assert!(worst < -75.0, "{range:?}: {worst:.1} дБ");
    }
}
