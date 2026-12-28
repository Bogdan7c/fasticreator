//! Музыка от записанных команд до отсчётов: проект собирают языком операций, сохраняют, открывают и слушают.
use super::{
    automation::SoundAutomation,
    plan::{PlaybackPlan, Purpose},
    shelves::Shelves,
    solids::{SolidsWorks, Stock},
    sound_graphs::{SoundChoices, SoundGraphs},
    timeline::{TimelineBuilder, build_timeline},
};
use crate::{
    model::{
        ids::ClipId,
        knowledge::Knowledge,
        physics::Strike,
        project::{Place, Project},
        settings::ProjectSettings,
    },
    project_file::{decode, encode},
};
use document::editor::Basis;
use media_engine::{
    audio::{AudioMixer, GraphSettings, SoundWorkshop, TrackGraph},
    test_support::{gpu, media},
    time::{MediaRange, MediaTime},
    timeline::{AudioClip, AudioEffect, Material, Timeline},
};
use operations::{Performed, Stage, perform};
use property::Id;
use protocol::{Command, ObjectId, VariantId};
use serde_json::{Value, json};
use sound::{
    Graph, Link, NodeKey, Note, NoteId, Origin, Passage, Pitch, ProjectTime, SampleRate, Score,
};
use std::{collections::HashSet, sync::Arc};

const RATE: u32 = 48_000;
/// Эталон и видеокарта расходятся не больше: общий допуск узлов графа и запас на звон, который складывает много синусов.
const CLOSE: f32 = 3e-5;

fn performed(project: &Project, commands: Value) -> Performed {
    let commands: Vec<Command> = serde_json::from_value(commands).unwrap();
    let knowledge = Knowledge::default();
    let stage = Stage {
        snapshot: project,
        place: Place::MAIN,
        variant: VariantId(1),
        basis: Basis::Final(&knowledge),
    };
    perform(stage, &commands).unwrap_or_else(|refusal| panic!("{refusal:?}"))
}

/// Новый проект из этих команд, записанный в файл и открытый заново.
pub(crate) fn opened(commands: Value) -> Project {
    let made = performed(&Project::new(ProjectSettings::default()), commands).document;
    reopened(&made)
}

fn reopened(project: &Project) -> Project {
    decode(&encode(project).unwrap()).unwrap()
}

pub(crate) fn after(project: &Project, commands: Value) -> Project {
    performed(project, commands).document
}

pub(crate) fn clip_named(project: &Project, name: &str) -> ClipId {
    let mut clips = project.tracks().iter().flat_map(|track| track.clips());
    clips.find(|clip| clip.name() == name).unwrap().id()
}

fn wire(clip: ClipId) -> String {
    ObjectId::Clip(clip.value()).to_string()
}

pub(crate) fn shelves() -> Shelves {
    Shelves::within("/nonexistent")
}

fn on_card() -> Shelves {
    Shelves {
        sounds: SoundGraphs::of_helper(gpu(), SoundChoices::default()),
        ..shelves()
    }
}

fn timeline_on(project: &Project, shelves: &Shelves) -> Timeline {
    let plan = PlaybackPlan::snapshot(project).unwrap();
    build_timeline(
        &plan,
        &HashSet::new(),
        &SoundAutomation::default(),
        shelves,
        &Default::default(),
    )
}

pub(crate) fn timeline(project: &Project) -> Timeline {
    timeline_on(project, &shelves())
}

/// Оба канала вперемежку: `seconds` секунд с начала монтажа, кусками неровной длины, как читает проигрыватель.
pub(crate) fn heard(timeline: &Timeline, seconds: f64) -> Vec<f32> {
    heard_from(timeline, 0.0, seconds)
}

fn heard_from(timeline: &Timeline, from: f64, seconds: f64) -> Vec<f32> {
    let sample = |at: f64| (at * f64::from(RATE)).round() as usize;
    let (first, frames) = (sample(from), sample(seconds));
    let mut mixer = AudioMixer::new();
    let mut sound = vec![0.0; frames * 2];
    let mut at = 0;
    for length in [480, 4_801, 37, 9_600].into_iter().cycle() {
        if at == frames {
            break;
        }
        let end = (at + length).min(frames);
        let piece = &mut sound[at * 2..end * 2];
        let issues = mixer.mix(timeline, timeline.audio, (first + at) as i64, piece);
        assert_eq!(issues, []);
        at = end;
    }
    sound
}

pub(crate) fn loudest(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |most, value| most.max(value.abs()))
}

fn piece(sound: &[f32], from: f64, to: f64) -> &[f32] {
    let place = |at: f64| (at * f64::from(RATE)).round() as usize * 2;
    &sound[place(from)..place(to)]
}

#[track_caller]
fn assert_close(one: &[f32], other: &[f32], allowed: f32) {
    assert_eq!(one.len(), other.len());
    let apart = one
        .iter()
        .zip(other)
        .map(|(one, other)| (one - other).abs());
    let worst = apart.fold(0.0, f32::max);
    assert!(worst <= allowed, "разошлись на {worst}");
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn at(seconds: f64) -> ProjectTime {
    ProjectTime::from_ticks((seconds * sound::TICKS_PER_SECOND as f64).round() as i64)
}

/// Тот же звук, собранный руками: один граф из узлов `names`, без проекта и моста.
fn by_hand(names: &[&str], score: Score, (start, end): (f64, f64)) -> Timeline {
    let nodes: Vec<_> = (1u32..)
        .zip(names)
        .map(|(key, name)| {
            (
                NodeKey(key),
                sound::built_in_node(id(name)).unwrap().clone(),
            )
        })
        .collect();
    let links = nodes.windows(2).map(|pair| Link {
        from: Origin::Node(pair[0].0),
        to: pair[1].0,
        port: pair[1].1.inputs()[0].id,
        passage: Passage::Instant,
    });
    let graph = Graph {
        links: links.collect(),
        exit: nodes.last().unwrap().0,
        nodes,
    };
    let workshop = SoundWorkshop::on_processor(GraphSettings::default());
    let show = TrackGraph::new(workshop.prepare(&graph).unwrap(), score).unwrap();
    let mut empty = timeline(&Project::new(ProjectSettings::default()));
    let time = |at: f64| MediaTime::from_secs_f64(at);
    let mut clip: AudioClip =
        media_engine::test_support::audio_clip(1, "none".into(), start, end, start);
    clip.range = MediaRange::new(time(start), time(end));
    clip.segment.material = Material::Silence;
    clip.effects = vec![AudioEffect::Graph(show)].into();
    empty.audio_clips = vec![clip];
    empty.audio.sample_rate = RATE;
    empty
}

fn bell(notes: Value, timeline: Value) -> Value {
    json!({"op": "instrument.place", "as": "bell", "input": {"new": {
        "name": "Колокол", "sound": {"name": "bell"}, "timeline": timeline,
        "values": {"decay": 0.8},
        "plays": {"notes": {"notes": notes}}
    }}})
}

/// Колокол с эхом в темпе 90: первая нота на сетке, вторая свободная.
fn song() -> Value {
    json!([
        {"op": "music.set_tempo", "input": {"tempo": 90}},
        bell(json!([
            {"from": "0q", "to": "1q", "pitch": 72},
            {"from": "3/2q", "to": "2q", "pitch": 79, "strength": 0.5, "expression": {"pan": -60}},
            {"from": "1.5s", "to": "1.75s", "pitch": 67}
        ]), json!({"start": "0.25s", "end": "2.25s"})),
        {"op": "effect.add", "input": {"clip": {"$created": "bell"}, "kind": {"named": {"name": "echo", "values": {"time": 0.2, "feedback": 40, "mix": 35}}}}},
    ])
}

/// Имя звучания: от него зависит то, что в звуке случайно.
fn sounding(project: &Project, clip: &str, number: usize) -> NoteId {
    let clip = clip_named(project, clip);
    let played = project.played_notes(project.clip(clip).unwrap());
    let mut notes: Vec<_> = played.iter().map(|own| own.note).collect();
    notes.sort_unstable();
    NoteId {
        note: notes[number - 1].value(),
        place: clip.value() << 20,
    }
}

fn song_by_hand(project: &Project) -> Timeline {
    let beat = 60.0 / 90.0;
    let note = |number, from: f64, to: f64, pitch| {
        Note::new(
            sounding(project, "Колокол", number),
            at(0.25 + from),
            at(0.25 + to),
            Pitch(pitch),
        )
    };
    let notes = vec![
        note(1, 0.0, beat, 72.0),
        note(2, 1.5 * beat, 2.0 * beat, 79.0)
            .with_strength(0.5)
            .with(id("pan"), -60.0),
        note(3, 1.5, 1.75, 67.0),
    ];
    let score = Score::default()
        .plus_notes(NodeKey(1), notes)
        .with_knob(NodeKey(1), id("decay"), 0.8)
        .with_knob(NodeKey(2), id("time"), 0.2)
        .with_knob(NodeKey(2), id("feedback"), 40.0)
        .with_knob(NodeKey(2), id("mix"), 35.0);
    by_hand(&["bell", "echo"], score, (0.25, 12.0))
}

/// Проект из команд звучит отсчёт в отсчёт как тот же граф, собранный руками; на видеокарте — в пределах допуска узлов.
#[test]
fn a_written_song_sounds_as_the_graph_built_by_hand() {
    let project = opened(song());
    let expected = heard(&song_by_hand(&project), 5.0);
    assert!(loudest(piece(&expected, 0.25, 1.0)) > 0.05);
    let sound = heard(&timeline(&project), 5.0);
    assert_eq!(loudest(piece(&sound, 0.0, 0.25)), 0.0);
    assert!(sound == expected, "разошлись на {}", {
        let pairs = sound.iter().zip(&expected);
        pairs
            .map(|(one, other)| (one - other).abs())
            .fold(0.0, f32::max)
    });
    // Клип кончился на 2,25 с, а эхо и звон ещё слышны.
    assert!(loudest(piece(&sound, 2.3, 2.6)) > 0.005);
    let card = on_card();
    assert_close(&heard(&timeline_on(&project, &card), 5.0), &expected, CLOSE);
    assert!(card.sounds.has_workshop());
}

/// Смена темпа двигает ноту на сетке, а свободная стоит.
#[test]
fn tempo_moves_what_stands_on_the_grid() {
    let project = opened(json!([bell(
        json!([{"from": "2q", "to": "3q", "pitch": 72}, {"from": "0.25s", "to": "0.5s", "pitch": 60}]),
        json!({"start": "0s", "end": "4s"})
    )]));
    let starts = |project: &Project| -> Vec<f64> {
        let clip = project.clip(clip_named(project, "Колокол")).unwrap();
        let played = project.played_notes(clip).into_iter();
        played
            .map(|note| note.timeline.start().as_secs_f64())
            .collect()
    };
    assert_eq!(starts(&project), [0.25, 1.0]);
    let slow = after(
        &project,
        json!([{"op": "music.set_tempo", "input": {"tempo": 60}}]),
    );
    assert_eq!(starts(&slow), [0.25, 2.0]);
    let sound = heard(&timeline(&slow), 2.2);
    let quick = heard(&timeline(&project), 2.2);
    assert!(piece(&sound, 0.0, 1.0) == piece(&quick, 0.0, 1.0));
    assert!(loudest(piece(&quick, 1.0, 1.1)) > 2.0 * loudest(piece(&sound, 1.0, 1.1)));
}

fn pad() -> Project {
    let commands = json!([
        {"op": "instrument.place", "as": "pad", "input": {"new": {
            "name": "Подклад", "sound": {"name": "pad"}, "timeline": {"start": "0s", "end": "4s"},
            "values": {"attack": 0.05, "release": 0.4},
            "plays": {"notes": {"notes": [{"from": "0s", "to": "3s", "pitch": 60}]}}
        }}},
        {"op": "effect.add", "input": {"clip": {"$created": "pad"}, "kind": {"named": {"name": "reverb"}}}},
    ]);
    opened(commands)
}

/// Клип разрезали посреди ноты: она тянется через разрез, и звук тот же до отсчёта.
#[test]
fn a_cut_through_a_held_note_is_not_heard() {
    let whole = pad();
    let expected = heard(&timeline(&whole), 6.0);
    assert!(loudest(piece(&expected, 2.0, 2.2)) > 0.02);
    let clip = wire(clip_named(&whole, "Подклад"));
    let cut = after(
        &whole,
        json!([{"op": "clip.split", "input": {"clips": [clip], "at": "2s"}}]),
    );
    assert_eq!(
        cut.tracks()
            .iter()
            .map(|track| track.clips().len())
            .sum::<usize>(),
        2
    );
    let timeline = timeline(&reopened(&cut));
    assert_eq!(timeline.audio_clips.len(), 1, "играет один граф");
    assert!(heard(&timeline, 6.0) == expected);
}

/// По колоколу второй раз не бьют: в разрезанном клипе он звенит дальше, и ни один отсчёт не меняется.
#[test]
fn a_cut_through_a_ringing_bell_is_not_heard() {
    let whole = opened(song());
    let expected = heard(&timeline(&whole), 4.0);
    let clip = wire(clip_named(&whole, "Колокол"));
    // Разрез посреди первой ноты: вторая и третья остаются в правой половине.
    let cut = after(
        &whole,
        json!([{"op": "clip.split", "input": {"clips": [clip], "at": "0.5s"}}]),
    );
    assert!(heard(&timeline(&cut), 4.0) == expected);
    // Левой половины не стало: колокол, по которому ударили в ней, молчит, а не звенит с середины.
    let rest = after(
        &cut,
        json!([{"op": "clip.delete", "input": {"clips": [clip]}}]),
    );
    let rest = heard(&timeline(&rest), 4.0);
    assert_eq!(loudest(piece(&rest, 0.0, 1.24)), 0.0);
    assert!(loudest(piece(&rest, 1.3, 1.5)) > 0.01);
}

/// Ноту поправили внутри графики: снаружи слышен новый звук, хотя сама графика осталась на месте.
#[test]
fn an_edited_note_is_heard_through_a_compound_clip() {
    let project = opened(song());
    let clip = clip_named(&project, "Колокол");
    let own = project.clip(clip).unwrap();
    let note = project.played_notes(own)[0].note;
    let (pattern, _) = own.performance().unwrap().pattern().unwrap();
    let folded = after(
        &project,
        json!([{"op": "graphic.fold", "input": {"clips": [wire(clip)]}}]),
    );
    let edited = after(
        &folded,
        json!([{"op": "pattern.edit_notes", "input": {
            "pattern": ObjectId::Pattern(pattern.value()).to_string(),
            "notes": [{"change": {"note": ObjectId::Note(note.value()).to_string(),
                "change": {"strength": 0}}}]}}]),
    );
    let mut builder = TimelineBuilder::default();
    let shelves = shelves();
    let mut listen = |project: &Project| {
        let plan = Arc::new(PlaybackPlan::snapshot(project).unwrap());
        let empty = Arc::default();
        let montage = builder.build(
            &plan,
            &HashSet::new(),
            &empty,
            &shelves,
            &Default::default(),
        );
        loudest(piece(&heard(&montage, 1.0), 0.0, 0.5))
    };
    assert!(listen(&folded) > 0.05);
    assert!(listen(&edited) < 1e-3);
}

/// Половину убрали: нота обрывается вместе с клипом, но не щелчком, а своим хвостом и залом.
#[test]
fn a_note_is_let_go_with_its_clip_and_rings_out() {
    let whole = pad();
    let clip = wire(clip_named(&whole, "Подклад"));
    let short = after(
        &whole,
        json!([{"op": "clip.trim_to", "input": {"clips": [clip], "edge": "end", "at": "1s"}}]),
    );
    let (long, sound) = (heard(&timeline(&whole), 4.0), heard(&timeline(&short), 4.0));
    assert!(piece(&sound, 0.0, 1.0) == piece(&long, 0.0, 1.0));
    assert!(loudest(piece(&sound, 1.05, 1.2)) > 0.01, "хвост слышен");
    assert!(loudest(piece(&sound, 3.0, 3.2)) < loudest(piece(&long, 2.0, 2.2)) * 0.1);
    // Клип с затуханием кончается вместе со своим краем.
    let faded = after(
        &short,
        json!([{"op": "clip.set_fades", "input": {"clip": clip, "fades": {"fade_in": "0s", "fade_out": "0.3s"}}}]),
    );
    let faded = heard(&timeline(&faded), 2.0);
    assert_eq!(loudest(piece(&faded, 1.0, 2.0)), 0.0);
}

/// Файл с залом: хвост доигрывает за концом клипа, а под ним звучит следующий клип.
#[test]
fn the_room_of_a_file_rings_after_its_clip() {
    let path = media(
        "bridge-tone.wav",
        "-f lavfi -i aevalsrc=0.3*sin(2*PI*330*t):s=48000:d=6 -c:a pcm_f32le",
    );
    let project = |effects: Value| {
        opened(json!([
            {"op": "media.add", "as": "tone", "input": {"file": {
                "name": "tone.wav", "path": path, "has_audio": true, "duration": "6s"}}},
            {"op": "clip.insert", "as": "own", "input": {"new": {
                "name": "Тон",
                "content": {"media": {"media": {"$created": "tone"}, "stream": "audio"}},
                "timeline": {"start": "0s", "end": "1s"}}, "place": {"new_track": "bottom"}}},
            {"op": "effect.add", "input": {"clip": {"$created": "own"}, "kind": {"named": {"name": "low_pass"}}}},
            effects,
        ]))
    };
    let nothing = json!({"op": "music.set_tempo", "input": {"tempo": 100}});
    let plain = timeline(&project(nothing));
    assert_eq!(plain.audio_clips[0].tail, MediaTime::ZERO);
    assert_eq!(loudest(piece(&heard(&plain, 2.0), 1.0, 2.0)), 0.0);
    let room = json!({"op": "effect.add", "input": {"clip": {"$created": "own"}, "kind": {"named": {"name": "reverb"}}}});
    let room = timeline(&project(room));
    let kinds: Vec<bool> = room.audio_clips[0]
        .effects
        .at(MediaTime::ZERO)
        .iter()
        .map(|effect| matches!(effect, AudioEffect::Graph(_)))
        .collect();
    assert_eq!(kinds, [false, true]);
    let sound = heard(&room, 3.0);
    assert!(loudest(piece(&sound, 1.05, 1.3)) > 0.01);
    // Продолжения файла под хвостом нет: зал затихает.
    assert!(loudest(piece(&sound, 2.8, 3.0)) < loudest(piece(&sound, 1.05, 1.3)) * 0.5);
}

/// Хвост не длиннее, чем разрешила настройка.
#[test]
fn the_longest_tail_is_a_choice() {
    let project = pad();
    let tail = |longest: u64| {
        let choices = SoundChoices {
            longest_tail: std::time::Duration::from_secs(longest),
            ..SoundChoices::default()
        };
        let shelves = Shelves {
            sounds: SoundGraphs::on_processor(choices),
            ..shelves()
        };
        timeline_on(&project, &shelves).audio_clips[0]
            .tail
            .as_secs_f64()
    };
    assert_eq!((tail(0), tail(1)), (0.0, 1.0));
    assert!(tail(300) > 1.5 && tail(300) < 30.0, "зал стихает сам");
}

/// Прежний проект идёт прежней дорогой: ни мастерской, ни графов, ни хвостов.
#[test]
fn a_project_without_nodes_does_not_start_the_workshop() {
    let path = media(
        "bridge-plain.wav",
        "-f lavfi -i aevalsrc=0.3*sin(2*PI*220*t):s=48000:d=2 -c:a pcm_f32le",
    );
    let project = opened(json!([
        {"op": "media.add", "as": "tone", "input": {"file": {
            "name": "tone.wav", "path": path, "has_audio": true, "duration": "2s"}}},
        {"op": "clip.insert", "as": "own", "input": {"new": {
            "content": {"media": {"media": {"$created": "tone"}, "stream": "audio"}},
            "timeline": {"start": "0s", "end": "2s"}}, "place": {"new_track": "bottom"}}},
        {"op": "effect.add", "input": {"clip": {"$created": "own"}, "kind": {"named": {"name": "high_pass"}}}},
    ]));
    let card = on_card();
    let timeline = timeline_on(&project, &card);
    assert!(loudest(&heard(&timeline, 1.0)) > 0.2);
    assert!(!card.sounds.has_workshop());
    let clip = &timeline.audio_clips[0];
    assert_eq!(
        (clip.tail, clip.range.end),
        (MediaTime::ZERO, MediaTime::from_secs_f64(2.0))
    );
}

/// Скорость делает ноты чаще, обратный ход играет их с конца, а звучит каждая как обычно.
#[test]
fn speed_and_reverse_move_the_notes_and_not_their_sound() {
    let project = opened(json!([bell(
        json!([{"from": "0s", "to": "0.1s", "pitch": 72}, {"from": "1.5s", "to": "1.6s", "pitch": 60}]),
        json!({"start": "0s", "end": "2s"})
    )]));
    let clip = wire(clip_named(&project, "Колокол"));
    let single = |number: usize, pitch: f32, start: f64| {
        let note = Note::new(
            sounding(&project, "Колокол", number),
            at(start),
            at(start + 0.1),
            Pitch(pitch),
        );
        let score = Score::default()
            .plus_notes(NodeKey(1), vec![note])
            .with_knob(NodeKey(1), id("decay"), 0.8);
        heard(&by_hand(&["bell"], score, (0.0, 6.0)), 1.0)
    };
    let quick = after(
        &project,
        json!([{"op": "clip.set_speeds", "input": {"paces": [{"clip": clip, "speed": {"speed": "2"}}]}}]),
    );
    let sound = heard(&timeline(&quick), 1.0);
    let expected: Vec<f32> = single(1, 72.0, 0.0)
        .iter()
        .zip(single(2, 60.0, 0.75))
        .map(|(one, other)| one + other)
        .collect();
    assert_close(&sound, &expected, 1e-6);
    let back = after(
        &project,
        json!([{"op": "clip.set_reversed", "input": {"clips": [clip], "reversed": true}}]),
    );
    let clip = back.clip(clip_named(&back, "Колокол")).unwrap();
    let starts: Vec<f64> = back
        .played_notes(clip)
        .iter()
        .map(|note| note.timeline.start().as_secs_f64())
        .collect();
    assert!(
        (starts[0] - 0.4).abs() < 1e-3 && (starts[1] - 1.9).abs() < 1e-3,
        "{starts:?}"
    );
    assert!(loudest(piece(&heard(&timeline(&back), 1.0), 0.4, 0.6)) > 0.01);
}

/// Ветер дует только внутри клипа, а инструмент, которого здесь нет, молчит и остаётся в проекте.
#[test]
fn wind_blows_within_its_clip_and_a_stranger_is_silent() {
    let project = opened(json!([
        {"op": "instrument.place", "input": {"new": {
            "name": "Ветер", "sound": {"name": "wind"}, "timeline": {"start": "1s", "end": "2s"}}}},
        {"op": "instrument.place", "input": {"new": {
            "name": "Чужой", "sound": {"provider": "vst3", "name": "Serum"},
            "timeline": {"start": "0s", "end": "3s"},
            "plays": {"notes": {"notes": [{"from": "0q", "to": "4q", "pitch": 60}]}}}}},
    ]));
    let timeline = timeline(&project);
    let sound = heard(&timeline, 3.0);
    assert_eq!(loudest(piece(&sound, 0.0, 1.0)), 0.0);
    assert!(loudest(piece(&sound, 1.2, 1.8)) > 0.01);
    assert_eq!(loudest(piece(&sound, 2.0, 3.0)), 0.0);
    // Края не щёлкают: порыв начинается и кончается за четыре миллисекунды.
    let usual = loudest(piece(&sound, 1.2, 1.8));
    assert!(loudest(piece(&sound, 1.0, 1.0002)) < 0.2 * usual);
    assert!(loudest(piece(&sound, 1.9998, 2.0)) < 0.2 * usual);
    assert_eq!(timeline.audio_clips.len(), 1);
    assert!(project.clip(clip_named(&project, "Чужой")).is_some());
}

/// Переход между клипами ветра — наложение: один стихает, другой нарастает, и провала посередине нет.
#[test]
fn wind_does_not_drop_in_the_middle_of_a_transition() {
    let wind = |name: &str, start: &str, end: &str, place: Value| {
        json!({"op": "instrument.place", "as": name, "input": {"new": {
            "name": name, "sound": {"name": "wind"},
            "timeline": {"start": start, "end": end}, "place": place}}})
    };
    let project = opened(json!([
        wind("first", "0s", "2s", json!({"new_track": "bottom"})),
        wind("second", "2s", "4s", json!({"track": {"$created": "first"}})),
        {"op": "transition.add", "input": {"duration": "1s",
            "joint": {"cut": {"outgoing": {"$created": "first"}, "incoming": {"$created": "second"}}},
            "kind": {"named": {"name": "cross_dissolve"}}}},
    ]));
    let montage = timeline(&project);
    assert_eq!(montage.audio_clips.len(), 2);
    let steady = timeline(&opened(json!([wind(
        "one",
        "0s",
        "4s",
        json!({"new_track": "bottom"})
    )])));
    let middle = |montage: &Timeline| {
        let sound = heard(montage, 4.0);
        let part = piece(&sound, 1.95, 2.05);
        part.iter().map(|value| value * value).sum::<f32>().sqrt()
    };
    // Ветер у обоих клипов один и тот же, и посередине перехода обе половины складываются.
    let share = middle(&montage) / middle(&steady);
    assert!((1.2..1.6).contains(&share), "{share}");
}

/// Ключи ручки инструмента и обработки слышны в свои моменты.
#[test]
fn keys_of_an_instrument_and_of_its_effect_are_heard() {
    let whole = pad();
    let clip = wire(clip_named(&whole, "Подклад"));
    let key = |at: &str, value: f64| json!({"op": "key.set", "input": {"clip": clip, "knob": "instrument.level", "at": at, "value": value}});
    let fading = after(&whole, json!([key("1s", 100.0), key("2s", 0.0)]));
    let sound = heard(&timeline(&reopened(&fading)), 3.0);
    let of = |from: f64, to: f64| loudest(piece(&sound, from, to));
    assert!(of(0.6, 1.0) > 0.05);
    // Остаётся один зал, и он тише самого звука.
    assert!(
        of(2.6, 2.9) < of(0.6, 1.0) * 0.2,
        "{} и {}",
        of(2.6, 2.9),
        of(0.6, 1.0)
    );
}

/// Правка одной ноты посреди игры не щёлкает и не трогает остальных: звук после неё тот же, что с начала.
#[test]
fn an_edit_under_the_playhead_keeps_the_rest_of_the_sound() {
    let first = pad();
    let clip = wire(clip_named(&first, "Подклад"));
    let second = after(
        &first,
        json!([{"op": "key.set", "input": {"clip": clip, "knob": "instrument.level", "at": "2.5s", "value": 40}},
               {"op": "key.set", "input": {"clip": clip, "knob": "instrument.level", "at": "0s", "value": 100}}]),
    );
    let mut builder = TimelineBuilder::default();
    let mut build = |project: &Project| {
        let plan = Arc::new(PlaybackPlan::snapshot(project).unwrap());
        let empty = Arc::default();
        builder.build(
            &plan,
            &HashSet::new(),
            &empty,
            &shelves(),
            &Default::default(),
        )
    };
    let (one, other) = (build(&first), build(&second));
    let mut mixer = AudioMixer::new();
    let mut sound = vec![0.0; 2 * 96_000];
    let (before, rest) = sound.split_at_mut(2 * 48_000);
    assert_eq!(mixer.mix(&one, one.audio, 0, before), []);
    assert_eq!(mixer.mix(&other, other.audio, 48_000, rest), []);
    let steps = sound.chunks(2).map(|frame| frame[0]).collect::<Vec<_>>();
    let steepest = |part: &[f32]| {
        let steps = part.windows(2).map(|pair| (pair[1] - pair[0]).abs());
        steps.fold(0.0, f32::max)
    };
    let usual = steepest(&steps[40_000..47_000]);
    assert!(
        steepest(&steps[47_900..49_000]) < usual * 1.5,
        "щелчок на месте правки"
    );
}

/// Квадрат падает на пол, а барабан и колокол отвечают на его удар.
fn falling() -> Value {
    let answers = |name: &str, sound: &str, hits: Value| {
        json!({"op": "instrument.place", "input": {"new": {
            "name": name, "sound": {"name": sound}, "timeline": {"start": "0s", "end": "6s"},
            "plays": {"hits": hits}}}})
    };
    json!([
        {"op": "clip.connect", "as": "box", "input": {"new": {
            "name": "Ящик",
            "content": {"shape": {"kind": "rectangle", "values": {"width": 100, "height": 100}}},
            "timeline": {"start": "0s", "end": "6s"}, "look": {"position_y": -300}}}},
        {"op": "physics.add", "input": {"clip": {"$created": "box"},
            "physics": {"values": {"acts": "solid", "bounce": 0}}}},
        answers("Барабан", "drum", json!({"of": [{"$created": "box"}]})),
        answers("Капель", "bell", json!({"of": [{"$created": "box"}], "length": "0.25s"})),
    ])
}

/// Монтаж с посчитанной физикой: удары приходят партитурой, а тела остаются на видеокарте.
fn fallen(project: &Project) -> (Timeline, Vec<Strike>) {
    let works = SolidsWorks::new(gpu(), Arc::new(|| {})).unwrap();
    let stock = Stock {
        offline: HashSet::new(),
        shelves: shelves(),
        permits: Default::default(),
        purpose: Purpose::Final,
    };
    let maker = works.maker(stock);
    let plan = PlaybackPlan::snapshot_with(project, &Knowledge::default(), Some(maker)).unwrap();
    let timeline = build_timeline(
        &plan,
        &HashSet::new(),
        &SoundAutomation::default(),
        &shelves(),
        &Default::default(),
    );
    let own = clip_named(project, "Ящик");
    let mut clips = plan.montage().clips();
    let own = clips.find(|clip| clip.id() == own).unwrap();
    (timeline, own.strikes_of(&[own.id()], own.timeline()))
}

/// Удар упавшего тела звучит один раз и в свой отсчёт: звук тот же, что у одного удара, поставленного руками.
#[test]
fn a_fallen_body_is_heard_once_and_at_its_own_sample() {
    let project = opened(falling());
    let (timeline, strikes) = fallen(&project);
    assert_eq!(strikes.len(), 1, "{strikes:?}");
    let when = ProjectTime::from_ticks(strikes[0].at.ticks());
    let strength = strikes[0].effect().min(1.0);
    let number = 1 << 63 | clip_named(&project, "Ящик").value() << 20;
    let drum = Score::default().with_strikes(
        NodeKey(1),
        vec![sound::Strike {
            id: number,
            at: when,
            strength,
        }],
    );
    let ends = ProjectTime::from_ticks(when.ticks() + sound::TICKS_PER_SECOND / 4);
    // Тоника проекта в средней октаве: высоту никто не назвал.
    let bell = Note::new(NoteId::once(number), when, ends, Pitch(60.0)).with_strength(strength);
    let bell = Score::default().plus_notes(NodeKey(1), vec![bell]);
    let single = |clip: &str, name: &str, score: Score| {
        let mut alone = timeline.clone();
        let id = clip_named(&project, clip).value();
        alone.audio_clips.retain(|own| own.id == id);
        let expected = heard(&by_hand(&[name], score, (0.0, 12.0)), 4.0);
        assert!(heard(&alone, 4.0) == expected, "{name}");
        expected
    };
    let expected = single("Барабан", "drum", drum);
    // Клип барабана разрезан раньше удара: слышит его одна половина.
    let drums = wire(clip_named(&project, "Барабан"));
    let cut = after(
        &project,
        json!([{"op": "clip.split", "input": {"clips": [drums], "at": "0.3s"}}]),
    );
    let (mut cut, _) = fallen(&cut);
    let drums = clip_named(&project, "Барабан").value();
    cut.audio_clips.retain(|own| own.id == drums);
    assert!(heard(&cut, 4.0) == expected);
    single("Капель", "bell", bell);
    let first = expected.iter().position(|value| *value != 0.0).unwrap() / 2;
    let sample = SampleRate::new(RATE).unwrap().frame_at(when) as usize;
    assert!(
        (sample..sample + 4).contains(&first),
        "{first} вместо {sample}"
    );
    // Клип, который начинается после удара, о нём не знает.
    let late = after(
        &project,
        json!([{"op": "clip.trim_to", "input": {"clips": [wire(clip_named(&project, "Барабан"))],
            "edge": "start", "at": "1.5s"}}]),
    );
    let (late, _) = fallen(&late);
    assert!(late.audio_clips.iter().all(|own| own.id != drums));
    // Пуск сразу после удара его не повторяет, а продолжает.
    let later = (sample + 480) as f64 / f64::from(RATE);
    let rest = heard_from(&timeline, later, 1.0);
    let whole = heard(&timeline, later + 1.0);
    assert_close(&rest, &whole[whole.len() - rest.len()..], 1e-4);
}

/// Отмена возвращает прежний звук, повтор — новый.
#[test]
fn undo_and_redo_are_heard() {
    let project = opened(song());
    let instrument = project.clip(clip_named(&project, "Колокол")).unwrap();
    let instrument = instrument.performance().unwrap().instrument().value();
    let change = performed(
        &project,
        json!([{"op": "instrument.set", "input": {
            "instrument": ObjectId::Instrument(instrument).to_string(), "values": {"decay": 3.0}}}]),
    );
    let mut editor = document::editor::EditorController::new(project);
    let before = heard(&timeline(editor.document()), 4.0);
    for command in change.commands {
        editor.apply(Place::MAIN, command).unwrap();
    }
    let changed = heard(&timeline(editor.document()), 4.0);
    assert!(changed != before);
    editor.undo().unwrap();
    assert!(heard(&timeline(editor.document()), 4.0) == before);
    editor.redo().unwrap();
    assert!(heard(&timeline(editor.document()), 4.0) == changed);
}

/// Инструмент внутри составного клипа звучит так же, а обработка дорожки действует на инструменты тоже.
#[test]
fn an_instrument_sounds_inside_a_compound_clip() {
    let project = opened(song());
    let expected = heard(&timeline(&project), 2.0);
    let clip = wire(clip_named(&project, "Колокол"));
    let folded = after(
        &project,
        json!([{"op": "graphic.fold", "input": {"clips": [clip]}}]),
    );
    let folded = timeline(&reopened(&folded));
    assert!(matches!(
        folded.audio_clips[0].segment.material,
        Material::Montage(_)
    ));
    assert_close(&heard(&folded, 2.0), &expected, 1e-5);
}

/// Зал на дорожке звучит как зал на её единственном клипе.
#[test]
fn a_room_on_the_track_is_the_room_on_its_clip() {
    let on_clip = pad();
    let clip = clip_named(&on_clip, "Подклад");
    let room = on_clip.clip(clip).unwrap().effects().instances()[0].id();
    let track = on_clip.track_of_clip(clip).unwrap().id();
    let on_track = after(
        &on_clip,
        json!([
            {"op": "effect.remove", "input": {"clip": wire(clip),
                "effect": ObjectId::Effect(room.value()).to_string()}},
            {"op": "track.add_effect", "input": {
                "track": ObjectId::Track(track.value()).to_string(),
                "kind": {"named": {"name": "reverb"}}}},
        ]),
    );
    let on_track = timeline(&on_track);
    assert_eq!(
        on_track.audio_tracks[0].effects.at(MediaTime::ZERO).len(),
        1
    );
    assert_close(
        &heard(&on_track, 4.0),
        &heard(&timeline(&on_clip), 4.0),
        1e-5,
    );
}

/// Один граф играет клипы, пока звук между ними не прерывают: затухание и другие обработки делят их.
#[test]
fn a_fade_between_clips_divides_their_graph() {
    let whole = pad();
    let first = clip_named(&whole, "Подклад");
    let cut = after(
        &whole,
        json!([{"op": "clip.split", "input": {"clips": [wire(first)], "at": "2s"}}]),
    );
    let clips = cut.track_of_clip(first).unwrap().clips();
    let second = clips.iter().find(|clip| clip.id() != first).unwrap().id();
    let graphs = |project: &Project| timeline(project).audio_clips.len();
    assert_eq!(graphs(&cut), 1);
    let fade = |clip: ClipId, fade_in: &str, fade_out: &str| {
        json!([{"op": "clip.set_fades", "input": {"clip": wire(clip),
            "fades": {"fade_in": fade_in, "fade_out": fade_out}}}])
    };
    assert_eq!(graphs(&after(&cut, fade(second, "0.1s", "0s"))), 2);
    assert_eq!(graphs(&after(&cut, fade(first, "0s", "0.1s"))), 2);
    // Спад в самом начале и в самом конце клипов не разделяет.
    assert_eq!(graphs(&after(&cut, fade(first, "0.1s", "0s"))), 1);
    assert_eq!(graphs(&after(&cut, fade(second, "0s", "0.1s"))), 1);
    let filtered = json!([{"op": "effect.add", "input": {"clip": wire(second),
        "kind": {"named": {"name": "low_pass"}}}}]);
    assert_eq!(graphs(&after(&cut, filtered)), 2);
    // Дальше самого долгого хвоста вспоминать нечего.
    let track = ObjectId::Track(cut.track_of_clip(first).unwrap().id().value()).to_string();
    let away = |start: &str| {
        let start = json!([{"op": "clip.move", "input": {
            "clip": wire(second), "to": track, "start": start}}]);
        graphs(&after(&cut, start))
    };
    assert_eq!((away("20s"), away("40s")), (1, 2));
}

/// Окно играет эталоном, пока видеокарта собирает шейдеры, а потом берёт её граф и внутрь составного клипа.
#[test]
fn a_window_takes_the_graph_of_the_card_when_it_is_ready() {
    let project = opened(song());
    let clip = wire(clip_named(&project, "Колокол"));
    let folded = after(
        &project,
        json!([{"op": "graphic.fold", "input": {"clips": [clip]}}]),
    );
    let (told, news) = std::sync::mpsc::channel();
    let told = std::sync::Mutex::new(told);
    let wake = Arc::new(move || told.lock().unwrap().send(()).unwrap());
    let shelves = Shelves {
        sounds: SoundGraphs::of_window(gpu(), wake, SoundChoices::default()),
        ..shelves()
    };
    let plan = Arc::new(PlaybackPlan::snapshot(&folded).unwrap());
    let mut builder = TimelineBuilder::default();
    let empty = Arc::default();
    let build = |builder: &mut TimelineBuilder| {
        builder.build(
            &plan,
            &HashSet::new(),
            &empty,
            &shelves,
            &Default::default(),
        )
    };
    let first = build(&mut builder);
    news.recv_timeout(std::time::Duration::from_secs(60))
        .unwrap();
    let graph = |montage: &Timeline| {
        let Material::Montage(inside) = &montage.audio_clips[0].segment.material else {
            panic!("ждали составной клип");
        };
        let effects = inside.audio_clips[0]
            .effects
            .at(MediaTime::ZERO)
            .into_owned();
        let AudioEffect::Graph(graph) = effects[0].clone() else {
            panic!("ждали граф");
        };
        graph
    };
    assert!(builder.is_outdated(&shelves), "сборку пора повторить");
    let second = build(&mut builder);
    assert!(!builder.is_outdated(&shelves));
    assert_ne!(graph(&first), graph(&second), "граф теперь с видеокарты");
    let third = build(&mut builder);
    assert_eq!(graph(&second), graph(&third));
    let expected = heard(&first, 2.0);
    assert_close(&heard(&third, 2.0), &expected, CLOSE);
}

/// Замер: сколько стоит правка большой песни. Запускать отдельно:
/// `cargo test --release --bin fasticreator -- --ignored --nocapture a_long_song_is_rebuilt`.
#[test]
#[ignore = "замер скорости: cargo test --release --bin fasticreator -- --ignored --nocapture a_long_song_is_rebuilt"]
fn a_long_song_is_rebuilt() {
    let notes: Vec<Value> = (0..10_000)
        .map(|number| {
            json!({"from": format!("{number}/8q"), "to": format!("{}/8q", number + 1), "pitch": 48 + number % 36})
        })
        .collect();
    let project = opened(json!([
        bell(json!(notes), json!({"start": "0s", "end": "900s"})),
        {"op": "effect.add", "input": {"clip": {"$created": "bell"},
            "kind": {"named": {"name": "reverb"}}}},
        {"op": "key.set", "input": {"clip": {"$created": "bell"}, "knob": "instrument.level",
            "at": "0s", "value": 20}},
        {"op": "key.set", "input": {"clip": {"$created": "bell"}, "knob": "instrument.level",
            "at": "900s", "value": 80}},
    ]));
    let shelves = shelves();
    let measure = |name: &str, work: &mut dyn FnMut()| {
        let start = std::time::Instant::now();
        (0..10).for_each(|_| work());
        println!("{name}: {:.2} мс", start.elapsed().as_secs_f64() * 100.0);
    };
    measure("снимок плана", &mut || {
        PlaybackPlan::snapshot(&project).unwrap();
    });
    measure("снимок и таймлайн", &mut || {
        assert_eq!(timeline_on(&project, &shelves).audio_clips.len(), 1);
    });
}
