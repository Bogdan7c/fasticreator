//! Ноты от партитуры до чисел блока: место, длина, высота, свойства, теснота и правка под звуком.
use super::*;
use crate::{
    KnobValue,
    graph::Graph,
    node::{Node, NodeFiles},
    time::SampleRate,
    wave::Phase,
};

const RATE: u32 = 48_000;
const KEY: NodeKey = NodeKey(1);
/// Плавный край вытесненной ноты у проверочного узла.
const FADE: i64 = 100;

const PLAYER: &str = "format_version = 1
id = \"player\"
version = 1
name = \"Player\"
about = \"Plays notes in tests\"
kind = \"generator\"
over = \"frames\"
on_silence = \"runs\"

[notes]
reach = { knob = \"release\" }
most = 4
fade = { frames = 100 }
keeps = [\"release\", \"color\"]

[[notes.expression]]
id = \"pan\"
name = \"Pan\"
about = \"Left or right\"
type = \"float\"
unit = \"percent\"
default = 0
slider = [-100, 100]

[[notes.expression]]
id = \"slide\"
name = \"Slide\"
about = \"How much of the note glides to the next one\"
type = \"float\"
unit = \"percent\"
default = 0
slider = [0, 100]

[[notes.expression]]
id = \"stroke\"
name = \"Stroke\"
about = \"How the note is played\"
type = \"enum\"
default = \"plain\"
options = [
    { id = \"plain\", name = \"Plain\" },
    { id = \"staccato\", name = \"Staccato\" },
    { id = \"legato\", name = \"Legato\" },
]

[[knob]]
id = \"release\"
name = \"Release\"
about = \"How long the note fades after it is let go\"
type = \"float\"
unit = \"seconds\"
default = 0.125
slider = [0.01, 1]

[[knob]]
id = \"color\"
name = \"Color\"
about = \"Any frequency\"
type = \"float\"
unit = \"hertz\"
default = 100
slider = [10, 1000]
";

fn rate() -> SampleRate {
    SampleRate::new(RATE).unwrap()
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn graph() -> Graph {
    let shader = "fn sound(frame: u32, channel: u32) -> f32 { return 0.0; }";
    Graph {
        nodes: vec![(
            KEY,
            Node::from_files(NodeFiles::new(PLAYER, shader)).unwrap(),
        )],
        links: vec![],
        exit: KEY,
    }
}

fn note(number: u64, from: i64, to: i64, pitch: f32) -> Note {
    let moment = |frame| rate().start_of(frame);
    Note::new(NoteId::once(number), moment(from), moment(to), Pitch(pitch))
}

fn score(notes: Vec<Note>) -> Score {
    Score::default().plus_notes(KEY, notes)
}

fn played(score: &Score) -> PlayedScore {
    score.check(&graph()).unwrap();
    PlayedScore::new(&graph().check().unwrap(), score, rate(), 1e-3)
}

fn sounding(score: &PlayedScore, first: i64, frames: u32) -> Vec<(SoundingNote, Vec<u32>)> {
    let (mut notes, mut words) = (Vec::new(), Vec::new());
    score.notes(0, first, frames, (&mut notes, &mut words));
    let own = words.len().checked_div(notes.len()).unwrap_or(1).max(1);
    let words = words.chunks(own).map(<[u32]>::to_vec);
    notes.into_iter().zip(words).collect()
}

/// Всё, что слышно на одном отсчёте: высота, возраст, фаза и доля громкости. Кто ещё не вступил, того не слышно.
fn heard(score: &PlayedScore, frame: i64, block: u32) -> Vec<(f32, u32, Phase, f32)> {
    let first = frame.div_euclid(i64::from(block)) * i64::from(block);
    let at = (frame - first) as i32;
    let notes = sounding(score, first, block);
    let heard = notes.iter().filter_map(|(note, _)| {
        let age = note.age(at)?;
        Some((note.pitch, age, note.course.phase(age, 1.0), note.fade(at)))
    });
    heard.filter(|note| note.3 > 0.0).collect()
}

fn loudness(score: &PlayedScore, frame: i64) -> f32 {
    heard(score, frame, 64).iter().map(|note| note.3).sum()
}

/// Нота через границы блоков — одна и та же нота: возраст и фаза зависят только от номера отсчёта. После отпускания
/// она звучит ещё столько, сколько велит ручка.
#[test]
fn a_note_is_the_same_however_the_sound_is_cut() {
    let score = played(&score(vec![note(1, 1000, 9000, 69.0)]));
    for frame in [999, 1000, 1001, 5000, 8999, 9000, 14_999, 15_000] {
        let expected = if (1000..15_000).contains(&frame) {
            1
        } else {
            0
        };
        let whole = heard(&score, frame, 16_384);
        assert_eq!(whole.len(), expected, "{frame}");
        for block in [1, 64, 100, 333] {
            assert_eq!(heard(&score, frame, block), whole, "{frame}, блок {block}");
        }
    }
    // Ровно столько оборотов, сколько их у ля первой октавы.
    let (_, age, phase, _) = heard(&score, 9000, 64)[0];
    let turns = 440.0 * f64::from(age) / f64::from(RATE);
    let apart = f64::from(phase.0) / 4_294_967_296.0 - turns.fract();
    assert!(apart.abs() < 1e-4, "{apart}");
    let (note, _) = sounding(&score, 9000, 64)[0].clone();
    assert_eq!((note.released(0), note.released(-1)), (0, -1));
}

/// Ручку, которую нота запомнила, крутят под ней дальше — она звучит по-прежнему, а следующая берёт новое значение.
/// Длина хвоста у каждой тоже своя.
#[test]
fn a_note_keeps_the_knobs_it_began_with() {
    let point = |frame, value| Point {
        at: rate().start_of(frame),
        value,
        course: Course::Step,
    };
    let score = score(vec![note(1, 0, 1000, 60.0), note(2, 5000, 6000, 62.0)])
        .with_curve(KEY, id("release"), vec![point(0, 0.5), point(3000, 0.02)])
        .with_curve(KEY, id("color"), vec![point(0, 240.0), point(3000, 480.0)]);
    let score = played(&score);
    let notes = sounding(&score, 5000, 64);
    let kept: Vec<_> = notes
        .iter()
        .map(|(note, words)| {
            let ends = 5000 + i64::from(note.until);
            let values = [words[0], words[1]].map(f32::from_bits);
            (ends, values, words[2])
        })
        .collect();
    let step = |hertz: f64| Phase::step(hertz / f64::from(RATE)).0;
    assert_eq!(
        kept,
        [
            (1000 + 24_000, [0.5, 240.0], step(240.0)),
            (6000 + 960, [0.02, 480.0], step(480.0))
        ]
    );
}

/// Панорама приходит в единицах шейдера и в своих пределах, а свойство, которого узел не знает, ничего не меняет и
/// остаётся в партитуре.
#[test]
fn a_note_expresses_what_the_node_understands_and_keeps_the_rest() {
    let vibrato = id("vibrato");
    let notes = vec![
        note(1, 0, 100, 60.0),
        note(2, 0, 100, 60.0)
            .with(id("pan"), -50.0)
            .with(vibrato, 3.0),
        note(3, 0, 100, 60.0).with(id("pan"), 900.0),
        note(4, 0, 100, 60.0).with(id("pan"), f32::NAN),
    ];
    let score = score(notes);
    let pans: Vec<f32> = sounding(&played(&score), 0, 64)
        .iter()
        .map(|(_, words)| f32::from_bits(words[3]))
        .collect();
    assert_eq!(pans, [0.0, -0.5, 1.0, 0.0]);
    assert_eq!(
        score.notes[0].list[1].expression[1],
        (vibrato, KnobValue::Number(3.0))
    );
}

/// Штрих выбирают из списка, который объявил сам инструмент. До узла доходит номер варианта, а в партитуре лежит имя:
/// новый вариант в середине списка старых нот не собьёт. Чужой штрих и число вместо имени звучат как заводской.
#[test]
fn a_stroke_is_picked_from_the_list_of_the_instrument() {
    let stroke = |number, value| note(number, 0, 100, 60.0).with(id("stroke"), value);
    let notes = vec![
        note(1, 0, 100, 60.0),
        stroke(2, KnobValue::Choice(id("legato"))),
        stroke(3, KnobValue::Choice(id("pizzicato"))),
        stroke(4, KnobValue::Number(1.0)),
    ];
    let score = score(notes);
    let strokes: Vec<f32> = sounding(&played(&score), 0, 64)
        .iter()
        .map(|(_, words)| f32::from_bits(words[5]))
        .collect();
    assert_eq!(strokes, [0.0, 2.0, 0.0, 0.0]);
    let kept = &score.notes[0].list[2].expression;
    assert_eq!(
        kept[..],
        [(id("stroke"), KnobValue::Choice(id("pizzicato")))]
    );
}

/// Последняя половина ноты едет к ближайшему голосу следующего созвучия и приезжает точно в него. Фаза при этом не
/// рвётся и равна сумме частот.
#[test]
fn a_slide_arrives_at_the_nearest_note_of_the_next_chord() {
    let notes = vec![
        note(1, 0, 48_000, 57.0).with(id("slide"), 50.0),
        note(2, 48_000, 60_000, 64.0),
        note(3, 48_000, 60_000, 60.0),
        note(4, 50_000, 60_000, 58.0),
    ];
    let score = played(&score(notes));
    let (note, _) = sounding(&score, 0, 64)[0].clone();
    let hertz = |age| f64::from(note.course.hertz(age, RATE as f32));
    let (low, high) = (Pitch(57.0).hertz(), Pitch(60.0).hertz());
    for (age, expected) in [
        (0, low),
        (24_000, low),
        (36_000, (low + high) / 2.0),
        (48_000, high),
        (52_000, high),
    ] {
        assert!((hertz(age) - expected).abs() < 0.3, "{age}: {}", hertz(age));
    }
    let mut turns = 0.0;
    for age in 0..52_800u32 {
        let phase = note.course.phase(age, 1.0).0;
        let apart = phase.wrapping_sub(Phase::of_turns(turns).0).cast_signed();
        assert!(apart.unsigned_abs() < 1 << 25, "{age}: {apart}");
        turns += if age < 48_000 { hertz(age) } else { high } / f64::from(RATE);
    }
    // Высота меняется ровно: от отсчёта к отсчёту шаг фазы прирастает на одно и то же, без дрожи. На краях скольжения
    // остаётся только остаток от деления.
    let phase = |age| note.course.phase(age, 1.0).0;
    for age in 1..52_800u32 {
        let [before, now, after] = [age - 1, age, age + 1].map(phase);
        let steps = [now.wrapping_sub(before), after.wrapping_sub(now)];
        let grown = steps[1].wrapping_sub(steps[0]).cast_signed();
        let allowed = if age == 48_000 { 24_000 } else { 200 };
        assert!(grown.abs() <= allowed, "{age}: шаг прыгнул на {grown}");
    }
    // Без просьбы никто никуда не едет.
    let (next, _) = sounding(&score, 48_000, 64)[1].clone();
    assert_eq!(next.course.slide_frames, 0);
}

/// Пятая нота вытесняет самую старую из четырёх, и та стихает, а не обрывается. Короткие ноты, которые успели
/// отзвучать, мест не занимают.
#[test]
fn an_extra_note_takes_the_place_of_the_oldest() {
    let held = |number: u64, from| note(number, from, 100_000, 60.0 + number as f32);
    let three = || vec![held(1, 0), held(2, 100), held(3, 200)];
    // Каждая стихает ровно к началу следующей, и четвёртое место у них одно на всех.
    let short = (10..25).map(|number| {
        let from = (number as i64 - 10) * 6000 + 300;
        note(number, from, from, 30.0)
    });
    let calm = played(&score(three().into_iter().chain(short).collect()));
    let pitches = |score: &PlayedScore, frame| -> Vec<f32> {
        let notes = heard(score, frame, 64);
        notes.iter().map(|note| note.0).collect()
    };
    assert_eq!(pitches(&calm, 80_000), [61.0, 62.0, 63.0, 30.0]);
    let crowded = three().into_iter().chain([held(4, 300), held(5, 1500)]);
    let crowded = played(&score(crowded.collect()));
    assert_eq!(pitches(&crowded, 1500), [61.0, 62.0, 63.0, 64.0, 65.0]);
    assert_eq!(pitches(&crowded, 1500 + FADE), [62.0, 63.0, 64.0, 65.0]);
    let oldest = sounding(&crowded, 1500, 64)[0].0;
    assert_eq!((oldest.fade(0), oldest.fade(50)), (1.0, 0.5));
}

/// Один инструмент играет ноты нескольких клипов, и паттерн в них ходит по кругу: каждое повторение — отдельная нота
/// со своим числом, а хвост прошлого клипа звучит под началом следующего.
#[test]
fn many_clips_feed_one_instrument_and_its_tails_cross_them() {
    let pattern = |place: u64, start: i64| -> Vec<Note> {
        let notes = [(1, 0, 60.0), (2, 2000, 67.0)];
        let notes = notes.map(|(number, from, pitch)| Note {
            id: NoteId {
                note: number,
                place,
            },
            ..note(number, start + from, start + from + 1500, pitch)
        });
        notes.to_vec()
    };
    let score = (0..3).fold(Score::default(), |score, turn| {
        score.plus_notes(KEY, pattern(turn, turn as i64 * 4000))
    });
    let song = played(&score);
    // Ноты первого круга отпущены на 1500 и 3500 и стихают ещё 6000 отсчётов: под ними звучат обе ноты второго.
    let pitches: Vec<f32> = heard(&song, 6100, 64).iter().map(|note| note.0).collect();
    assert_eq!(pitches, [60.0, 67.0, 60.0, 67.0]);
    let seeds: std::collections::HashSet<u32> = sounding(&song, 0, 16_000)
        .iter()
        .map(|(note, _)| note.seed)
        .collect();
    assert_eq!(seeds.len(), 6);
    let twice = score.clone().plus_notes(KEY, pattern(1, 4000));
    assert_eq!(played(&twice), song, "повторный номер — та же нота");
}

/// Что бы ни сделали с нотой под звуком, громкость нигде не прыгает, а через `glide` отсчётов слышно ровно то, что
/// слышно при игре новой партитуры с начала.
#[test]
fn an_edit_under_the_sound_flows_into_the_new_score() {
    const AT: i64 = 5000;
    const GLIDE: u32 = 240;
    let own = || note(1, 1000, 20_000, 60.0);
    let other = note(9, 4000, 30_000, 48.0);
    let before = played(&score(vec![own(), other.clone()]));
    let edits: Vec<(&str, Vec<Note>)> = vec![
        ("ничего", vec![own()]),
        ("удалили", vec![]),
        ("выше", vec![note(1, 1000, 20_000, 62.5)]),
        ("длиннее", vec![note(1, 1000, 40_000, 60.0)]),
        ("короче, но ещё звучит", vec![note(1, 1000, 6000, 60.0)]),
        ("короче, уже отпустили", vec![note(1, 1000, 4000, 60.0)]),
        ("сдвинули назад", vec![note(1, 500, 20_000, 60.0)]),
        ("сдвинули вперёд", vec![note(1, 9000, 20_000, 60.0)]),
        ("громче", vec![own().with_strength(2.0)]),
        ("в сторону", vec![own().with(id("pan"), 70.0)]),
        ("ещё одна посреди", vec![own(), note(2, 3000, 20_000, 64.0)]),
    ];
    for (about, notes) in edits {
        let mut notes = notes;
        notes.push(other.clone());
        let fresh = played(&score(notes));
        let live = fresh.after(&before, AT, GLIDE, 0);
        for frame in [900, 3000, AT - 1] {
            assert_eq!(
                heard(&live, frame, 64),
                heard(&before, frame, 64),
                "{about}: до правки"
            );
        }
        for frame in [AT + 240, 9000, 19_999, 25_000, 41_000] {
            assert_eq!(
                heard(&live, frame, 64),
                heard(&fresh, frame, 64),
                "{about}: после правки"
            );
        }
        let mut last = loudness(&live, AT - 1);
        for frame in AT..AT + 300 {
            let now = loudness(&live, frame);
            assert!(
                (now - last).abs() < 2.1 / GLIDE as f32,
                "{about}: скачок на {frame}"
            );
            last = now;
        }
    }
}

/// Нота, которую правка не задела, не переигрывается: у неё одна версия, и та без краёв.
#[test]
fn an_untouched_note_does_not_notice_an_edit() {
    let own = || note(1, 1000, 20_000, 60.0);
    let before = played(&score(vec![own()]));
    let fresh = played(&score(vec![own(), note(2, 8000, 9000, 64.0)]));
    let live = fresh.after(&before, 5000, 240, 0);
    let notes = sounding(&live, 5000, 64);
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].0.enters, notes[0].0.leaves), Default::default());
}

/// Ручку тянут: правка следует за правкой раньше, чем стихла прошлая, и дважды на одном и том же отсчёте. Громкость
/// остаётся ровной, а места в таблице — не больше объявленного.
#[test]
fn a_hail_of_edits_stays_smooth() {
    let version = |number: i64| {
        let own = note(1, 1000, 200_000, 60.0).with(id("pan"), number as f32 / 10.0);
        played(&score(vec![own]))
    };
    let mut live = version(0);
    let mut last = loudness(&live, 4999);
    for at in (5000..15_000).step_by(100) {
        for number in [at / 100, at / 100 + 1000] {
            live = version(number).after(&live, at, 480, at - 1000);
        }
        for frame in at..at + 100 {
            let now = loudness(&live, frame);
            assert!((now - last).abs() < 0.02, "{frame}: {last} -> {now}");
            last = now;
        }
        assert!(sounding(&live, at, 100).len() <= notes_at_once(4) as usize);
    }
    assert!((loudness(&live, 15_400) - 1.0).abs() < 1e-6);
}

/// Нота с испорченным числом и нота выше слышимого не звучат вовсе, а соседним не мешают.
#[test]
fn unplayable_notes_are_left_out() {
    let notes = vec![
        note(1, 0, 100, f32::NAN),
        note(2, 0, 100, 60.0).with_strength(f32::INFINITY),
        note(3, 0, 100, 140.0),
        note(4, 0, 100, f32::INFINITY),
        note(5, 50, 20, 60.0),
        note(6, 0, 100, f32::NEG_INFINITY),
    ];
    let score = played(&score(notes));
    let notes = sounding(&score, 0, 64);
    assert_eq!(notes.len(), 1);
    let note = notes[0].0;
    assert_eq!((note.offset, note.let_go, note.until), (50, 50, 50 + 6000));
}

#[test]
fn notes_go_only_to_nodes_that_play_them() {
    let gain = crate::library::built_in_node(id("sine")).unwrap().clone();
    let graph = Graph {
        nodes: vec![(KEY, gain)],
        links: vec![],
        exit: KEY,
    };
    let refusal = score(vec![note(1, 0, 1, 60.0)]).check(&graph);
    assert_eq!(refusal, Err(ScoreError::NoNotes(KEY)));
}

/// Эхо в восьмую с точкой держит её на каждом участке темпа.
#[test]
fn a_knob_in_beats_follows_the_tempo() {
    use crate::tempo::{Meter, Tempo, TempoMap};
    let tempo = |bpm| Tempo::from_bpm(bpm).unwrap();
    let map = TempoMap::steady(tempo(120.0), Meter::COMMON);
    let map = map.with_tempo(Beat::new(4, 0, 1), tempo(60.0)).unwrap();
    let score = Score::default().with_beats(KEY, id("release"), Beat::new(0, 3, 4), &map);
    let points = &score.automation[0].points;
    let points: Vec<_> = points
        .iter()
        .map(|point| (rate().frame_at(point.at), point.value))
        .collect();
    assert_eq!(points, [(0, 0.375), (96_000, 0.75)]);
}
