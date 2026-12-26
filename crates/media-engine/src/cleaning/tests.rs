//! Очистка голоса до самого микшера: и с готовыми кусками, и с настоящей сетью.
use super::{
    shelf::{CleanPiece, VoiceFolder},
    *,
};
use crate::{audio::AudioMixer, error::EngineError, test_support::*, timeline::*};
use std::{
    path::PathBuf,
    sync::{
        LazyLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

const SECOND: i64 = RATE as i64;
/// За столько отсчётов правка успевает стать слышна целиком: читатель и лимитер держат немного
/// звука впереди, и ещё 10 мс новая сила наплывает.
const SETTLING: usize = 2300;

/// Пустая папка для чистого звука, своя у каждой проверки.
fn shelf(name: &str) -> VoiceShelf {
    let folder = std::env::temp_dir().join(format!("fasticreator-{name}-{}", std::process::id()));
    if folder.exists() {
        std::fs::remove_dir_all(&folder).unwrap();
    }
    VoiceShelf::new(folder)
}

/// Две минуты ровного уровня: по значению видно, чей звук слышен.
fn level() -> PathBuf {
    media(
        "clean-level.wav",
        "-f lavfi -i aevalsrc=0.4|0.4:s=48000:d=125 -c:a pcm_f32le",
    )
}

fn hiss() -> PathBuf {
    media(
        "clean-hiss.wav",
        "-f lavfi -i anoisesrc=r=48000:a=0.1:d=6:seed=7 -ac 1 -c:a pcm_f32le",
    )
}

fn cleaned(source: PathBuf, shelf: &VoiceShelf, strength: f32) -> AudioClip {
    let mut clip = audio_clip(1, source.clone(), 0.0, 125.0, 0.0);
    clip.cleaning = Some(VoiceCleaning {
        voice: VoiceFile {
            source,
            channels: 2,
            shelf: shelf.clone(),
        },
        strength,
    });
    clip
}

fn montage(clip: AudioClip) -> Timeline {
    let mut timeline = timeline(Vec::new());
    timeline.audio_clips = vec![clip];
    timeline
}

/// Кладёт готовый кусок ровного уровня вместе с хвостом.
fn put(clip: &AudioClip, piece: u64, value: f32) {
    let folder = VoiceFolder::of(&clip.cleaning.as_ref().unwrap().voice).unwrap();
    folder.claim().unwrap();
    let clean = CleanPiece {
        channels: 1,
        samples: vec![value; (PIECE + SEAM) as usize],
    };
    folder.write(Piece(piece), &clean).unwrap();
}

/// Левый канал с отсчёта `from`, прочитанный блоками.
fn hear(mixer: &mut AudioMixer, timeline: &Timeline, from: i64, frames: usize) -> Vec<f32> {
    let mut heard = Vec::new();
    let mut block = vec![0.0; 1000];
    for index in 0..frames.div_ceil(500) {
        let at = from + index as i64 * 500;
        let issues = mixer.mix(timeline, timeline.audio, at, &mut block);
        assert_eq!(issues, vec![]);
        heard.extend(block.iter().step_by(2));
    }
    heard
}

fn assert_level(heard: &[f32], expected: f32) {
    for sample in heard {
        assert!(
            (sample - expected).abs() < 1e-3,
            "{sample} вместо {expected}"
        );
    }
}

/// Наибольший шаг между соседними отсчётами: щелчок виден как скачок.
fn roughest(heard: &[f32]) -> f32 {
    let steps = heard.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    steps.fold(0.0, f32::max)
}

/// Сила очистки — это доля чистого звука, а минута, которой ещё нет, звучит как в исходнике.
#[test]
fn strength_blends_the_clean_sound_and_missing_minutes_stay_original() {
    let shelf = shelf("cleaning-blend");
    let source = level();
    put(&cleaned(source.clone(), &shelf, 1.0), 0, 0.1);
    for (strength, expected) in [(1.0, 0.1), (0.5, 0.25), (0.0, 0.4), (f32::NAN, 0.4)] {
        let timeline = montage(cleaned(source.clone(), &shelf, strength));
        let mut mixer = AudioMixer::new();
        assert_level(&hear(&mut mixer, &timeline, SECOND, 2000), expected);
        assert_level(&hear(&mut mixer, &timeline, 70 * SECOND, 2000), 0.4);
    }
}

/// Ползунок, готовый кусок и выключатель посреди звучания меняют звук плавно и без пересборки.
#[test]
fn changes_during_playback_do_not_click() {
    let shelf = shelf("cleaning-live");
    let source = level();
    let with_strength = |strength| montage(cleaned(source.clone(), &shelf, strength));
    let mut plain = cleaned(source.clone(), &shelf, 1.0);
    plain.cleaning = None;
    let mut mixer = AudioMixer::new();
    let mut at = SECOND;
    let mut follow = |timeline: &Timeline| {
        let heard = hear(&mut mixer, timeline, at, 3000);
        at += 3000;
        assert!(roughest(&heard) < 0.003, "щелчок {}", roughest(&heard));
        assert_level(&heard[SETTLING..], heard[SETTLING]);
        heard[SETTLING]
    };
    let close = |heard: f32, expected: f32| assert!((heard - expected).abs() < 1e-3, "{heard}");
    close(follow(&montage(plain.clone())), 0.4);
    // Очистку включили, но куска ещё нет.
    close(follow(&with_strength(1.0)), 0.4);
    put(&cleaned(source.clone(), &shelf, 1.0), 0, 0.1);
    close(follow(&with_strength(1.0)), 0.1);
    close(follow(&with_strength(0.5)), 0.25);
    close(follow(&montage(plain)), 0.4);
    close(follow(&with_strength(1.0)), 0.1);
}

/// На стыке минут один кусок плавно переходит в другой.
#[test]
fn neighbouring_minutes_are_joined_smoothly() {
    let shelf = shelf("cleaning-seam");
    let clip = cleaned(level(), &shelf, 1.0);
    put(&clip, 0, 0.1);
    put(&clip, 1, 0.3);
    let timeline = montage(clip);
    let mut mixer = AudioMixer::new();
    let heard = hear(&mut mixer, &timeline, PIECE - 1000, 3000);
    assert_level(&heard[..1000], 0.1);
    assert_level(&heard[1000 + SEAM as usize..], 0.3);
    assert!(roughest(&heard) < 0.001);
}

/// Скорость и обратный ход берут уже очищенный звук.
#[test]
fn speed_and_reverse_play_the_clean_sound() {
    let shelf = shelf("cleaning-speed");
    let mut clip = cleaned(level(), &shelf, 1.0);
    put(&clip, 0, 0.1);
    clip.segment.source_start = seconds(50.0);
    clip.range = range(0.0, 20.0);
    for (pace, pitch) in [
        (steady(2), Pitch::Keep),
        (steady(-1), Pitch::Keep),
        (steady(2), Pitch::FollowSpeed),
    ] {
        clip.segment.pace = pace.clone();
        clip.segment.pitch = pitch;
        let timeline = montage(clip.clone());
        let heard = hear(&mut AudioMixer::new(), &timeline, SECOND, 4000);
        assert!(
            heard.iter().all(|sample| (sample - 0.1).abs() < 0.01),
            "{pace:?} {pitch:?}"
        );
    }
}

/// Нейросети на общей видеокарте проверок.
fn neural() -> neural::Neural {
    static NEURAL: LazyLock<neural::Neural> =
        LazyLock::new(|| neural::Neural::start(gpu(), || {}).unwrap());
    NEURAL.clone()
}

/// Ждёт, пока `answer` не станет не пустым.
fn wait_for<T>(answer: impl Fn() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(answer) = answer() {
            return answer;
        }
        assert!(Instant::now() < deadline, "не дождались");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn loudness(samples: &[f32]) -> f32 {
    let power: f32 = samples.iter().map(|sample| sample * sample).sum();
    10.0 * (power / samples.len() as f32).log10()
}

/// Весь путь: клип просит очистку, видеокарта считает, и микшер отдаёт тихий фон вместо шума.
/// Второй раз считать не приходится.
#[test]
fn noise_of_a_clip_is_removed_by_the_network() {
    let shelf = shelf("cleaning-network");
    let mut clip = cleaned(hiss(), &shelf, 1.0);
    clip.range = range(0.0, 6.0);
    let timeline = montage(clip);
    let second = |timeline: &Timeline| {
        hear(
            &mut AudioMixer::new(),
            timeline,
            3 * SECOND,
            SECOND as usize,
        )
    };
    let before = loudness(&second(&timeline));
    static NEWS: AtomicU32 = AtomicU32::new(0);
    let cleaner = VoiceCleaner::start(neural(), u64::MAX, || {
        NEWS.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    assert_eq!(cleaner.progress(1), None);
    let needs = timeline.voices_to_clean(crate::time::MediaTime::ZERO);
    cleaner.want(needs.clone());
    wait_for(|| (cleaner.progress(1)? == CleaningProgress::Ready).then_some(()));
    wait_for(|| (NEWS.load(Ordering::Relaxed) == 1).then_some(()));
    let after = loudness(&second(&timeline));
    assert!(
        after < before - 15.0,
        "было {before:.1}, стало {after:.1} дБ"
    );
    let never = |_| panic!("всё уже лежит готовым");
    clean_now(&neural(), &needs, &AtomicBool::new(false), &mut { never }).unwrap();
    // Клип больше не просит очистки: и спрашивать не о чем.
    cleaner.want(Vec::new());
    assert_eq!(cleaner.progress(1), None);
}

/// Пропавший файл не вешает работника: о нём известно, а остальные чистятся.
#[test]
fn failure_of_one_file_is_reported_and_does_not_stop_others() {
    let shelf = shelf("cleaning-failure");
    let missing = PathBuf::from("/nonexistent/voice.wav");
    let mut broken = cleaned(missing.clone(), &shelf, 1.0);
    broken.range = range(0.0, 5.0);
    let mut fine = cleaned(hiss(), &shelf, 1.0);
    fine.id = 2;
    fine.range = range(5.0, 6.0);
    let mut timeline = montage(broken);
    timeline.audio_clips.push(fine);
    let needs = timeline.voices_to_clean(crate::time::MediaTime::ZERO);
    let cleaner = VoiceCleaner::start(neural(), u64::MAX, || {}).unwrap();
    cleaner.want(needs.clone());
    wait_for(|| (cleaner.progress(2)? == CleaningProgress::Ready).then_some(()));
    let error = EngineError::SourceMissing(missing);
    assert_eq!(
        cleaner.progress(1),
        Some(CleaningProgress::Failed(error.clone()))
    );
    let now = clean_now(&neural(), &needs, &AtomicBool::new(false), &mut |_| {});
    assert_eq!(now, Err(error));
}

/// Экспорт бросает очистку сразу после отмены, и недоделанный кусок на диск не попадает.
#[test]
fn cancelled_cleaning_leaves_nothing_behind() {
    let shelf = shelf("cleaning-cancel");
    let clip = cleaned(hiss(), &shelf, 1.0);
    let folder = VoiceFolder::of(&clip.cleaning.as_ref().unwrap().voice).unwrap();
    let mut clip = clip;
    clip.range = range(0.0, 6.0);
    let needs = montage(clip).voices_to_clean(crate::time::MediaTime::ZERO);
    let cancel = AtomicBool::new(true);
    let outcome = clean_now(&neural(), &needs, &cancel, &mut |_| {});
    assert_eq!(outcome, Err(EngineError::Cancelled));
    assert!(!folder.has(Piece(0)));
}
