//! Монтаж правят, пока он звучит: ни одна правка не щёлкает, а всё, что правка не трогала, звучит
//! как звучало.
use super::*;
use crate::audio::SoftEdge;
use std::time::Duration;

/// Кусок, каким звук берёт карта.
const BLOCK: usize = 512;
/// С этого отсчёта слушают, с этого сводят уже новый монтаж, до этого слушают.
const FROM: usize = EDIT_AT - BLOCK * 20;
const EDIT_AT: usize = 48_000;
const TO: usize = EDIT_AT + BLOCK * 40;
/// До этого отсчёта звук прежний: лимитер прочитал его вперёд ещё до правки.
const CHANGE: usize = EDIT_AT + READ_AHEAD;
/// Край по умолчанию, 5 мс.
const EDGE: usize = 240;
const LEVEL: f32 = 0.4;

/// Низкий тон меняется от отсчёта к отсчёту мало, поэтому любой обрыв виден сразу. Правка застаёт
/// его на самой вершине волны.
fn sounding(id: u64) -> AudioClip {
    let tone = media(
        "low-tone.wav",
        "-f lavfi -i aevalsrc=0.4*sin(2*PI*50*t)|0.4*sin(2*PI*50*t):s=48000:d=6 -c:a pcm_f32le",
    );
    let peak = (24_954 - 24_000) as f64 / RATE as f64;
    audio_clip(id, tone, 0.0, 4.0, 0.5 + peak)
}

/// Круче этого — уже щелчок: наклон самого тона и края длиной `edge`.
fn steepest_allowed(edge: usize) -> f32 {
    let tone = LEVEL * std::f32::consts::TAU * 50.0 / RATE as f32;
    (tone + LEVEL / edge as f32) * 1.05
}

/// Левый канал от [`FROM`] до [`TO`]: до правки звучит один монтаж, после — другой.
fn hear_edit(mixer: &mut AudioMixer, before: &Timeline, after: &Timeline) -> Vec<f32> {
    let mut heard = Vec::new();
    let mut block = vec![0.0; BLOCK * 2];
    for at in (FROM..TO).step_by(BLOCK) {
        let montage = if at < EDIT_AT { before } else { after };
        let issues = mixer.mix(montage, montage.audio, at as i64, &mut block);
        assert_eq!(issues, vec![]);
        heard.extend(block.iter().step_by(2));
    }
    heard
}

/// Тот же монтаж, который никто не правил.
fn hear(montage: &Timeline) -> Vec<f32> {
    hear_edit(&mut AudioMixer::new(), montage, montage)
}

/// Самый большой скачок вокруг правки. Раньше неё фильтр дорожки ещё входит в ход.
fn steepest(heard: &[f32]) -> f32 {
    let around = &heard[CHANGE - FROM - 1000..];
    let steps = around.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    steps.fold(0.0, f32::max)
}

fn track(gain: f32, effects: Vec<AudioEffect>) -> AudioTrack {
    AudioTrack {
        id: 70,
        height: 0,
        gain,
        balance: Balance::default(),
        effects: effects.into(),
        automation: GainCurve::default(),
    }
}

/// Клип исчез посреди волны: удалён, укорочен, унёс с собой дорожку, лежал под слоем или шёл через
/// эффект дорожки.
#[test]
fn a_clip_taken_away_while_it_sounds_fades_out() {
    let alone = with_clips(vec![sounding(1)]);
    let empty = with_clips(Vec::new());
    let mut later = sounding(2);
    later.range = range(3.0, 4.0);
    let mut shortened = sounding(1);
    shortened.range = range(0.0, 0.5);
    let mut quiet = alone.clone();
    quiet.audio_tracks = vec![track(0.3, Vec::new())];
    let mut beneath = alone.clone();
    beneath.audio_layers = vec![layer(9, 1, 0.0, 4.0, Vec::new())];
    let mut empty_beneath = beneath.clone();
    empty_beneath.audio_clips.clear();
    let mut filtered = with_clips(vec![sounding(1), later.clone()]);
    let low_pass = AudioEffect::LowPass {
        frequency_hz: 8000.0,
    };
    filtered.audio_tracks = vec![track(1.0, vec![low_pass])];
    let mut empty_filtered = filtered.clone();
    empty_filtered.audio_clips.remove(0);
    for (name, before, after) in [
        ("удалён последний", &alone, &empty),
        ("удалён не последний", &alone, &with_clips(vec![later])),
        ("укорочен", &alone, &with_clips(vec![shortened])),
        ("вместе с тихой дорожкой", &quiet, &empty),
        ("под слоем", &beneath, &empty_beneath),
        ("через эффект дорожки", &filtered, &empty_filtered),
    ] {
        let heard = hear_edit(&mut AudioMixer::new(), before, after);
        let unedited = hear(before);
        let change = CHANGE - FROM;
        same(&heard[..change], &unedited[..change], 0.0);
        assert!(
            heard[change].abs() > 0.1,
            "{name}: застали на вершине волны"
        );
        let step = steepest(&heard);
        assert!(step < steepest_allowed(EDGE), "{name}: скачок {step}");
        // Эффект дорожки прочитал ещё до 128 отсчётов вперёд, и край сдвигается на столько же.
        let silent = &heard[change + EDGE + 256..];
        let left = silent.iter().fold(0.0f32, |top, one| top.max(one.abs()));
        assert!(left < 1e-4, "{name}: осталось {left}");
    }
}

/// Правка, после которой звучит то же самое, не слышна вовсе.
#[test]
fn an_edit_that_keeps_the_sound_leaves_no_seam() {
    let whole = with_clips(vec![sounding(1)]);
    let part = |id, from: f64, to: f64| {
        let mut part = sounding(id);
        part.range = range(from, to);
        part.segment.source_start = part.segment.source_start.saturating_add(seconds(from));
        part
    };
    let mut above = sounding(1);
    above.height = 3;
    for (name, after) in [
        (
            "разрезан под головкой",
            vec![part(1, 0.0, 0.9), part(2, 0.9, 4.0)],
        ),
        (
            "разрезан впереди",
            vec![part(1, 0.0, 1.2), part(2, 1.2, 4.0)],
        ),
        ("обрезан слева", vec![part(1, 0.7, 4.0)]),
        ("переехал на другую дорожку", vec![above]),
    ] {
        let heard = hear_edit(&mut AudioMixer::new(), &whole, &with_clips(after));
        let unedited = hear(&whole);
        for (index, (heard, unedited)) in heard.iter().zip(&unedited).enumerate() {
            let apart = (heard - unedited).abs();
            assert!(apart < 1e-6, "{name}, отсчёт {index}: {apart}");
        }
    }
}

/// Клип сдвинули, подменили ему файл или поставили новый прямо под головку: новый звук
/// нарастает, а после края он до отсчёта такой, каким был бы и без правки.
#[test]
fn a_new_sound_under_the_playhead_rises_and_then_is_exact() {
    let before = with_clips(vec![sounding(1)]);
    let mut moved = sounding(1);
    moved.range = range(0.0137, 4.0137);
    let mut slipped = sounding(1);
    slipped.segment.source_start = seconds(1.2345);
    let mut replaced = sounding(1);
    replaced.segment.material = Material::File(tone(200));
    let mut second = sounding(2);
    second.height = 1;
    second.range = range(0.0073, 4.0);
    let mut same_track = second.clone();
    same_track.height = 0;
    for (name, before, after) in [
        ("сдвинут", &before, vec![moved]),
        ("сдвинут внутри", &before, vec![slipped]),
        ("другой файл", &before, vec![replaced]),
        ("новый рядом", &before, vec![sounding(1), second.clone()]),
        (
            "новый на той же дорожке",
            &before,
            vec![sounding(1), same_track],
        ),
        ("новый в пустоте", &with_clips(Vec::new()), vec![second]),
    ] {
        let after = with_clips(after);
        let heard = hear_edit(&mut AudioMixer::new(), before, &after);
        let step = steepest(&heard);
        // Разом меняются два звука: один стихает, другой нарастает.
        assert!(step < 2.0 * steepest_allowed(EDGE), "{name}: скачок {step}");
        let settled = CHANGE - FROM + EDGE;
        same(&heard[settled..], &hear(&after)[settled..], 1e-6);
    }
}

/// Длину края выбирает хозяин микшера; без края всё обрывается как есть.
#[test]
fn the_length_of_the_edge_is_a_setting() {
    let (before, after) = (with_clips(vec![sounding(1)]), with_clips(Vec::new()));
    let step = |edge| {
        let mut mixer = AudioMixer::new();
        mixer.set_soft_edge(edge);
        steepest(&hear_edit(&mut mixer, &before, &after))
    };
    assert!(step(SoftEdge::NONE) > LEVEL * 0.99);
    assert!(step(SoftEdge::new(Duration::from_millis(20))) < steepest_allowed(960));
}

/// Клип удалили и ушли с этого места, на ходу или встав на нём. С нового места его не слышно ни
/// сразу, ни когда чтение снова дойдёт туда, где он оборвался.
#[test]
fn a_removed_clip_is_not_heard_after_a_jump() {
    let (before, after) = (with_clips(vec![sounding(1)]), with_clips(Vec::new()));
    let mut block = vec![0.0; BLOCK * 2];
    for blocks_after_edit in [0, 1] {
        let mut mixer = AudioMixer::new();
        mixer.set_soft_edge(SoftEdge::new(SoftEdge::LONGEST));
        let edited = EDIT_AT + BLOCK * blocks_after_edit;
        for at in (FROM..edited).step_by(BLOCK) {
            let montage = if at < EDIT_AT { &before } else { &after };
            mixer.mix(montage, montage.audio, at as i64, &mut block);
        }
        for at in (FROM..TO).step_by(BLOCK) {
            mixer.mix(&after, after.audio, at as i64, &mut block);
            let is_silent = block.iter().all(|sample| *sample == 0.0);
            assert!(is_silent, "кусков после правки {blocks_after_edit}, {at}");
        }
    }
}

/// Прыжок правкой не считается: с нового места клип сразу звучит в полную громкость.
#[test]
fn a_jump_into_a_clip_is_not_an_arrival() {
    let montage = with_clips(vec![sounding(1)]);
    let mut mixer = AudioMixer::new();
    let mut block = vec![0.0; BLOCK * 2];
    mixer.mix(&montage, montage.audio, 0, &mut block);
    mixer.mix(&montage, montage.audio, 100_000, &mut block);
    let mut fresh = vec![0.0; BLOCK * 2];
    AudioMixer::new().mix(&montage, montage.audio, 100_000, &mut fresh);
    assert_eq!(block, fresh);
}
