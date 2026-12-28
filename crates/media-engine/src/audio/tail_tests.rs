//! Хвост клипа и клип, который звучит одним графом.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::{
    test_support::{audio_clip, media, range, seconds, timeline},
    timeline::{Effects, Material},
};
use sound::{Graph, Id, Link, NodeKey, Note, NoteId, Origin, Passage, Pitch, ProjectTime, Score};
use std::path::PathBuf;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

/// Узлы один за другим: ключи по порядку от единицы, первый слышит клип, последний отвечает.
fn chain(names: &[&str]) -> Graph {
    let nodes = (1u32..).zip(names);
    let nodes: Vec<_> = nodes
        .map(|(key, name)| {
            (
                NodeKey(key),
                sound::built_in_node(id(name)).unwrap().clone(),
            )
        })
        .collect();
    let links = nodes.iter().filter_map(|(key, node)| {
        let port = node.inputs().first()?;
        let from = match key.0 {
            1 => Origin::Entry,
            later => Origin::Node(NodeKey(later - 1)),
        };
        Some(Link {
            from,
            to: *key,
            port: port.id,
            passage: Passage::Instant,
        })
    });
    Graph {
        links: links.collect(),
        exit: nodes.last().unwrap().0,
        nodes,
    }
}

fn show(names: &[&str], score: Score) -> AudioEffect {
    let workshop = SoundWorkshop::on_processor(GraphSettings::default());
    let graph = workshop.prepare(&chain(names)).unwrap();
    AudioEffect::Graph(TrackGraph::new(graph, score).unwrap())
}

fn echo() -> AudioEffect {
    let score = Score::default()
        .with_knob(NodeKey(1), id("time"), 0.3)
        .with_knob(NodeKey(1), id("feedback"), 60.0)
        .with_knob(NodeKey(1), id("mix"), 50.0);
    show(&["echo"], score)
}

fn with(clips: Vec<AudioClip>) -> Timeline {
    let mut montage = timeline(Vec::new());
    montage.audio_clips = clips;
    montage
}

fn tone(name: &str, length: f64) -> PathBuf {
    let made =
        format!("-f lavfi -i aevalsrc=0.4*sin(2*PI*330*t):s=48000:d={length} -c:a pcm_f32le");
    media(name, &made)
}

fn heard(montage: &Timeline, from: i64, pieces: &[usize]) -> Vec<f32> {
    let mut mixer = AudioMixer::new();
    let mut sound = Vec::new();
    for frames in pieces {
        let at = from + sound.len() as i64 / 2;
        let mut piece = vec![0.0; frames * 2];
        assert_eq!(mixer.mix(montage, montage.audio, at, &mut piece), []);
        sound.extend(piece);
    }
    sound
}

fn loudest(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |most, value| most.max(value.abs()))
}

/// Клип кончился, а эхо ещё звучит, и продолжения файла под ним нет: звук тот же, что у файла, который кончился сам.
#[test]
fn an_echo_rings_on_after_the_clip_and_the_file_does_not() {
    let clip = |path: PathBuf, tail: f64| {
        let mut clip = audio_clip(1, path, 0.0, 2.0, 0.0);
        clip.tail = seconds(tail);
        clip.effects = vec![echo()].into();
        with(vec![clip])
    };
    let long = clip(tone("long-tone.wav", 6.0), 1.0);
    let short = clip(tone("short-tone.wav", 1.0), 0.0);
    let pieces = [700, 47_300, 9_000, 39_000];
    let sound = heard(&long, 0, &pieces);
    assert_eq!(sound, heard(&short, 0, &pieces));
    let after = |at: f64| &sound[(at * 48_000.0) as usize * 2..][..2 * 4_800];
    assert!(loudest(after(1.1)) > 0.05, "эхо слышно");
    assert!(loudest(after(1.85)) < loudest(after(1.1)), "и затихает");
    // С середины хвоста слышно то же самое.
    let late = heard(&long, 60_000, &[20_000]);
    let rest = &sound[2 * 60_000..][..late.len()];
    let apart = late
        .iter()
        .zip(rest)
        .map(|(one, other)| (one - other).abs());
    assert!(apart.fold(0.0, f32::max) < 1e-4);
}

/// Без хвоста эффекты заглядывают за конец клипа в продолжение файла, как и раньше.
#[test]
fn a_clip_without_a_tail_sounds_as_before() {
    let mut clip = audio_clip(1, tone("plain-tone.wav", 4.0), 0.0, 1.0, 0.5);
    clip.effects = vec![AudioEffect::HighPass { frequency_hz: 90.0 }].into();
    let sound = heard(&with(vec![clip]), 0, &[48_000, 4_800]);
    assert!(loudest(&sound[2 * 47_000..2 * 48_000]) > 0.2);
    assert_eq!(loudest(&sound[2 * 48_000..]), 0.0);
}

/// Инструмент: материала у клипа нет, звук создаёт граф, и начинается он в свой отсчёт.
#[test]
fn a_silent_clip_sounds_by_its_graph_alone() {
    let at =
        |seconds: f64| ProjectTime::from_ticks((seconds * sound::TICKS_PER_SECOND as f64) as i64);
    let note = Note::new(NoteId::once(1), at(1.5), at(2.0), Pitch(72.0));
    let score = Score::default().plus_notes(NodeKey(1), vec![note]);
    let mut clip = audio_clip(1, "none".into(), 1.0, 4.0, 1.0);
    clip.segment.material = Material::Silence;
    clip.effects = vec![show(&["bell", "echo"], score)].into();
    let montage = with(vec![clip]);
    let sound = heard(&montage, 0, &[5_000, 67_000, 60_000]);
    let start = sound.iter().position(|value| *value != 0.0).unwrap() / 2;
    assert!(
        (72_000..72_010).contains(&start),
        "нота вступила на {start}"
    );
    assert!(loudest(&sound[2 * 72_000..2 * 76_800]) > 0.01);
    // Пуск с середины ноты продолжает её с того же места.
    let late = heard(&montage, 90_000, &[30_000]);
    let rest = &sound[2 * 90_000..][..late.len()];
    let apart = late
        .iter()
        .zip(rest)
        .map(|(one, other)| (one - other).abs());
    assert!(apart.fold(0.0, f32::max) < 1e-4);
    assert_eq!(montage.audio_clips[0].range, range(1.0, 4.0));
}

/// Клип с хвостом спадает до эффектов: сам звук сходит на нет к концу материала, а эхо продолжается.
#[test]
fn a_clip_with_a_tail_fades_what_the_effects_hear() {
    let mut clip = audio_clip(1, tone("fading-tone.wav", 6.0), 0.0, 2.0, 0.0);
    clip.tail = seconds(1.0);
    clip.fade_out = seconds(0.2);
    clip.effects = vec![echo()].into();
    let sound = heard(&with(vec![clip.clone()]), 0, &[96_000]);
    clip.effects = Effects::default();
    let plain = heard(&with(vec![clip]), 0, &[96_000]);
    let around =
        |sound: &[f32], at: f64| loudest(&sound[(at * 48_000.0) as usize * 2..][..2 * 480]);
    assert!(around(&plain, 0.5) > 0.2 && around(&plain, 0.98) < 0.05);
    assert_eq!(around(&plain, 1.0), 0.0);
    assert!(around(&sound, 1.1) > 0.05, "эхо последних звуков слышно");
}
