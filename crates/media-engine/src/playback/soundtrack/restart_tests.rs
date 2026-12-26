//! Новый запуск на прежнем сведении. В проигрывателе оно живёт весь сеанс, поэтому образец везде
//! один: новый запуск до бита звучит так, как звучал бы на сведении, которое только что создали.
use super::*;
use crate::{
    audio::lookahead,
    playback::sound::{BLOCK_FRAMES, CHANNELS},
    test_support::{FixedStyle, audio_clip, media, range, steady, timeline},
    timeline::{
        AudioClip, AudioEffect, AudioLayer, AudioTrack, Balance, GainCurve, Material, VisualStyle,
    },
};

/// Кусок, которым поток звука берёт сведение.
const BLOCK: i64 = BLOCK_FRAMES as i64;
/// Отсюда пошёл первый запуск, и столько кусков он прочитал: у карты запас в треть секунды.
const FIRST_FROM: i64 = 48_000;
const FIRST_BLOCKS: i64 = 28;
const RATE: u32 = 48_000;

/// Шумоподавление читает звук вперёд дальше всех: на десятки миллисекунд.
const FAR_READER: AudioEffect = AudioEffect::NoiseReduction { strength: 0.1 };

/// Низкий тон в половину громкости: обрывок любого места слышен.
fn sounding(id: u64) -> AudioClip {
    let tone = media(
        "restart-tone.wav",
        "-f lavfi -i aevalsrc=0.5*cos(2*PI*50*t)|0.5*cos(2*PI*50*t):s=48000:d=6 -c:a pcm_f32le",
    );
    audio_clip(id, tone, 0.0, 6.0, 0.0)
}

fn montage(clips: Vec<AudioClip>) -> Timeline {
    let mut montage = timeline(Vec::new());
    montage.audio_clips = clips;
    montage
}

fn with_track(mut montage: Timeline, gain: f32, effects: Vec<AudioEffect>) -> Timeline {
    montage.audio_tracks = vec![AudioTrack {
        id: 70,
        height: 0,
        gain,
        balance: Balance::default(),
        effects: effects.into(),
        automation: GainCurve::default(),
    }];
    montage
}

fn beneath_layer(mut montage: Timeline) -> Timeline {
    montage.audio_layers = vec![AudioLayer {
        id: 90,
        height: 1,
        range: range(0.0, 6.0),
        style: Arc::new(FixedStyle(VisualStyle::default(), 1.0)),
        effects: vec![FAR_READER].into(),
        fade_in: MediaTime::ZERO,
        fade_out: MediaTime::ZERO,
    }];
    montage
}

fn compound(inner: Timeline) -> Timeline {
    let mut outer = audio_clip(8, "".into(), 0.0, 6.0, 0.0);
    outer.segment.material = Material::Montage(Arc::new(inner));
    montage(vec![outer])
}

/// Правки, которые успевают сделать, пока игра стоит: название, монтаж до неё и после.
fn edits() -> Vec<(&'static str, Timeline, Timeline)> {
    let alone = || montage(vec![sounding(1)]);
    let empty = || montage(Vec::new());
    let played = FIRST_FROM as f64 / f64::from(RATE);
    let mut trimmed = sounding(1);
    trimmed.range = range(0.0, played);
    let mut moved = sounding(1);
    moved.range = range(4.0, 6.0);
    let mut louder = sounding(1);
    louder.style = Arc::new(FixedStyle(VisualStyle::default(), 0.5));
    // Дорожка остаётся в монтаже, пока на ней лежит хоть один клип.
    let mut later = sounding(2);
    later.range = range(5.0, 6.0);
    // Цепочка скорости помнит волну: продолженная звучит иначе, чем пущенная заново.
    let mut faster = sounding(1);
    faster.segment.pace = steady(2);
    let filtered = |clips| with_track(montage(clips), 1.0, vec![FAR_READER]);
    vec![
        ("не тронут", alone(), alone()),
        (
            "вдвое быстрее, не тронут",
            montage(vec![faster.clone()]),
            montage(vec![faster]),
        ),
        ("удалён", alone(), empty()),
        ("обрезан по головке", alone(), montage(vec![trimmed])),
        ("сдвинут вправо", alone(), montage(vec![moved])),
        ("другая громкость", alone(), montage(vec![louder])),
        (
            "другая громкость дорожки",
            with_track(alone(), 1.0, Vec::new()),
            with_track(alone(), 0.2, Vec::new()),
        ),
        (
            "удалён из-под эффекта дорожки",
            filtered(vec![sounding(1), later.clone()]),
            filtered(vec![later.clone()]),
        ),
        (
            "удалён из-под слоя",
            beneath_layer(alone()),
            beneath_layer(empty()),
        ),
        (
            "удалён внутри составного",
            compound(filtered(vec![sounding(1), later.clone()])),
            compound(filtered(vec![later])),
        ),
    ]
}

fn read(soundtrack: &mut Soundtrack, blocks: i64) -> Vec<f32> {
    let mut heard = Vec::new();
    let mut block = vec![0.0; BLOCK_FRAMES * CHANNELS];
    for _ in 0..blocks {
        soundtrack.read(&mut block).unwrap();
        assert_eq!(soundtrack.take_issues(), vec![]);
        heard.extend_from_slice(&block);
    }
    heard
}

/// Запуск монтажа `montage` с отсчёта `from`: первые `blocks` кусков.
fn play(
    soundtrack: &mut Soundtrack,
    montage: &Timeline,
    (from, rate): (i64, f64),
    blocks: i64,
) -> Vec<f32> {
    soundtrack.show(&Arc::new(montage.clone()));
    let from = MediaTime::from_samples(from, montage.audio.sample_rate);
    soundtrack.start(montage.audio, from, rate).unwrap();
    read(soundtrack, blocks)
}

/// То же на сведении, которое ничего ещё не играло.
fn play_afresh(montage: &Timeline, at: (i64, f64), blocks: i64) -> Vec<f32> {
    let mut soundtrack = Soundtrack::new(Arc::new(montage.clone()));
    play(&mut soundtrack, montage, at, blocks)
}

/// Чем новый запуск отличается от образца; пусто — ничем.
fn remains(heard: &[f32], expected: &[f32]) -> Option<String> {
    assert_eq!(heard.len(), expected.len());
    let apart = heard.iter().zip(expected);
    let apart = apart.map(|(heard, expected)| (heard - expected).abs());
    let foreign = apart.clone().filter(|apart| *apart > 0.0).count() / CHANNELS;
    let loudest = apart.fold(0.0, f32::max);
    (foreign > 0).then(|| format!("{foreign} чужих отсчётов, пик {loudest}"))
}

/// Пауза, правка, пуск. Опаснее всего пуски, которые отстоят от первого на целое число кусков:
/// чтение приходит ровно на тот отсчёт, где встало в прошлый раз, и номер отсчёта разрыва не
/// выдаёт. Ещё опаснее начать прямо с такого отсчёта.
#[test]
fn a_restart_after_an_edit_on_pause_carries_nothing_over() {
    let mut complaints = Vec::new();
    for (name, before, after) in edits() {
        for (blocks_later, samples) in [
            (-4, 0),
            (0, 0),
            (0, 100),
            (1, 0),
            (FIRST_BLOCKS - 1, 0),
            // Здесь остановился общий выход.
            (FIRST_BLOCKS, 0),
            // Здесь — дорожки: выход читает их с опережением.
            (FIRST_BLOCKS, lookahead(RATE) as i64),
            // Здесь — содержимое составного клипа: его берут кусками по два наших.
            (FIRST_BLOCKS + 2, 0),
        ] {
            let from = FIRST_FROM + blocks_later * BLOCK + samples;
            // Дальше места, где встал первый запуск, и ещё на самый длинный взгляд вперёд.
            let blocks = (FIRST_BLOCKS - blocks_later).max(0) + 8;
            let mut soundtrack = Soundtrack::new(Arc::new(before.clone()));
            play(&mut soundtrack, &before, (FIRST_FROM, 1.0), FIRST_BLOCKS);
            let heard = play(&mut soundtrack, &after, (from, 1.0), blocks);
            let expected = play_afresh(&after, (from, 1.0), blocks);
            if let Some(remains) = remains(&heard, &expected) {
                complaints.push(format!("{name}, через {blocks_later}+{samples}: {remains}"));
            }
        }
    }
    assert!(complaints.is_empty(), "{}", complaints.join("\n"));
}

/// Клип удалили на ходу и прыгнули, пока он ещё стихал. На новом месте он не доигрывает.
#[test]
fn a_jump_leaves_the_fading_clip_behind() {
    let long_edge = SoftEdge::new(SoftEdge::LONGEST);
    let mut complaints = Vec::new();
    for edge in [SoftEdge::default(), long_edge] {
        for (name, before, after) in edits() {
            for blocks_heard in [1, 2, 5] {
                let mut soundtrack = Soundtrack::new(Arc::new(before.clone()));
                soundtrack.set_soft_edge(edge);
                play(&mut soundtrack, &before, (FIRST_FROM, 1.0), FIRST_BLOCKS);
                soundtrack.show(&Arc::new(after.clone()));
                read(&mut soundtrack, blocks_heard);
                for blocks_back in [FIRST_BLOCKS, 3, 1] {
                    let from = FIRST_FROM + (FIRST_BLOCKS - blocks_back) * BLOCK;
                    let blocks = blocks_back + 20;
                    let heard = play(&mut soundtrack, &after, (from, 1.0), blocks);
                    let expected = play_afresh(&after, (from, 1.0), blocks);
                    if let Some(remains) = remains(&heard, &expected) {
                        complaints.push(format!("{name}, назад на {blocks_back}: {remains}"));
                    }
                }
            }
        }
    }
    assert!(complaints.is_empty(), "{}", complaints.join("\n"));
}

/// Меняют и скорость, и направление. Обратный ход читает кусками вразнобой, вперёд — подряд.
#[test]
fn a_change_of_speed_carries_nothing_over() {
    let mut complaints = Vec::new();
    for (name, before, after) in edits() {
        for (first, second) in [
            (1.0, -1.0),
            (-1.0, 1.0),
            (1.0, 2.0),
            (0.5, 1.0),
            (-2.0, -2.0),
        ] {
            let mut soundtrack = Soundtrack::new(Arc::new(before.clone()));
            play(&mut soundtrack, &before, (FIRST_FROM, first), FIRST_BLOCKS);
            let at = (FIRST_FROM, second);
            let heard = play(&mut soundtrack, &after, at, FIRST_BLOCKS * 2);
            let expected = play_afresh(&after, at, FIRST_BLOCKS * 2);
            if let Some(remains) = remains(&heard, &expected) {
                complaints.push(format!("{name}, {first}x и {second}x: {remains}"));
            }
        }
    }
    assert!(complaints.is_empty(), "{}", complaints.join("\n"));
}
