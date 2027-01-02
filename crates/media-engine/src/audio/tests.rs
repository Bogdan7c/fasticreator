use super::*;
use crate::{test_support::*, timeline::*};
use std::{path::PathBuf, sync::Arc};

#[path = "handover_tests.rs"]
mod handover;
#[path = "mixing_tests.rs"]
mod mixing;
#[path = "pace_tests.rs"]
mod pace;
#[path = "rewritten_tests.rs"]
mod rewritten;

const RATE: usize = 48_000;
/// Столько отсчётов лимитер уже прочитал вперёд: правка слышна сразу после них.
const READ_AHEAD: usize = RATE / 200 + super::true_peak::TruePeak::DELAY;

/// Громкость линейно растёт на 0,1 в секунду: по значению виден момент исходника.
fn ramp(extension: &str, codec: &str) -> PathBuf {
    media(
        &format!("ramp.{extension}"),
        &format!("-f lavfi -i aevalsrc=t/10|t/10:s=48000:d=8 -c:a {codec}"),
    )
}

fn with_clips(clips: Vec<AudioClip>) -> Timeline {
    let mut timeline = timeline(Vec::new());
    timeline.audio_clips = clips;
    timeline
}

/// Левый канал с начала `start` секунд, прочитанный блоками, как это делает звуковая карта.
fn listen(mixer: &mut AudioMixer, timeline: &Timeline, start: f64, length: f64) -> Vec<f32> {
    const BLOCK: usize = 1000;
    let first = (start * RATE as f64) as i64;
    let mut heard = Vec::new();
    let mut block = vec![0.0; BLOCK * 2];
    for index in 0..((length * RATE as f64) as usize / BLOCK) {
        let issues = mixer.mix(
            timeline,
            timeline.audio,
            first + (index * BLOCK) as i64,
            &mut block,
        );
        assert_eq!(issues, vec![]);
        heard.extend(block.iter().step_by(2));
    }
    heard
}

fn close(actual: f32, expected: f64, tolerance: f64) {
    assert!(
        (f64::from(actual) - expected).abs() < tolerance,
        "{actual} вместо {expected}"
    );
}

#[test]
fn sound_starts_and_seeks_with_sample_accuracy() {
    let timeline = with_clips(vec![audio_clip(1, ramp("wav", "pcm_f32le"), 1.0, 3.0, 2.0)]);
    let mut mixer = AudioMixer::new();
    // Подряд через начало клипа, затем прыжок вперёд и назад.
    for (start, length) in [(0.5, 1.0), (2.25, 0.5), (1.1, 0.25)] {
        for (index, sample) in listen(&mut mixer, &timeline, start, length)
            .iter()
            .enumerate()
        {
            let at = start + index as f64 / RATE as f64;
            let expected = if at < 1.0 - 1e-9 {
                0.0
            } else {
                (at - 1.0 + 2.0) / 10.0
            };
            // Допуск меньше половины отсчёта.
            close(*sample, expected, 1e-6);
        }
    }
}

#[test]
fn compressed_sound_keeps_its_time_after_a_seek() {
    for (extension, codec) in [("m4a", "aac"), ("mkv", "libopus"), ("mp3", "libmp3lame")] {
        // Щелчок на третьей секунде: виден сдвиг времени.
        let path = media(
            &format!("click.{extension}"),
            &format!(
                "-f lavfi -i aevalsrc=if(between(t\\,3\\,3.02)\\,0.8*sin(2*PI*1000*t)):s=48000:d=5 -ac 2 -b:a 192k -c:a {codec}"
            ),
        );
        let timeline = with_clips(vec![audio_clip(1, path, 0.0, 5.0, 0.0)]);
        for start in [0.0, 2.5] {
            let heard = listen(&mut AudioMixer::new(), &timeline, start, 1.0 + 2.5 - start);
            let onset = heard.iter().position(|sample| sample.abs() > 0.3);
            let onset = onset.expect("щелчок потерян") as f64 / RATE as f64 + start;
            assert!(
                (onset - 3.0).abs() < 0.004,
                "{extension} с {start}: щелчок в {onset}"
            );
        }
    }
}

#[test]
fn clips_are_summed_with_volume_speed_and_fades() {
    let path = ramp("wav", "pcm_f32le");
    let mut loud = audio_clip(1, path.clone(), 0.0, 2.0, 1.0);
    loud.style = Arc::new(FixedStyle(VisualStyle::default(), 0.5));
    let mut faded = audio_clip(2, path.clone(), 0.0, 2.0, 4.0);
    faded.fade_in = seconds(1.0);
    let heard = listen(
        &mut AudioMixer::new(),
        &with_clips(vec![loud, faded]),
        0.0,
        1.5,
    );
    close(heard[0], 0.05, 1e-4);
    close(heard[RATE * 5 / 4], 0.5 * 0.225 + 0.525, 1e-3);

    let mut fast = audio_clip(3, path, 0.0, 3.0, 0.0);
    fast.segment.pace = steady(2);
    let heard = listen(&mut AudioMixer::new(), &with_clips(vec![fast]), 0.0, 2.0);
    // Через секунду на двойной скорости звучит вторая секунда файла.
    close(heard[RATE], 0.2, 0.01);
}

/// Сумма внутри сведения не режется по полной шкале: шина между дорожками дробная, а ограничивает только выход проекта. Выход
/// здесь приглушён вчетверо, чтобы лимитер не вмешался: срежь шина сумму раньше, наружу вышло бы вчетверо меньше полной шкалы.
#[test]
fn the_bus_keeps_what_rises_above_full_scale() {
    let path = ramp("wav", "pcm_f32le");
    let loud = |id| {
        let mut clip = audio_clip(id, path.clone(), 0.0, 2.0, 4.0);
        clip.style = Arc::new(FixedStyle(VisualStyle::default(), 4.0));
        clip
    };
    let mut clips = with_clips(vec![loud(1), loud(2)]);
    clips.master.gain = 0.25;
    let heard = listen(&mut AudioMixer::new(), &clips, 0.0, 0.5);
    // Исходник на четвёртой секунде даёт 0,4: вчетверо громче и два таких клипа — 3,2, а после выхода 0,8.
    close(heard[0], 3.2 * 0.25, 1e-3);
}

#[test]
fn backward_sound_is_sample_accurate_and_keeps_the_channels() {
    let path = media(
        "stereo-ramp.wav",
        "-f lavfi -i aevalsrc=t/10|-t/10:s=48000:d=8 -c:a pcm_f32le",
    );
    let mut clip = audio_clip(1, path, 0.0, 6.0, 4.0);
    clip.segment.pace = steady(-1);
    let timeline = with_clips(vec![clip.clone()]);
    let mut mixer = AudioMixer::new();
    // Подряд через стыки кусков, прыжок и начало файла, за которым тишина.
    for (start, length) in [(0.0, 1.5), (2.3, 0.6), (3.5, 1.0)] {
        for (index, sample) in listen(&mut mixer, &timeline, start, length)
            .iter()
            .enumerate()
        {
            let at = start + (index + 1) as f64 / RATE as f64;
            close(*sample, (4.0 - at).max(0.0) / 10.0, 1e-5);
        }
    }
    let mut block = [0.0; 4];
    mixer.mix(&timeline, timeline.audio, 0, &mut block);
    assert!(block[0] > 0.0 && block[1] < 0.0, "{block:?}");

    clip.segment.pace = steady(0);
    let frozen = listen(&mut AudioMixer::new(), &with_clips(vec![clip]), 0.0, 0.5);
    assert!(frozen.iter().all(|sample| *sample == 0.0));
}

#[test]
fn effects_change_the_spectrum() {
    let path = media(
        "tone.wav",
        "-f lavfi -i sine=frequency=200:sample_rate=48000:duration=4 -ac 2 -c:a pcm_f32le",
    );
    let level = |effects: Vec<AudioEffect>| {
        let mut clip = audio_clip(1, path.clone(), 0.0, 4.0, 0.0);
        clip.effects = effects.into();
        let heard = listen(&mut AudioMixer::new(), &with_clips(vec![clip]), 1.0, 1.0);
        (heard.iter().map(|sample| sample * sample).sum::<f32>() / heard.len() as f32).sqrt()
    };
    let plain = level(Vec::new());
    assert!(plain > 0.05, "{plain}");
    assert!(
        level(vec![AudioEffect::HighPass {
            frequency_hz: 2000.0
        }]) < plain * 0.1
    );
    assert!(
        level(vec![AudioEffect::LowPass {
            frequency_hz: 2000.0
        }]) > plain * 0.9
    );
    let equalizer = AudioEffect::Equalizer {
        low_db: 0.0,
        mid_db: 0.0,
        high_db: 0.0,
    };
    assert!((level(vec![equalizer]) / plain - 1.0).abs() < 0.02);
    let compressor = AudioEffect::Compressor {
        threshold_db: -40.0,
        ratio: 10.0,
    };
    assert!(level(vec![compressor]) < plain * 0.7);
    let cleaner = AudioEffect::NoiseReduction { strength: 0.5 };
    assert!(level(vec![cleaner]) > plain * 0.5);
}

#[test]
fn broken_clip_is_reported_once_and_others_sound() {
    let lost = PathBuf::from("/nonexistent/lost.wav");
    let timeline = with_clips(vec![
        audio_clip(1, lost.clone(), 0.0, 2.0, 0.0),
        audio_clip(2, ramp("wav", "pcm_f32le"), 0.0, 2.0, 3.0),
    ]);
    let mut mixer = AudioMixer::new();
    let mut block = [0.0; 512];
    let issues = mixer.mix(&timeline, timeline.audio, 0, &mut block);
    assert_eq!(
        issues,
        vec![LayerIssue {
            clip: 1,
            error: EngineError::SourceMissing(lost)
        }]
    );
    assert!(block[0] > 0.29);
    assert_eq!(
        mixer.mix(&timeline, timeline.audio, 256, &mut block),
        vec![]
    );
    mixer.retry_broken();
    assert_eq!(
        mixer.mix(&timeline, timeline.audio, 512, &mut block).len(),
        1
    );
}

fn tone(frequency: u32) -> PathBuf {
    media(
        &format!("tone-{frequency}.wav"),
        &format!(
            "-f lavfi -i sine=frequency={frequency}:sample_rate=48000:duration=6 -ac 2 -c:a pcm_f32le"
        ),
    )
}

fn layer(id: u64, height: usize, start: f64, end: f64, effects: Vec<AudioEffect>) -> AudioLayer {
    AudioLayer {
        id,
        height,
        range: range(start, end),
        style: Arc::new(FixedStyle(VisualStyle::default(), 1.0)),
        effects: effects.into(),
        fade_in: MediaTime::ZERO,
        fade_out: MediaTime::ZERO,
    }
}

fn loudness(heard: &[f32]) -> f32 {
    (heard.iter().map(|sample| sample * sample).sum::<f32>() / heard.len() as f32).sqrt()
}

fn cut_low() -> Vec<AudioEffect> {
    vec![AudioEffect::HighPass {
        frequency_hz: 4000.0,
    }]
}

#[test]
fn layer_changes_only_the_tracks_beneath_it_and_only_in_its_time() {
    let low = audio_clip(1, tone(200), 0.0, 6.0, 0.0);
    let mut above = audio_clip(2, tone(210), 0.0, 6.0, 0.0);
    above.height = 2;
    let mut timeline = with_clips(vec![low.clone()]);
    timeline.audio_layers = vec![layer(9, 1, 1.0, 3.0, cut_low())];
    let mut mixer = AudioMixer::new();
    // Подряд через оба края слоя: блоки по тысяче отсчётов режутся точно по нему.
    let heard = listen(&mut mixer, &timeline, 0.0, 4.0);
    let part = |from: f64, to: f64| {
        loudness(&heard[(from * RATE as f64) as usize..(to * RATE as f64) as usize])
    };
    let plain = part(0.2, 0.9);
    assert!(plain > 0.05, "{plain}");
    assert!(part(1.1, 2.9) < plain * 0.1);
    assert!((part(3.1, 3.9) / plain - 1.0).abs() < 0.02);
    // Вне слоя звук совпадает с монтажом без него до отсчёта.
    let bare = with_clips(vec![low.clone()]);
    let clean = listen(&mut AudioMixer::new(), &bare, 0.0, 4.0);
    assert_eq!(heard[..RATE], clean[..RATE]);
    assert_eq!(heard[RATE * 3..], clean[RATE * 3..]);

    let mut with_above = timeline.clone();
    with_above.audio_clips = vec![low, above];
    let heard = listen(&mut AudioMixer::new(), &with_above, 1.5, 1.0);
    assert!(
        (loudness(&heard) / plain - 1.0).abs() < 0.05,
        "клип над слоем не тронут"
    );
}

#[test]
fn fade_of_a_layer_returns_the_original_sound_and_volume_scales_the_result() {
    let mut timeline = with_clips(vec![audio_clip(1, ramp("wav", "pcm_f32le"), 0.0, 4.0, 2.0)]);
    // Без эффектов слышна только громкость слоя.
    let mut half = layer(9, 1, 0.0, 4.0, Vec::new());
    half.style = Arc::new(FixedStyle(VisualStyle::default(), 0.5));
    half.fade_in = seconds(2.0);
    timeline.audio_layers = vec![half];
    let heard = listen(&mut AudioMixer::new(), &timeline, 0.0, 3.0);
    close(heard[0], 0.2, 1e-4);
    close(heard[RATE], 0.3 * 0.75, 1e-3);
    close(heard[RATE * 5 / 2], 0.45 * 0.5, 1e-3);
}

#[test]
fn layers_stack_and_a_changed_effect_does_not_lose_the_place() {
    let mut timeline = with_clips(vec![audio_clip(1, ramp("wav", "pcm_f32le"), 0.0, 4.0, 2.0)]);
    let halved = |id, height| {
        let mut layer = layer(id, height, 0.0, 4.0, Vec::new());
        layer.style = Arc::new(FixedStyle(VisualStyle::default(), 0.5));
        layer
    };
    // Два слоя на одной дорожке и третий выше: каждый меняет итог предыдущих.
    timeline.audio_layers = vec![halved(7, 1), halved(8, 1), halved(9, 2)];
    let mut mixer = AudioMixer::new();
    let heard = listen(&mut mixer, &timeline, 0.0, 1.0);
    close(heard[RATE / 2], 0.25 / 8.0, 1e-4);

    // Эквалайзер с нулями звук не меняет: виден только сдвиг, если он есть.
    timeline.audio_layers[2].effects = vec![AudioEffect::Equalizer {
        low_db: 0.0,
        mid_db: 0.0,
        high_db: 0.0,
    }]
    .into();
    let heard = listen(&mut mixer, &timeline, 1.0, 1.0);
    close(heard[RATE / 2], 0.35 / 8.0, 1e-3);
}

#[test]
fn noise_reduction_keeps_the_sound_in_time() {
    let path = media(
        "click.wav",
        "-f lavfi -i aevalsrc=if(between(t\\,3\\,3.02)\\,0.8*sin(2*PI*1000*t)):s=48000:d=5 -ac 2 -c:a pcm_f32le",
    );
    let cleaner = vec![AudioEffect::NoiseReduction { strength: 0.3 }];
    let mut on_clip = with_clips(vec![audio_clip(1, path, 0.0, 5.0, 0.0)]);
    let mut on_layer = on_clip.clone();
    on_clip.audio_clips[0].effects = cleaner.clone().into();
    on_layer.audio_layers = vec![layer(9, 1, 0.0, 5.0, cleaner)];
    for (name, timeline) in [("клип", on_clip), ("слой", on_layer)] {
        let heard = listen(&mut AudioMixer::new(), &timeline, 2.0, 2.0);
        let onset = heard.iter().position(|sample| sample.abs() > 0.3);
        let onset = onset.expect("щелчок потерян") as f64 / RATE as f64 + 2.0;
        assert!((onset - 3.0).abs() < 0.004, "{name}: щелчок в {onset}");
    }
}

#[test]
fn lost_file_beneath_a_layer_is_named_once_and_the_rest_sounds() {
    let lost = PathBuf::from("/nonexistent/lost.wav");
    let mut timeline = with_clips(vec![
        audio_clip(1, lost, 0.0, 4.0, 0.0),
        audio_clip(2, ramp("wav", "pcm_f32le"), 0.0, 4.0, 3.0),
    ]);
    timeline.audio_layers = vec![layer(9, 1, 0.0, 0.01, Vec::new())];
    let mut mixer = AudioMixer::new();
    let mut block = [0.0; 4096];
    let issues = mixer.mix(&timeline, timeline.audio, 0, &mut block);
    assert_eq!(
        issues.iter().map(|issue| issue.clip).collect::<Vec<_>>(),
        [1]
    );
    assert!(block[0] > 0.29 && block[4094] > 0.29);
    assert_eq!(
        mixer.mix(&timeline, timeline.audio, 2048, &mut block),
        vec![]
    );
}

/// Ручка, которая линейно идёт от значения в начале звука к значению через `seconds` секунд.
struct Sweep<F> {
    effect: F,
    from: f64,
    to: f64,
    seconds: f64,
}

impl<F> std::fmt::Debug for Sweep<F> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{}..{}", self.from, self.to)
    }
}

impl<F: Fn(f64) -> AudioEffect + Send + Sync> EffectSource<AudioEffect> for Sweep<F> {
    fn effects_at(&self, at: Moment<'_>) -> Vec<AudioEffect> {
        let share = (at.at.as_secs_f64() / self.seconds).clamp(0.0, 1.0);
        vec![(self.effect)(self.from + (self.to - self.from) * share)]
    }
}

/// Каждая ручка каждого эффекта крутится у работающего фильтра и приходит туда же, где он
/// оказался бы, будь это значение постоянным.
#[test]
fn animated_sound_knobs_reach_their_values_without_clicks() {
    type Make = fn(f64) -> AudioEffect;
    let knobs: [(&str, u32, f64, f64, Make); 8] = [
        ("low", 60, -20.0, 6.0, |low_db| AudioEffect::Equalizer {
            low_db,
            mid_db: 0.0,
            high_db: 0.0,
        }),
        ("mid", 1000, -20.0, 6.0, |mid_db| AudioEffect::Equalizer {
            low_db: 0.0,
            mid_db,
            high_db: 0.0,
        }),
        ("high", 6000, -20.0, 6.0, |high_db| AudioEffect::Equalizer {
            low_db: 0.0,
            mid_db: 0.0,
            high_db,
        }),
        ("threshold", 200, 0.0, -45.0, |threshold_db| {
            AudioEffect::Compressor {
                threshold_db,
                ratio: 8.0,
            }
        }),
        ("ratio", 200, 1.0, 15.0, |ratio| AudioEffect::Compressor {
            threshold_db: -40.0,
            ratio,
        }),
        ("high-pass", 200, 20.0, 1000.0, |frequency_hz| {
            AudioEffect::HighPass { frequency_hz }
        }),
        ("low-pass", 1000, 10_000.0, 200.0, |frequency_hz| {
            AudioEffect::LowPass { frequency_hz }
        }),
        ("noise", 200, 0.0, 1.0, |strength| {
            AudioEffect::NoiseReduction { strength }
        }),
    ];
    for (name, frequency, from, to, effect) in knobs {
        let heard = |effects: Effects<AudioEffect>| {
            let mut clip = audio_clip(1, tone(frequency), 0.0, 6.0, 0.0);
            clip.effects = effects;
            listen(&mut AudioMixer::new(), &with_clips(vec![clip]), 0.0, 5.0)
        };
        let sweep = |seconds| {
            heard(Effects::Animated(Arc::new(Sweep {
                effect,
                from,
                to,
                seconds,
            })))
        };
        let last = 4 * RATE..5 * RATE;
        let arrived = loudness(&sweep(2.0)[last.clone()]);
        let constant = loudness(&heard(vec![effect(to)].into())[last]);
        assert!(
            (arrived / constant - 1.0).abs() < 0.03,
            "{name}: {arrived} вместо {constant}"
        );
        // Щелчок — скачок между соседними отсчётами круче, чем у самого громкого тона.
        let moving = sweep(2.0);
        let settled = &moving[RATE / 4..];
        let peak = settled
            .iter()
            .fold(0.0f32, |peak, value| peak.max(value.abs()));
        let steepest = peak * (std::f32::consts::TAU * frequency as f32 / RATE as f32);
        let jump = settled
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f32::max);
        assert!(jump < steepest * 1.1, "{name}: {jump} при {steepest}");
    }
}

/// Движение ползунка меняет звук сразу и не перематывает файл.
#[test]
fn turning_a_constant_knob_keeps_the_sound_going() {
    let make = |frequency_hz| {
        let mut clip = audio_clip(1, tone(200), 0.0, 6.0, 0.0);
        clip.effects = vec![AudioEffect::HighPass { frequency_hz }].into();
        with_clips(vec![clip])
    };
    let mut mixer = AudioMixer::new();
    let before = loudness(&listen(&mut mixer, &make(20.0), 0.0, 1.0));
    let during = listen(&mut mixer, &make(1000.0), 1.0, 1.0);
    let after = loudness(&during[RATE / 2..]);
    assert!(after < before * 0.1, "{after} после {before}");
    let jump = during.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    assert!(jump.fold(0.0, f32::max) < before * 0.1);
}

/// Монтаж длиной `length`, который звучит одним клипом с самого начала.
fn compound(id: u64, clips: Vec<AudioClip>, length: f64) -> AudioClip {
    let mut inner = with_clips(clips);
    inner.duration = seconds(length);
    let mut outer = audio_clip(id, PathBuf::new(), 0.0, length, 0.0);
    outer.segment.material = Material::Montage(Arc::new(inner));
    outer
}

/// Два куска подряд со своей громкостью: 0–2 с и 2–4 с.
fn two_parts() -> Vec<AudioClip> {
    let path = ramp("wav", "pcm_f32le");
    let mut quiet = audio_clip(11, path.clone(), 0.0, 2.0, 3.0);
    quiet.style = Arc::new(FixedStyle(VisualStyle::default(), 0.5));
    vec![quiet, audio_clip(12, path, 2.0, 4.0, 5.0)]
}

fn same(actual: &[f32], expected: &[f32], tolerance: f32) {
    assert_eq!(actual.len(), expected.len());
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            (actual - expected).abs() <= tolerance,
            "отсчёт {index}: {actual} вместо {expected}"
        );
    }
}

/// Свернули звук в клип — слышно ровно то же, и подряд, и после прыжка.
#[test]
fn a_compound_sounds_exactly_like_its_clips() {
    let flat = with_clips(two_parts());
    let nested = with_clips(vec![compound(9, two_parts(), 4.0)]);
    let deeper = with_clips(vec![compound(8, vec![compound(9, two_parts(), 4.0)], 4.0)]);
    let (mut plain, mut once, mut twice) =
        (AudioMixer::new(), AudioMixer::new(), AudioMixer::new());
    for (start, length) in [(0.0, 4.0), (1.75, 0.5), (0.3, 0.2)] {
        let expected = listen(&mut plain, &flat, start, length);
        assert!(expected.iter().any(|sample| *sample > 0.1));
        same(&listen(&mut once, &nested, start, length), &expected, 1e-6);
        same(&listen(&mut twice, &deeper, start, length), &expected, 1e-6);
    }
}

/// Две копии одного содержимого звучат каждая со своего места.
#[test]
fn copies_of_a_compound_do_not_disturb_each_other() {
    let first = compound(1, two_parts(), 4.0);
    let mut second = first.clone();
    second.id = 2;
    second.segment.source_start = seconds(1.0);
    second.range = range(0.0, 3.0);
    let heard = listen(
        &mut AudioMixer::new(),
        &with_clips(vec![first, second]),
        0.0,
        0.9,
    );
    for (index, sample) in heard.iter().enumerate() {
        let at = index as f64 / RATE as f64;
        close(
            *sample,
            0.5 * (0.3 + at / 10.0) + 0.5 * (0.4 + at / 10.0),
            1e-5,
        );
    }
}

#[test]
fn a_compound_plays_backward_and_faster() {
    let mut turned = compound(9, two_parts(), 4.0);
    turned.segment.source_start = seconds(4.0);
    turned.segment.pace = steady(-1);
    let heard = listen(&mut AudioMixer::new(), &with_clips(vec![turned]), 0.0, 3.9);
    let forward = listen(&mut AudioMixer::new(), &with_clips(two_parts()), 0.0, 4.0);
    // Обратный ход зеркален прямому вплоть до отсчёта, в том числе на стыках кусков.
    let mirrored: Vec<f32> = forward.iter().rev().copied().take(heard.len()).collect();
    same(&heard, &mirrored, 1e-6);

    let mut fast = compound(9, two_parts(), 4.0);
    fast.segment.pace = steady(2);
    fast.range = range(0.0, 2.0);
    let heard = listen(&mut AudioMixer::new(), &with_clips(vec![fast]), 0.0, 2.0);
    close(heard[RATE / 2], 0.5 * 0.4, 0.01);
    close(heard[RATE * 3 / 2], 0.6, 0.01);
}

/// Содержимое поправили во время показа: слышна сразу новая версия, в том числе её продолжение.
#[test]
fn an_edit_inside_a_sounding_compound_is_heard_at_once() {
    let mut mixer = AudioMixer::new();
    let mut short = compound(9, two_parts(), 1.0);
    short.range = range(0.0, 4.0);
    let heard = listen(&mut mixer, &with_clips(vec![short]), 0.0, 1.5);
    close(heard[RATE + 10], 0.0, 1e-6);
    let whole = with_clips(vec![compound(9, two_parts(), 4.0)]);
    let expected = listen(&mut AudioMixer::new(), &with_clips(two_parts()), 1.5, 1.0);
    let heard = listen(&mut mixer, &whole, 1.5, 1.0);
    same(&heard[READ_AHEAD..], &expected[READ_AHEAD..], 1e-6);
}

/// Пропавший файл внутри назван один раз и по клипу открытого монтажа, остальное звучит.
#[test]
fn a_lost_file_inside_a_compound_does_not_silence_it() {
    let mut clips = two_parts();
    clips.push(audio_clip(13, "/nowhere/sound.wav".into(), 0.0, 4.0, 0.0));
    let timeline = with_clips(vec![compound(9, clips, 4.0)]);
    let mut mixer = AudioMixer::new();
    let mut block = vec![0.0; 2000];
    let mut issues = Vec::new();
    for index in 0..8 {
        issues.extend(mixer.mix(&timeline, timeline.audio, index * 1000, &mut block));
        assert!(block.iter().all(|sample| *sample > 0.1));
    }
    assert!(
        matches!(&issues[..], [LayerIssue { clip: 9, .. }]),
        "{issues:?}"
    );
}
