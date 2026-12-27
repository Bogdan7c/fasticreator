//! Частицы от документа до готового кадра.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    ids::ClipId,
    keyframe::KeyframeParameter,
    mask::MaskVector,
    project::ClipEdge,
    shape::{Shape, ShapeKind},
    simulation::{ForceNumber, ForcePush, ParticleKnob, ParticlePreset},
};
use crate::test_support::DirectEdits;
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{Pixels, gpu, read_pixels},
};
use property::{Id, KnobValue};

const FRAME: PixelSize = PixelSize {
    width: 640,
    height: 360,
};

pub(super) fn shoot(montage: &Montage, at: f64) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let at = to_media_time(seconds(at));
    let frame = renderer.render(&montage.build(), at, FRAME).unwrap();
    assert_eq!(frame.issues, []);
    read_pixels(&frame)
}

/// Разница кадров в среднем на точку, в долях одной ступени яркости. Разрез делит плавный ход ключей надвое, и
/// ветер после него отличается в последнем знаке.
pub(super) fn difference(one: &Pixels, other: &Pixels) -> f64 {
    let (one, other) = (one.tight(), other.tight());
    let pairs = one.iter().zip(&other);
    let whole: u64 = pairs.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    whole as f64 / one.len() as f64
}

#[track_caller]
pub(super) fn assert_same(one: &Pixels, other: &Pixels, what: &str) {
    let difference = difference(one, other);
    assert!(difference < 0.02, "{what}: {difference}");
}

/// Без смаза: замедленный снег снимают тем же затвором, и он смазан слабее.
pub(super) fn sharp() -> Montage {
    let mut montage = montage();
    let blur = montage.project.settings().motion_blur();
    let blur = crate::model::motion_blur::MotionBlur {
        enabled: false,
        ..blur
    };
    let settings = montage.project.settings().with_motion_blur(blur);
    montage.project.set_settings(settings);
    montage
}

/// Ставит частицы набора на свою дорожку.
pub(super) fn pour(montage: &mut Montage, name: &str, at: TimeRange) -> ClipId {
    let frame = montage.project.settings().frame_size();
    let preset = ParticlePreset::find(Id::new(name).unwrap()).unwrap();
    let track = montage.project.add_track(TrackKind::Text, name);
    let spec = ClipSpec::simulation(preset.name(), preset.simulation(frame), at);
    montage.project.add_clip(track, spec).unwrap()
}

fn copy_of(montage: &Montage) -> Montage {
    Montage {
        project: montage.project.clone(),
        ..*montage
    }
}

/// Сколько точек кадра светится.
fn lit(pixels: &Pixels) -> usize {
    pixels.tight().chunks(4).filter(|dot| dot[0] > 60).count()
}

pub(super) fn knob(montage: &mut Montage, clip: ClipId, knob: ParticleKnob, value: KnobValue) {
    let values = [(knob.id(), value)];
    let project = &mut montage.project;
    project.set_simulation_values(clip, &values.into()).unwrap();
}

/// Плитка обещает: бросил в кадр — уже идёт. Каждый набор виден, а те, что идут сами собой, видны с первого кадра.
#[test]
fn every_preset_is_seen_at_once() {
    for preset in ParticlePreset::all() {
        let mut montage = montage();
        pour(&mut montage, preset.id().as_str(), range(0.0, 6.0));
        let pixels = shoot(&montage, 1.0);
        assert!(lit(&pixels) > 20, "{}: {}", preset.name(), lit(&pixels));
        if preset.name() != "Confetti" {
            let first = shoot(&montage, 0.0);
            assert!(lit(&first) > 20, "{}: {}", preset.name(), lit(&first));
        }
    }
}

/// Разрез, обрезка и возврат края не меняют ни одного кадра, даже если ветер шёл по ключам.
#[test]
fn cutting_and_trimming_leave_the_snow_alone() {
    let mut montage = montage();
    let snow = pour(&mut montage, "snow", range(0.0, 8.0));
    let wind = KeyframeParameter::Simulation(ParticleKnob::Wind.id());
    for (at, speed) in [(1.0, 0.0), (2.5, 900.0), (5.0, 100.0)] {
        let project = &mut montage.project;
        project
            .set_clip_keyframe(snow, wind, seconds(at), speed)
            .unwrap();
    }
    let moments = [3.2, 4.0, 6.5];
    let whole = moments.map(|at| shoot(&montage, at));
    let right = montage.project.split_clip(snow, seconds(3.0)).unwrap();
    for (at, expected) in moments.iter().zip(&whole) {
        assert_same(&shoot(&montage, *at), expected, "разрез");
    }
    montage
        .project
        .trim_clip(right, ClipEdge::Start, seconds(3.8))
        .unwrap();
    for (at, expected) in moments.iter().zip(&whole).skip(1) {
        assert_same(&shoot(&montage, *at), expected, "обрезка");
    }
    montage
        .project
        .trim_clip(right, ClipEdge::Start, seconds(3.0))
        .unwrap();
    assert_same(&shoot(&montage, 6.5), &whole[2], "край вернули");
    // Проверка не пустая: другой ветер дал бы совсем другой кадр.
    assert!(difference(&whole[0], &whole[1]) > 1.0);
}

/// Влево клип тянется дальше своего начала: время расчёта там отрицательное, а снег идёт как шёл.
#[test]
fn a_clip_grows_to_the_left_of_its_beginning() {
    let mut montage = montage();
    let snow = pour(&mut montage, "snow", range(3.0, 8.0));
    let before = shoot(&montage, 4.0);
    montage
        .project
        .trim_clip(snow, ClipEdge::Start, seconds(0.0))
        .unwrap();
    assert!(shoot(&montage, 4.0) == before);
    assert!(
        lit(&shoot(&montage, 0.0)) > 20,
        "расчёт начался раньше клипа"
    );
}

/// Замедленный и развёрнутый снег — тот же снег: кадры берутся из тех же моментов расчёта.
#[test]
fn speed_and_reverse_show_the_same_moments() {
    let mut montage = sharp();
    let snow = pour(&mut montage, "snow", range(0.0, 4.0));
    let usual = [1.0, 2.0, 3.0].map(|at| shoot(&montage, at));

    let mut slow = copy_of(&montage);
    let half = Speed::from_multiplier(0.5).unwrap();
    slow.project.set_clip_speed(snow, half.into()).unwrap();
    for (at, expected) in [2.0, 4.0, 6.0].iter().zip(&usual) {
        assert_same(&shoot(&slow, *at), expected, "вдвое медленнее");
    }

    let mut back = copy_of(&montage);
    back.project
        .set_clips_reversed(&[snow], true, LinkPolicy::PreserveLinks)
        .unwrap();
    for (at, expected) in [3.0, 2.0, 1.0].iter().zip(&usual) {
        assert_same(&shoot(&back, *at), expected, "назад");
    }
}

/// Внутри графики, замедленной снаружи, частицы идут по её времени.
#[test]
fn a_folded_cloud_follows_the_speed_of_its_graphic() {
    let mut montage = sharp();
    let snow = pour(&mut montage, "snow", range(0.0, 4.0));
    let usual = shoot(&montage, 2.0);
    let folded = montage
        .project
        .fold_into_compound(&[snow], LinkPolicy::PreserveLinks)
        .unwrap()
        .clips[0];
    assert_same(&shoot(&montage, 2.0), &usual, "сложили");
    let half = Speed::from_multiplier(0.5).unwrap();
    montage.project.set_clip_speed(folded, half.into()).unwrap();
    assert_same(&shoot(&montage, 4.0), &usual, "замедлили");
}

/// Частицы летят с чужой фигуры, даже выключенной, а каждая может быть картинкой другого клипа.
#[test]
fn a_shape_is_a_source_and_a_picture() {
    let mut montage = montage();
    let star = {
        let track = montage.project.add_track(TrackKind::Text, "star");
        let frame = montage.project.settings().frame_size();
        let shape = Shape::fitting(ShapeKind::Star, frame);
        let spec = ClipSpec::shape(shape, range(0.0, 4.0));
        montage.project.add_clip(track, spec).unwrap()
    };
    let mut style = montage.project.clip(star).unwrap().style().clone();
    style.pos_x = -500.0;
    montage
        .project
        .set_clip_style(star, style, &Knowledge::default())
        .unwrap();
    let sparks = pour(&mut montage, "sparks", range(0.0, 4.0));
    let origin = KnobValue::Choice(Id::new("edge").unwrap());
    knob(&mut montage, sparks, ParticleKnob::Origin, origin);
    montage
        .project
        .set_clips_enabled(&[star], false, LinkPolicy::PreserveLinks)
        .unwrap();
    assert_eq!(lit(&shoot(&montage, 2.0)), 0, "источник не выбран");
    montage.project.set_particle_source(sparks, star).unwrap();
    // Искры остаются там, где родились.
    knob(&mut montage, sparks, ParticleKnob::Speed, 0.0.into());
    knob(&mut montage, sparks, ParticleKnob::Gravity, 0.0.into());
    let pixels = shoot(&montage, 2.0);
    let halves = pixels.tight();
    let bright = |left: bool| {
        let dots = halves.chunks(4).enumerate();
        dots.filter(|(at, dot)| (at % 640 < 320) == left && dot[0] > 60)
            .count()
    };
    assert!(
        bright(true) > 50 && bright(false) == 0,
        "звезда стоит слева"
    );

    // Картинка частицы берётся у включённого клипа, а сам он из кадра пропадает.
    montage
        .project
        .set_clips_enabled(&[star], true, LinkPolicy::PreserveLinks)
        .unwrap();
    let own = pour(&mut montage, "picture", range(0.0, 4.0));
    montage.project.set_particle_clip(own, star).unwrap();
    assert!(montage.project.particle_clips().contains(&star));
    assert!(lit(&shoot(&montage, 2.0)) > 300);
    assert!(montage.project.set_particle_clip(own, sparks).is_err());
    assert!(montage.project.set_particle_source(own, own).is_err());
}

/// Сила из документа доходит до картинки, а её ключи ведут частицы за собой.
#[test]
fn a_force_changes_the_picture() {
    let mut montage = montage();
    let snow = pour(&mut montage, "snow", range(0.0, 4.0));
    let calm = shoot(&montage, 2.0);
    let place = (MaskVector::new(0.0, 0.0), 400.0);
    montage
        .project
        .add_particle_force(snow, ForcePush::Vortex, place)
        .unwrap();
    let swirling = shoot(&montage, 2.0);
    assert!(calm != swirling);
    let first = ForceNumber::new(1).unwrap();
    montage.project.remove_particle_force(snow, first).unwrap();
    assert!(shoot(&montage, 2.0) == calm);
}

/// Клип двигает всё облако, а в сдвинутом снегу не видно края.
#[test]
fn the_cloud_moves_with_its_clip() {
    let mut montage = montage();
    let sparks = pour(&mut montage, "sparks", range(0.0, 4.0));
    let middle = |pixels: &Pixels| {
        let bright = pixels.tight();
        let dots = bright.chunks(4).enumerate();
        let across = dots.filter(|(_, dot)| dot[0] > 60).map(|(at, _)| at % 640);
        let across: Vec<usize> = across.collect();
        across.iter().sum::<usize>() as f64 / across.len().max(1) as f64
    };
    let before = middle(&shoot(&montage, 1.0));
    let project = &mut montage.project;
    let mut style = project.clip(sparks).unwrap().style().clone();
    style.pos_x = 300.0;
    project
        .set_clip_style(sparks, style, &Knowledge::default())
        .unwrap();
    let after = middle(&shoot(&montage, 1.0));
    // В кадре 1920 точек проекта на 640 точек картинки.
    assert!((after - before - 100.0).abs() < 12.0, "{before} {after}");
}

/// Сильный ветер не выдувает снег из кадра: унесённое с одной стороны возвращается с другой.
#[test]
fn a_strong_wind_leaves_no_corner_empty() {
    let mut montage = montage();
    let snow = pour(&mut montage, "snow", range(0.0, 6.0));
    knob(&mut montage, snow, ParticleKnob::Wind, 600.0.into());
    // Самый пустой из шестнадцати кусков кадра.
    let emptiest = |montage: &Montage| {
        let pixels = shoot(montage, 4.0).tight();
        let mut parts = [0; 16];
        for (at, dot) in pixels.chunks(4).enumerate() {
            let (x, y) = (at % 640, at / 640);
            parts[y / 90 * 4 + x / 160] += usize::from(dot[0] > 60);
        }
        parts.into_iter().min().unwrap()
    };
    let kept = emptiest(&montage);
    assert!(kept > 5, "{kept}");
    knob(
        &mut montage,
        snow,
        ParticleKnob::Wraps,
        KnobValue::Flag(false),
    );
    assert_eq!(emptiest(&montage), 0);
}

/// Сколько стоит кадр снега из тысячи и из миллиона снежинок. Процессорная часть не должна расти.
/// Запускать с `--release -- --ignored --nocapture`.
#[test]
#[ignore = "замер, а не проверка"]
fn a_crowd_costs() {
    let gpu = gpu();
    for alive in [1_000.0, 10_000.0, 100_000.0, 1_000_000.0] {
        let mut montage = montage();
        let snow = pour(&mut montage, "snow", range(0.0, 20.0));
        let life = 15.0;
        for (own, value) in [
            (ParticleKnob::Rate, alive / life),
            (ParticleKnob::OwnSize, 4.0),
        ] {
            knob(&mut montage, snow, own, value.into());
        }
        let timeline = montage.build();
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        let mut costs = Vec::new();
        for frame in 0..90 {
            let at = to_media_time(seconds(5.0 + f64::from(frame) / 60.0));
            let started = std::time::Instant::now();
            let shown = renderer.render(&timeline, at, timeline.canvas).unwrap();
            let prepared = started.elapsed();
            if let Some(submission) = shown.submission {
                let limit = std::time::Duration::from_secs(5);
                gpu.wait(submission, limit).unwrap();
            }
            costs.push((prepared, started.elapsed()));
        }
        let first = costs.remove(0);
        costs.sort();
        let middle = costs[costs.len() / 2];
        eprintln!("{alive}: первый кадр {first:?}, обычный: процессор и всё вместе {middle:?}");
    }
}

#[path = "particles_meeting_tests.rs"]
mod meeting;
