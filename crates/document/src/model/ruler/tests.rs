//! Числа замеров букв, фигур и копий, снятые до переезда замера из движка. По ним клипы стоят друг за другом, плашки
//! облегают текст, а рамки держат рукой, поэтому разойтись им нельзя ни на точку.
//!
//! Титры набраны встроенным шрифтом: от шрифтов компьютера числа не зависят.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    clip_style::{ClipStyle, CropInsets},
    copies::{Copies, CopiesKnob},
    ids::ClipId,
    keyframe::KeyframeParameter,
    lead::{KnobAddress, Lead},
    mask::MaskVector,
    motion::{CopiesMove, Cycle, CycleKind, Edge, MotionKind, MotionPlace, MovePreset, Subject},
    pivot::PivotSpot,
    project::{Clip, ClipSpec, LaidArea, LinkPolicy, MotionEdit, Project, TrackKind},
    settings::FrameSize,
    shape::{Shape, ShapeEdit, ShapeKind, ShapeKnob},
    text::{FontChange, Overflow, TextAlignment, TextEdit, TextParameter},
    time::{Time, TimeRange},
};
use effect_catalog::KnobValues;
use property::{Id, KnobValue};
use std::fmt::Write;

const KNOWN: &str = include_str!("measures.txt");

/// На сколько числа вправе разойтись. Там, где их сняли, — ни на сколько, а у чужой системы другие синусы и корни.
const APART: f32 = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    0.0
} else {
    0.01
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Замеры строками: имя и числа, записанные так, чтобы прочитаться обратно до последнего знака.
#[derive(Default)]
struct Sheet(String);

impl Sheet {
    fn note(&mut self, name: &str, numbers: &[f32]) {
        write!(self.0, "{name}:").unwrap();
        for number in numbers {
            write!(self.0, " {number:?}").unwrap();
        }
        self.0.push('\n');
    }

    fn area(&mut self, name: &str, area: Option<LaidArea>) {
        let numbers = area.map(|LaidArea { center, size }| [center.x, center.y, size.x, size.y]);
        self.note(name, numbers.as_ref().map_or(&[], |numbers| numbers));
    }

    /// Одинаковые соседи — одной строкой: у нетронутого клипа почти все рамки совпадают.
    fn areas(&mut self, name: &str, measured: &[(&str, Option<LaidArea>)]) {
        for same in measured.chunk_by(|(_, one), (_, other)| one == other) {
            let names: Vec<&str> = same.iter().map(|(name, _)| *name).collect();
            self.area(&format!("{name}, {}", names.join(" = ")), same[0].1);
        }
    }

    /// Точек бывают тысячи: их число, рамка вокруг и середина всех.
    fn points(&mut self, name: &str, points: Vec<MaskVector>) {
        let count = points.len() as f32;
        let sum = points
            .iter()
            .fold(MaskVector::ZERO, |sum, point| sum.plus(*point));
        self.note(
            &format!("{name}, count and middle"),
            &[count, sum.x / count, sum.y / count],
        );
        self.area(&format!("{name}, around"), LaidArea::around(points));
    }
}

/// Всё, что о клипе спрашивают команды, рамки и курсоры.
fn measure(sheet: &mut Sheet, name: &str, project: &Project, clip: ClipId, at: Time) {
    let own = project.clip(clip).unwrap();
    let sights = project.sights_of(clip, &Knowledge::default());
    let measured = [
        ("drawn", drawn_area(own, at, &sights)),
        (
            "untouched",
            untouched_area(project, own, at, &Knowledge::default()),
        ),
        (
            "visible",
            visible_area(project, own, at, &Knowledge::default()),
        ),
        (
            "one copy",
            one_copy_area(project, own, at, &Knowledge::default()),
        ),
        (
            "resting",
            resting_area(project, own, at, &Knowledge::default()),
        ),
        (
            "on frame",
            area_on_frame(project, &[clip], at, &Knowledge::default()),
        ),
        (
            "inside",
            content_on_frame(project, own, at, &Knowledge::default()),
        ),
        ("text", text_area(own, at, &sights)),
    ];
    sheet.areas(name, &measured);
    sheet.points(
        &format!("{name}, points"),
        drawn_points(project, own, at, &Knowledge::default()),
    );
    if let Some(heart) = heart_of_wall(project, own, at, &Knowledge::default()) {
        sheet.note(&format!("{name}, heart"), &[heart.x, heart.y]);
    }
}

fn titles(sheet: &mut Sheet) {
    use TextEdit::{Align, Count, Hold, PartFont, PartSize, Values};
    const LONG: &str = "Съешь ещё этих мягких французских булок, да выпей же чаю";
    let room = |longest: f32| Values(vec![(TextParameter::Longest, longest)]);
    let shrink = |longest: f32, smallest: f32| {
        let values = vec![
            (TextParameter::Longest, longest),
            (TextParameter::Smallest, smallest),
        ];
        vec![TextEdit::Overflow(Overflow::Shrink), Values(values)]
    };
    let spaced = Values(vec![
        (TextParameter::LetterSpacing, 12.0),
        (TextParameter::LineSpacing, 150.0),
        (TextParameter::Size, 71.0),
    ]);
    let parts = vec![
        PartSize {
            range: 0..4,
            percent: 180.0,
        },
        PartFont {
            range: 5..9,
            change: FontChange::Weight(700),
        },
    ];
    let cases: Vec<(&str, &str, Vec<TextEdit>)> = vec![
        ("plain", "Anna", vec![]),
        ("tails", "Aggypq\nниже", vec![]),
        ("empty", " ", vec![]),
        ("long", LONG, vec![]),
        ("left", LONG, vec![Align(TextAlignment::Left), room(55.0)]),
        ("right", LONG, vec![Align(TextAlignment::Right), room(55.0)]),
        ("held", LONG, vec![Hold(Some(PivotSpot::LEFT)), room(37.0)]),
        ("spaced", LONG, vec![spaced]),
        ("shrunk", LONG, shrink(40.0, 30.0)),
        ("shrunk to the limit", LONG, shrink(20.0, 80.0)),
        ("free", LONG, vec![TextEdit::Overflow(Overflow::Free)]),
        ("parts", "Anna Lane works", parts),
        ("counted", "1 250 000 $", vec![Count(Some(0.0))]),
    ];
    let frames = [(1920, 1080), (1080, 1920)].map(|(x, y)| FrameSize::new(x, y).unwrap());
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    for (name, text, edits) in cases {
        for is_subtitle in [false, true] {
            let mut project = Project::new(Default::default());
            let track = project.add_track(TrackKind::Text, "T");
            let spec = if is_subtitle {
                ClipSpec::subtitle(text, text, range)
            } else {
                ClipSpec::text(text, text, range)
            };
            let clip = project.add_clip(track, spec).unwrap();
            for edit in &edits {
                project
                    .edit_clip_text(clip, edit.clone(), &Knowledge::default())
                    .unwrap();
            }
            turn(&mut project, clip);
            let kind = if is_subtitle { "subtitle" } else { "title" };
            let name = format!("{kind} {name}");
            measure(sheet, &name, &project, clip, seconds(1.0));
            let own = project.clip(clip).unwrap();
            let has_parts = !own
                .text_presentation()
                .unwrap()
                .parts()
                .as_slice()
                .is_empty();
            // Отрезки со своим видом меряют на их собственных словах.
            let words = if has_parts { text } else { LONG };
            for frame in frames {
                let shift =
                    letters_shift(own, seconds(1.0), frame, TextEdit::Write("Anna Lee".into()));
                let numbers = [
                    widest_word(own, seconds(1.0), frame).unwrap_or(-1.0),
                    words_width(own, frame).unwrap_or(-1.0),
                    squeeze_of(words, own, frame),
                    shift.x,
                    shift.y,
                ];
                sheet.note(&format!("{name}, words in {}", frame.width()), &numbers);
            }
        }
    }
}

/// Клип сдвинут, повёрнут и растянут по-разному: место на экране зависит и от этого.
fn turn(project: &mut Project, clip: ClipId) {
    let mut style = project.clip(clip).unwrap().style().clone();
    style.put_middle(MaskVector::new(-130.0, 85.0));
    style.set_scale_axes(80.0, 125.0);
    style.rotation = 24.0;
    project
        .set_clip_style(clip, style, &Knowledge::default())
        .unwrap();
}

fn put(project: &mut Project, shape: Shape) -> ClipId {
    let track = project.add_track(TrackKind::Text, "S");
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    project
        .add_clip(track, ClipSpec::shape(shape, range))
        .unwrap()
}

fn outlined(kind: ShapeKind, side: &str) -> Shape {
    let mut shape = Shape::new(kind);
    let mut values = vec![
        (ShapeKnob::Outline.id(), KnobValue::Flag(true)),
        (ShapeKnob::OutlineWidth.id(), KnobValue::Number(17.0)),
    ];
    if !matches!(kind, ShapeKind::Line | ShapeKind::Arrow | ShapeKind::Path) {
        values.push((
            ShapeKnob::OutlineSide.id(),
            KnobValue::Choice(Id::new(side).unwrap()),
        ));
    } else {
        values.push((ShapeKnob::Bend.id(), KnobValue::Vector2([40.0, -130.0])));
    }
    shape.edit(ShapeEdit::Values(values.into_iter().collect()));
    shape
}

fn shapes(sheet: &mut Sheet) {
    let kinds = ShapeKind::ALL.into_iter();
    // Путь пера без точек — пустое место, мерить в нём нечего.
    for kind in kinds.filter(|kind| *kind != ShapeKind::Path) {
        for side in ["middle", "outside"] {
            let mut project = Project::new(Default::default());
            let clip = put(&mut project, outlined(kind, side));
            turn(&mut project, clip);
            let name = format!("{} {side}", kind.label());
            measure(sheet, &name, &project, clip, seconds(1.0));
        }
        let mut project = Project::new(Default::default());
        let clip = put(&mut project, Shape::new(kind));
        let mut style = project.clip(clip).unwrap().style().clone();
        style.set_crop(CropInsets::new(0.45, 0.1, 0.44, 0.2));
        project
            .set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
        measure(
            sheet,
            &format!("{} cropped", kind.label()),
            &project,
            clip,
            seconds(1.0),
        );
    }
}

/// Плашка по размеру двух титров, группа вокруг них и свёрнутая графика.
fn plates(sheet: &mut Sheet) {
    for kind in [ShapeKind::Rectangle, ShapeKind::Ellipse, ShapeKind::Callout] {
        let mut project = Project::new(Default::default());
        let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
        let mut lines = Vec::new();
        for (text, y) in [("Anna Aggypq", -60.0), ("Ведущий инженер", 75.0)] {
            let track = project.add_track(TrackKind::Text, "T");
            let mut style = ClipStyle::default();
            style.put_middle(MaskVector::new(-300.0, y));
            let spec = ClipSpec::text(text, text, range).with_style(style);
            lines.push(project.add_clip(track, spec).unwrap());
        }
        let plate = put(&mut project, outlined(kind, "outside"));
        let at = seconds(1.0);
        let frames =
            frames_when_wrapped(&project, plate, &lines, at, &Knowledge::default()).unwrap();
        sheet.area(
            &format!("{} before text", kind.label()),
            Some(frames.before),
        );
        sheet.area(&format!("{} around text", kind.label()), Some(frames.after));
        project
            .wrap_titles(plate, &lines, frames, at, &Knowledge::default())
            .unwrap();
        let name = format!("{} plate", kind.label());
        measure(sheet, &name, &project, plate, at);
        sheet.area(
            &format!("{name}, frame"),
            shape_area(
                project.clip(plate).unwrap(),
                at,
                &project.sights_of(plate, &Knowledge::default()),
            ),
        );

        let all = [&[plate][..], &lines].concat();
        let middle = area_on_frame(&project, &all, at, &Knowledge::default())
            .unwrap()
            .center;
        let mut grouped = project.clone();
        let group = grouped
            .group_clips(&all, middle, at, &Knowledge::default())
            .unwrap();
        turn(&mut grouped, group);
        measure(sheet, &format!("{name} in a group"), &grouped, group, at);

        let folded = project
            .fold_into_compound(&all, LinkPolicy::PreserveLinks, &Knowledge::default())
            .unwrap();
        let graphic = folded.clips[0];
        turn(&mut project, graphic);
        measure(
            sheet,
            &format!("{name} in a graphic"),
            &project,
            graphic,
            at,
        );
    }
}

type Values = Vec<(CopiesKnob, KnobValue)>;

fn arranged(way: &str, others: Values) -> Values {
    let way = KnobValue::Choice(Id::new(way).unwrap());
    let mut values = vec![(CopiesKnob::Arrange, way)];
    values.extend(others);
    values
}

fn walls(sheet: &mut Sheet) {
    use CopiesKnob::{
        Along, Arc, Columns, Count, EachShift, EachSize, EachTurn, NextShift, NextSize, NextTurn,
        Radius, RandomShift, RandomSize, RandomTurn, Rows, Slide, Spacing, Start,
    };
    use KnobValue::{Flag, Number, Vector2};
    let restless: Values = vec![
        (EachShift, Vector2([13.0, -7.0])),
        (EachTurn, Number(33.0)),
        (EachSize, Number(64.0)),
        (NextShift, Vector2([2.5, 1.25])),
        (NextTurn, Number(7.0)),
        (NextSize, Number(97.0)),
        (RandomShift, Vector2([40.0, 25.0])),
        (RandomTurn, Number(50.0)),
        (RandomSize, Number(30.0)),
    ];
    let grid = arranged(
        "grid",
        vec![
            (Columns, Number(7.0)),
            (Rows, Number(5.0)),
            (Spacing, Vector2([143.0, 91.5])),
        ],
    );
    let arc = arranged(
        "circle",
        vec![
            (Count, Number(9.0)),
            (Radius, Number(260.0)),
            (Arc, Number(200.0)),
            (Start, Number(-35.0)),
        ],
    );
    let ring = arranged("circle", vec![(Count, Number(12.0)), (Along, Flag(false))]);
    let path = arranged("path", vec![(Count, Number(11.0)), (Slide, Number(37.5))]);
    let fill = arranged("fill", vec![(Spacing, Vector2([47.0, -38.0]))]);
    let restless = |values: &Values| [values.clone(), restless.clone()].concat();
    let cases = [
        ("grid", grid.clone(), None),
        ("restless grid", restless(&grid), None),
        ("arc", arc.clone(), None),
        ("restless arc", restless(&arc), None),
        ("ring", ring, None),
        ("nobody to follow", path.clone(), None),
        ("along a star", path.clone(), Some(ShapeKind::Star)),
        (
            "restless along an ellipse",
            restless(&path),
            Some(ShapeKind::Ellipse),
        ),
        ("along a line", path, Some(ShapeKind::Arrow)),
        ("inside a star", fill.clone(), Some(ShapeKind::Star)),
        (
            "restless inside an ellipse",
            restless(&fill),
            Some(ShapeKind::Ellipse),
        ),
    ];
    for (name, values, guide) in cases {
        for sign in [false, true] {
            let mut project = Project::new(Default::default());
            let guide = guide.map(|kind| put(&mut project, outlined(kind, "outside")));
            if let Some(guide) = guide {
                turn(&mut project, guide);
            }
            let clip = if sign {
                let track = project.add_track(TrackKind::Text, "T");
                let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
                let spec = ClipSpec::text("Anna", "Anna", range);
                project.add_clip(track, spec).unwrap()
            } else {
                put(&mut project, outlined(ShapeKind::Star, "middle"))
            };
            turn(&mut project, clip);
            project
                .set_clip_copies(clip, Some(Copies::default()))
                .unwrap();
            let values = values.iter().cloned();
            let values: KnobValues = values.map(|(knob, value)| (knob.id(), value)).collect();
            project
                .set_copies_values(clip, &values, &Knowledge::default())
                .unwrap();
            if let Some(guide) = guide {
                project
                    .set_copies_guide(clip, guide, &Knowledge::default())
                    .unwrap();
            }
            let kind = if sign { "titles" } else { "stars" };
            let name = format!("{kind} {name}");
            measure(sheet, &name, &project, clip, seconds(1.0));

            by_formula(&mut project, clip);
            let formula = format!("{name} by formula");
            measure(sheet, &formula, &project, clip, seconds(1.0));

            in_waves(&mut project, clip);
            for at in [0.1, 1.7] {
                let name = format!("{name} in waves at {at}");
                measure(sheet, &name, &project, clip, seconds(at));
            }
        }
    }
}

/// Размер и поворот каждой копии — от её номера.
fn by_formula(project: &mut Project, clip: ClipId) {
    for (knob, text) in [
        (CopiesKnob::EachSize, "40 + index * 9"),
        (CopiesKnob::EachTurn, "sin(time + index) * 60"),
        (CopiesKnob::EachShift, "vec2(index * 3, count - index)"),
    ] {
        let knob = KeyframeParameter::Copies(knob.id());
        let usual = project.usual_formula(KnobAddress { clip, knob }).unwrap();
        let lead = Lead::by_formula(usual.rewritten(text.to_owned(), Vec::new()));
        project.lead_clip_knob(clip, knob, Some(lead)).unwrap();
    }
    project.tie_together(&Knowledge::default());
}

/// Появление, повторяющееся движение и уход, каждое идёт по копиям одно за другим.
fn in_waves(project: &mut Project, clip: ClipId) {
    let subject = project
        .clip(clip)
        .and_then(Clip::motion_subject)
        .unwrap_or(Subject::Drawing);
    let kinds = [
        MotionKind::Move {
            edge: Edge::In,
            movement: MovePreset::Slide.movement(subject),
        },
        MotionKind::Cycle(Cycle::new(CycleKind::Pulse, subject)),
        MotionKind::Cycle(Cycle::new(CycleKind::Swing, subject)),
    ];
    for mut kind in kinds {
        kind.go_by_copies(CopiesMove::InTurn);
        assert_ne!(kind.place(), MotionPlace::Out);
        project
            .edit_clip_motion(clip, MotionEdit::Add(kind), &Knowledge::default())
            .unwrap();
    }
}

fn numbers(line: &str) -> (&str, Vec<f32>) {
    let (name, numbers) = line.rsplit_once(':').unwrap();
    let numbers = numbers.split_whitespace();
    (name, numbers.map(|own| own.parse().unwrap()).collect())
}

/// Всё, что меряют сейчас.
fn measured_now() -> String {
    let mut sheet = Sheet::default();
    titles(&mut sheet);
    shapes(&mut sheet);
    plates(&mut sheet);
    walls(&mut sheet);
    sheet.0
}

#[test]
fn letters_shapes_and_copies_are_measured_as_before() {
    let now = measured_now();
    assert_eq!(now.lines().count(), KNOWN.lines().count());
    for (now, known) in now.lines().zip(KNOWN.lines()) {
        let ((name, now), (known_name, known)) = (numbers(now), numbers(known));
        assert_eq!(name, known_name);
        let is_same = |(one, other): (&f32, &f32)| {
            one.to_bits() == other.to_bits() || APART > 0.0 && (one - other).abs() <= APART
        };
        let all = now.len() == known.len() && now.iter().zip(&known).all(is_same);
        assert!(all, "{name}: {now:?} вместо {known:?}");
    }
}

/// Слова из таблицы сначала примеряют, а потом ставят в титр, и ужиматься они обязаны одинаково. Часть титра набрана
/// крупнее, и граница её прежних байтов падает на середину русской буквы.
#[test]
fn words_are_tried_on_exactly_as_they_will_stand() {
    const NEW: &str = "Съешь ещё этих мягких французских булок";
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T");
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let spec = ClipSpec::text("Anna Lane", "Anna Lane", range);
    let clip = project.add_clip(track, spec).unwrap();
    for edit in [
        TextEdit::Overflow(Overflow::Shrink),
        TextEdit::Values(vec![
            (TextParameter::Longest, 30.0),
            (TextParameter::Smallest, 10.0),
        ]),
        TextEdit::PartSize {
            range: 5..9,
            percent: 180.0,
        },
    ] {
        project
            .edit_clip_text(clip, edit, &Knowledge::default())
            .unwrap();
    }
    let frame = project.settings().frame_size();
    let squeezed = |project: &Project| squeeze_of(NEW, project.clip(clip).unwrap(), frame);
    let tried = squeezed(&project);
    assert!(tried < 1.0, "{tried}");
    project
        .edit_clip_text(clip, TextEdit::Write(NEW.to_owned()), &Knowledge::default())
        .unwrap();
    assert_eq!(tried, squeezed(&project));
}

/// Числа, какими они вышли сейчас: сравнить с прежними, когда правило замера меняют нарочно.
#[test]
#[ignore = "пишет файл"]
fn write_measures() {
    let file = std::env::var("FASTICREATOR_MEASURES").expect("куда писать");
    std::fs::write(file, measured_now()).unwrap();
}
