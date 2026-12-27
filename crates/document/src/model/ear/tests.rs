use super::*;
use crate::model::time::TimeSpan;

/// Замеров в секунду.
const RATE: u32 = 100;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Гул силой `hum` и удары силой `beat` по 80 мс в начале каждой секунды.
fn song(hum: f32, beat: f32) -> Vec<f32> {
    let steps = (0..1_000).map(|step| {
        let level = if step % 100 < 8 { beat } else { hum };
        level * level
    });
    steps.collect()
}

/// Доля полной громкости в момент `at`, когда звучит весь файл.
fn share(levels: &Levels, at: f64) -> f32 {
    let whole = TimeSpan::new(Time::ZERO, seconds(10.0));
    let full = levels.full_within(&[whole]);
    full.map_or(0.0, |full| (levels.at(seconds(at)) / full).min(1.0))
}

#[test]
fn beats_are_heard_over_a_steady_hum() {
    let beats = Levels::new(&song(0.4, 0.9), RATE, Hears::Beats);
    assert!(share(&beats, 3.0) > 0.95, "удар полный");
    assert!(share(&beats, 3.6) < 1e-3, "гул клип не двигает");
    let loudness = Levels::new(&song(0.4, 0.9), RATE, Hears::Loudness);
    assert!((share(&loudness, 3.6) - 0.4 / 0.9).abs() < 0.01);
}

#[test]
fn a_quiet_song_moves_as_far_as_a_loud_one() {
    let loud = Levels::new(&song(0.0, 0.9), RATE, Hears::Loudness);
    let quiet = Levels::new(&song(0.0, 0.02), RATE, Hears::Loudness);
    for step in 0..40 {
        let at = 2.0 + f64::from(step) * 0.05;
        assert!((share(&loud, at) - share(&quiet, at)).abs() < 1e-4);
    }
}

/// Из громкой песни взяли тихое место: сильным считается удар этого места.
#[test]
fn only_the_used_part_of_a_song_counts() {
    let mut power = song(0.0, 0.9);
    for step in &mut power[..500] {
        *step *= 0.01;
    }
    let levels = Levels::new(&power, RATE, Hears::Loudness);
    let quiet = TimeSpan::new(Time::ZERO, seconds(5.0));
    let loud = TimeSpan::new(seconds(5.0), seconds(10.0));
    let full = |parts: &[TimeSpan]| levels.full_within(parts).unwrap();
    assert!((full(&[quiet]) - 0.09).abs() < 1e-3);
    assert!((full(&[quiet, loud]) - 0.9).abs() < 1e-3);
}

#[test]
fn silence_is_zero_and_a_lone_clap_is_not_the_whole_song() {
    let silent = Levels::new(&[1e-9; 500], RATE, Hears::Loudness);
    assert_eq!(share(&silent, 2.0), 0.0, "шум не раздувается");
    assert_eq!(share(&Levels::new(&[], RATE, Hears::Beats), 0.0), 0.0);

    let mut song = song(0.0, 0.5);
    song[950] = 1.0;
    let levels = Levels::new(&song, RATE, Hears::Loudness);
    assert_eq!(share(&levels, 3.02), 1.0, "обычные удары остались полными");
    assert_eq!(levels.at(seconds(-1.0)), 0.0);
    assert_eq!(levels.at(seconds(99.0)), 0.0);
}

#[test]
fn every_knob_reads_back_what_it_wrote() {
    let mut ear = Ear::new(EarSource::Everything, (20.0, 150.0));
    for (index, parameter) in EarParameter::ALL.into_iter().enumerate() {
        parameter.write(&mut ear, 21.0 + index as f32);
    }
    for (index, parameter) in EarParameter::ALL.into_iter().enumerate() {
        let wanted = parameter.described().limits().clamp(21.0 + index as f32);
        assert!(
            (parameter.read(&ear) - wanted).abs() < 1e-3,
            "{parameter:?}"
        );
    }
    EarParameter::Delay.write(&mut ear, -0.2);
    assert!((EarParameter::Delay.read(&ear) + 0.2).abs() < 1e-3);
}

#[test]
fn ready_ranges_are_told_from_own_ones() {
    let borders = PitchBorders::default();
    for range in PitchRange::ALL {
        let ear = Ear::new(EarSource::Everything, borders.of(range));
        assert_eq!(ear.range(borders), Some(range));
    }
    let own = Ear::new(EarSource::Everything, (300.0, 400.0));
    assert_eq!(own.range(borders), None);
}
