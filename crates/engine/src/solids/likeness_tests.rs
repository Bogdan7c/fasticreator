//! Облик настоящих картинок и букв: та же картинка узнаётся, а другая под тем же именем — нет.
#![allow(clippy::unwrap_used)]
use super::{
    super::{
        picture_tests::rope,
        shelf::key_of,
        stage::stage_of,
        tests::{Stage, choice, range, seconds},
    },
    BETWEEN_CARDS, Shapes,
};
use crate::{
    model::{
        ids::ClipId,
        knowledge::Knowledge,
        mask::{ClueSide, MaskObject, MaskOwner, MaskTemplate, ObjectClue, ObjectEdge},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        physics::{Physics, PhysicsKnob as Knob, PhysicsRole},
        project::{ClipSpec, EditOutcome, MaskEdit, MediaPlace, NewTrackPlace, Speed},
        time::Time,
    },
    plan::PlaybackPlan,
    test_support::DirectEdits as _,
};
use media_engine::test_support::media;
use physics::Profile;
use std::path::Path;

/// Картинки двести на двести с мягким краем. Прозрачность — формула FFmpeg.
const PICTURES: [(&str, &str); 8] = [
    ("disc", "255*clip((92-hypot(X-100,Y-100))/3+0.5,0,1)"),
    (
        "smaller-disc",
        "255*clip((89-hypot(X-100,Y-100))/3+0.5,0,1)",
    ),
    (
        "ring",
        "255*clip((92-hypot(X-100,Y-100))/3+0.5,0,1)*clip((hypot(X-100,Y-100)-14)/3+0.5,0,1)",
    ),
    (
        "bitten-disc",
        "255*clip((92-hypot(X-100,Y-100))/3+0.5,0,1)*clip((hypot(X-190,Y-100)-22)/3+0.5,0,1)",
    ),
    (
        "square",
        "255*clip((90-max(abs(X-100),abs(Y-100)))/3+0.5,0,1)",
    ),
    (
        "shifted-square",
        "255*clip((90-max(abs(X-103),abs(Y-100)))/3+0.5,0,1)",
    ),
    ("diamond", "255*clip((95-abs(X-100)-abs(Y-100))/4+0.5,0,1)"),
    ("wave", "255*clip((40+30*sin(X/14)-abs(Y-100))/5+0.5,0,1)"),
];

fn picture(stage: &mut Stage, name: &str, alpha: &str) -> ClipId {
    let file = media(
        &format!("likeness-{name}.png"),
        &format!(
            "-f lavfi -i color=white:s=200x200,format=rgba,geq=r=200:g=40:b=40:a='{alpha}' -frames:v 1"
        ),
    );
    let streams = MediaStreams::only(MediaKind::Video);
    let source = MediaSourceSpec::new(name, streams, seconds(60.0));
    let source = source.with_path(file.to_str().unwrap()).into_still_image();
    let source = stage.project.add_source(source).unwrap();
    let clip = ClipSpec::media(name, source, range(0.0, 1.0), Time::ZERO, Speed::NORMAL);
    let clip = clip.with_physics(Physics::new(PhysicsRole::Solid));
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    stage.project.insert_media(clip, place).unwrap().main.clip
}

/// Облик всего, что падает на этой сцене.
fn shapes(stage: &Stage) -> Shapes {
    shapes_of(&stage.plan())
}

/// Облик всего, что падает в этом монтаже.
pub(in super::super) fn shapes_of(plan: &PlaybackPlan) -> Shapes {
    let bodies = plan.bodies().unwrap();
    let course = stage_of(&bodies).unwrap().course().clone();
    loop {
        if let Some(layout) = course.progress().layout() {
            return layout.shapes.clone();
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn shape_of(alpha: (&str, &str)) -> Shapes {
    let mut stage = Stage::new();
    picture(&mut stage, alpha.0, alpha.1);
    shapes(&stage)
}

/// Картинки одного размера с разной прозрачностью — разные предметы, даже если посчитаны на разных видеокартах, а та же картинка — тот же.
#[test]
fn only_the_same_picture_is_the_same_body() {
    let all = PICTURES.map(shape_of);
    for (at, one) in all.iter().enumerate() {
        assert!(one.are_like(&shape_of(PICTURES[at])));
        for (other_at, other) in all.iter().enumerate().skip(at + 1) {
            let elsewhere = Shapes {
                card: other.card + 1,
                ..other.clone()
            };
            let names = (PICTURES[at].0, PICTURES[other_at].0);
            let distance = one.distance(other);
            eprintln!("{names:?}: {distance:.4}");
            assert!(!one.are_like(&elsewhere), "{names:?}: {distance}");
        }
    }
}

/// Облик одних и тех же предметов на двух видеокартах. Первый запуск его записывает, второй, на другой карте, печатает, насколько они разошлись:
///
/// `FASTICREATOR_PROFILES=<файл> cargo test -p engine the_same_picture_on_two_cards -- --ignored --nocapture`
///
/// Из наибольшего расхождения взят [`BETWEEN_CARDS`].
#[test]
#[ignore = "замер: нужны две видеокарты"]
fn the_same_picture_on_two_cards() {
    let mut found: Vec<(String, Vec<Profile>)> = Vec::new();
    for (name, alpha) in PICTURES {
        for scale in [100.0, 37.0, 9.0] {
            let mut stage = Stage::new();
            let clip = picture(&mut stage, name, alpha);
            stage.restyle(clip, |style| {
                style.scale = scale;
                style.rotation = 17.0;
            });
            found.push((format!("{name} {scale}%"), shapes(&stage).profiles));
        }
    }
    for (role, text) in [("solid", "Rg&@S8"), ("soft", "Boo"), ("cloth", "FLAG")] {
        let mut stage = Stage::new();
        let title = stage.title(text, [0.0, 0.0]);
        stage.set(title, Knob::Acts, choice(role));
        found.push((format!("{role} {text}"), shapes(&stage).profiles));
    }
    let mut stage = Stage::new();
    rope(&mut stage, [-200.0, -200.0], [100.0, -100.0]);
    found.push(("rope".to_owned(), shapes(&stage).profiles));

    let path = std::env::var("FASTICREATOR_PROFILES").unwrap();
    let bits = |own: &Profile| {
        own.numbers()
            .map(|number| number.to_bits().to_string())
            .join(" ")
    };
    if !Path::new(&path).exists() {
        let lines = found.iter().flat_map(|(_, own)| own.iter().map(bits));
        std::fs::write(&path, lines.collect::<Vec<_>>().join("\n")).unwrap();
        println!("записано: {} предметов", found.len());
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap();
    let mut lines = text.lines().map(|line| {
        let mut numbers = [0.0; Profile::LENGTH];
        let words = line
            .split(' ')
            .map(|word| f32::from_bits(word.parse().unwrap()));
        numbers
            .iter_mut()
            .zip(words)
            .for_each(|(to, from)| *to = from);
        Profile::from_numbers(numbers)
    });
    let mut farthest = 0.0_f32;
    for (name, own) in &found {
        let far = own.iter().map(|own| own.distance(&lines.next().unwrap()));
        let far = far.fold(0.0, f32::max);
        println!("{name}: {far:.6}");
        farthest = farthest.max(far);
    }
    println!("дальше всего разошлось {farthest:.6}, допуск {BETWEEN_CARDS}");
    assert!(farthest < BETWEEN_CARDS);
}

/// Картинку подменили похожей, и силуэты сошлись бы, а расчёт всё равно назван иначе. Вернули прежнюю — подходит прежний. Пока файл тот, каким его увидели впервые, имя расчёта не меняется:
/// закреплённое до того, как содержимое стали запоминать, остаётся годным.
#[test]
fn a_replaced_picture_gives_the_physics_another_name() {
    let mut stage = Stage::new();
    let (name, alpha) = PICTURES[0];
    let clip = picture(&mut stage, name, alpha);
    let source = stage.project.clip(clip).unwrap().media_source().unwrap();
    let film = |number: u64| format!("{number}-{number:032x}").parse().unwrap();
    let key = |stage: &Stage| {
        let world = PlaybackPlan::world_of(&stage.project, &Knowledge::default());
        key_of(&world.unwrap())
    };
    let unknown = key(&stage);
    stage.project.sees_content(source, film(1));
    assert_eq!(key(&stage), unknown);
    stage.project.sees_content(source, film(2));
    assert_ne!(key(&stage), unknown);
    stage.project.sees_content(source, film(1));
    assert_eq!(key(&stage), unknown);
}

/// Человек сказал, что предмет вырезан верно и на новом видео. Картинка от этого прежняя, и посчитанное по ней годится.
#[test]
fn a_mask_that_looks_right_keeps_the_name_of_the_physics() {
    let mut stage = Stage::new();
    let (name, alpha) = PICTURES[0];
    let clip = picture(&mut stage, name, alpha);
    let source = stage.project.clip(clip).unwrap().media_source().unwrap();
    let film = |number: u64| format!("{number}-{number:032x}").parse().unwrap();
    let key = |stage: &Stage| {
        let world = PlaybackPlan::world_of(&stage.project, &Knowledge::default());
        key_of(&world.unwrap())
    };
    stage.project.sees_content(source, film(1));
    let shown = MaskObject {
        shown_at: Time::ZERO,
        frame: None,
        clues: vec![ObjectClue {
            at: [0.5, 0.5],
            side: ClueSide::Object,
        }],
        reading: None,
        edge: ObjectEdge::Soft,
        fixes: Vec::new(),
    };
    let cut_out = MaskEdit::Add {
        owner: MaskOwner::Clip,
        template: MaskTemplate::cut_out(shown),
    };
    stage.project.edit_clip_mask(clip, cut_out).unwrap();
    let mask = stage.project.clip(clip).unwrap().masks().masks()[0].id();
    stage.project.sees_content(source, film(2));
    let before = key(&stage);
    let looks_right = MaskEdit::LooksRight { mask };
    let said = stage.project.edit_clip_mask(clip, looks_right).unwrap();
    assert_eq!(said, EditOutcome::Changed);
    assert_eq!(key(&stage), before);
}
