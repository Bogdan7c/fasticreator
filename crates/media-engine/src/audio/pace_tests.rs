//! Звук клипа, у которого скорость меняется по ходу или ведёт за собой высоту.
use super::*;

/// Окно может отойти от своего места на сотую секунды; кусок рядом — ещё на столько же.
const SYNC: f64 = 0.02;

/// Чистый тон, по которому слышна высота.
fn tone(hertz: u32) -> PathBuf {
    media(
        &format!("tone-{hertz}.wav"),
        &format!(
            "-f lavfi -i sine=frequency={hertz}:sample_rate=48000:duration=8 -ac 2 -c:a pcm_f32le"
        ),
    )
}

/// Отрезки `(начало в клипе, момент исходника, скорость)`.
fn varying(stretches: &[(f64, f64, f64)]) -> Pace {
    Pace::Varying(
        stretches
            .iter()
            .map(|(offset, source, speed)| Stretch {
                offset: seconds(*offset),
                source: seconds(*source),
                speed: *speed,
            })
            .collect(),
    )
}

/// Обычный ход, вчетверо медленнее и вчетверо быстрее.
fn ramped(path: PathBuf) -> AudioClip {
    let mut clip = audio_clip(1, path, 0.0, 6.0, 0.0);
    clip.segment.pace = varying(&[(0.0, 0.0, 1.0), (1.0, 1.0, 0.25), (5.0, 2.0, 4.0)]);
    clip
}

fn with_pitch(mut clip: AudioClip, pitch: Pitch) -> AudioClip {
    clip.segment.pitch = pitch;
    clip
}

/// Частота по числу переходов через ноль вверх.
fn hertz(heard: &[f32]) -> f64 {
    let rises = heard
        .windows(2)
        .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0);
    rises.count() as f64 / (heard.len() as f64 / RATE as f64)
}

/// Самый большой скачок между соседними отсчётами: щелчок виден сразу.
fn steepest(heard: &[f32]) -> f32 {
    heard
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn sound_stays_with_the_picture_through_every_change_of_speed() {
    let clip = ramped(ramp("wav", "pcm_f32le"));
    for pitch in [Pitch::Keep, Pitch::FollowSpeed] {
        let timeline = with_clips(vec![with_pitch(clip.clone(), pitch)]);
        let heard = listen(&mut AudioMixer::new(), &timeline, 0.0, 5.9);
        for tenth in 1..59 {
            let at = f64::from(tenth) / 10.0;
            let source = clip.segment.source_time(seconds(at)).as_secs_f64();
            // Секунда исходника — это 0,1 громкости.
            let index = (at * RATE as f64) as usize;
            close(heard[index], source / 10.0, SYNC / 10.0 + 0.004 / 10.0);
        }
    }
}

#[test]
fn the_voice_keeps_its_pitch_unless_told_to_follow_the_speed() {
    let clip = ramped(tone(440));
    let heard = |pitch| {
        let timeline = with_clips(vec![with_pitch(clip.clone(), pitch)]);
        listen(&mut AudioMixer::new(), &timeline, 0.0, 5.9)
    };
    let pitches = |heard: &[f32]| {
        [(0.2, 0.9), (1.5, 4.5), (5.2, 5.8)].map(|(from, to): (f64, f64)| {
            hertz(&heard[(from * RATE as f64) as usize..(to * RATE as f64) as usize])
        })
    };
    let kept = heard(Pitch::Keep);
    for found in pitches(&kept) {
        assert!((found - 440.0).abs() < 8.0, "{found}");
    }
    let followed = heard(Pitch::FollowSpeed);
    for (found, expected) in pitches(&followed).into_iter().zip([440.0, 110.0, 1760.0]) {
        assert!(
            (found - expected).abs() < expected * 0.02,
            "{found} вместо {expected}"
        );
    }
    // Ни на склейках окон, ни на сменах скорости звук не щёлкает: круче самого тона не бывает.
    let loudest = kept.iter().copied().fold(0.0, f32::max);
    let slope = |hertz: f32| loudest * std::f32::consts::TAU * hertz / RATE as f32;
    assert!(steepest(&kept) < slope(440.0) * 1.5, "{}", steepest(&kept));
    assert!(
        steepest(&followed) < slope(1760.0) * 1.2,
        "{}",
        steepest(&followed)
    );
}

/// Ускорение вчетверо подняло бы тон выше слышимого: он обязан исчезнуть, а не загудеть внизу.
#[test]
fn a_fast_clip_does_not_turn_high_sound_into_a_false_low_one() {
    let mut clip = with_pitch(audio_clip(1, tone(9000), 0.0, 1.5, 0.0), Pitch::FollowSpeed);
    clip.segment.pace = steady(4);
    let heard = listen(&mut AudioMixer::new(), &with_clips(vec![clip]), 0.0, 1.4);
    let loudest = heard[RATE / 10..]
        .iter()
        .fold(0.0_f32, |top, now| top.max(now.abs()));
    assert!(loudest < 0.003, "{loudest}");
}

#[test]
fn playback_may_start_anywhere_and_go_backward() {
    let path = ramp("wav", "pcm_f32le");
    let forward = ramped(path.clone());
    let mut backward = audio_clip(2, path, 0.0, 4.0, 3.0);
    backward.segment.pace = varying(&[(0.0, 3.0, -2.0), (1.0, 1.0, -0.25)]);
    for clip in [forward, backward] {
        for pitch in [Pitch::Keep, Pitch::FollowSpeed] {
            let timeline = with_clips(vec![with_pitch(clip.clone(), pitch)]);
            for start in [0.0, 0.93, 2.4, 3.5] {
                let heard = listen(&mut AudioMixer::new(), &timeline, start, 0.3);
                for index in (0..heard.len()).step_by(997) {
                    let at = start + index as f64 / RATE as f64;
                    let source = clip.segment.source_time(seconds(at)).as_secs_f64();
                    close(heard[index], source / 10.0, SYNC / 10.0 + 0.004 / 10.0);
                }
            }
        }
    }
}

/// На обычной скорости растягивать нечего: звук проходит без единой склейки.
#[test]
fn normal_stretches_sound_exactly_like_the_file() {
    let path = tone(440);
    let mut clip = audio_clip(1, path.clone(), 0.0, 6.0, 0.0);
    clip.segment.pace = varying(&[(0.0, 0.0, 1.0), (4.0, 4.0, 2.0)]);
    let heard = listen(&mut AudioMixer::new(), &with_clips(vec![clip]), 0.0, 3.5);
    let plain = with_clips(vec![audio_clip(1, path, 0.0, 6.0, 0.0)]);
    let expected = listen(&mut AudioMixer::new(), &plain, 0.0, 3.5);
    for (index, (heard, expected)) in heard.iter().zip(&expected).enumerate() {
        assert!((heard - expected).abs() < 1e-5, "отсчёт {index}");
    }
}

/// Скорость поправили, пока клип звучит: слышно сразу новую.
#[test]
fn a_change_of_speed_is_heard_at_once() {
    let mut mixer = AudioMixer::new();
    let mut clip = ramped(ramp("wav", "pcm_f32le"));
    listen(&mut mixer, &with_clips(vec![clip.clone()]), 0.0, 2.0);
    clip.segment.pace = varying(&[(0.0, 0.0, 1.0), (1.0, 1.0, 3.0)]);
    let heard = listen(&mut mixer, &with_clips(vec![clip]), 2.0, 0.5);
    close(heard[READ_AHEAD], 0.4, SYNC / 10.0 + 2e-3);
}

/// Сколько процессорного времени стоит секунда звука одного клипа. Запускать в release:
/// `cargo test --release -p media-engine --lib sound_cost -- --ignored --nocapture`.
#[test]
#[ignore = "замер скорости"]
fn sound_cost() {
    const LENGTH: f64 = 7.0;
    let voice = tone(440);
    for (name, speed) in [("4x", 4.0), ("2x", 2.0), ("0.5x", 0.5), ("0.1x", 0.1)] {
        for pitch in [Pitch::Keep, Pitch::FollowSpeed] {
            let length = LENGTH.min(7.5 / speed);
            let mut clip = with_pitch(audio_clip(1, voice.clone(), 0.0, length, 0.0), pitch);
            clip.segment.pace = varying(&[(0.0, 0.0, speed)]);
            let timeline = with_clips(vec![clip]);
            let mut mixer = AudioMixer::new();
            // Открытие файла в счёт не идёт.
            listen(&mut mixer, &timeline, 0.0, 0.1);
            let started = std::time::Instant::now();
            let heard = listen(&mut mixer, &timeline, 0.1, length - 0.2);
            let played = heard.len() as f64 / RATE as f64;
            let share = started.elapsed().as_secs_f64() / played * 100.0;
            println!("{name} {pitch:?}: {share:.2} % одного ядра");
        }
    }
}
