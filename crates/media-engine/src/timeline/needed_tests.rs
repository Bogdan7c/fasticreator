#![allow(clippy::unwrap_used)]
//! Ради короткого файла сверяют и досчитывают только то, что в нём нарисуют, но не меньше.
use super::*;
use crate::{
    render::meeting::{montage_of, rain},
    test_support::*,
    timeline::*,
};
use neural::follow::Hint;
use std::sync::Arc;

const RATE: FrameRate = FrameRate {
    numerator: 30,
    denominator: 1,
};
/// Запас по краям: четыре кадра. Последний кадр отрезка начинается на кадр раньше его конца.
const SPARE: f64 = 4.0 / 30.0;
const FRAME: f64 = 1.0 / 30.0;

fn object(name: &str) -> Mask {
    let cutout = Cutout {
        source: name.into(),
        profile: None,
        at: MediaTime::ZERO,
        start: Start::Hint(Hint::point([0.5, 0.5])),
        follower: "трекер".into(),
        edge: None,
        shelf: CutoutShelf::new("/cutouts".into()),
    };
    Mask {
        shape: MaskShape::Object(ObjectMask {
            takes: Takes::new(vec![Arc::new(cutout)]).unwrap(),
            crispness: 0.0,
            quiet: 0.0,
            clean: 0.0,
        }),
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Clip,
        center: [0.0; 2],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    }
}

/// Клип с вырезанным предметом: стоит в отрезке `shown` и идёт с начала файла `name`.
fn cut(id: u64, name: &str, shown: MediaRange) -> VisualClip {
    let content = VisualContent::Media(segment(name.into(), 0.0));
    let mut clip = clip(id, content, VisualStyle::default());
    clip.range = shown;
    clip.masks = vec![object(name)].into();
    clip
}

/// Файлы, маски которых нужны, и какая их часть, в секундах.
fn parts(montage: &Timeline, span: MediaRange, rate: FrameRate) -> Vec<(String, [f64; 2])> {
    let shown = montage.takes_for(&Frames::of_film(span, rate));
    let needs = shown.iter().flat_map(ShownTakes::needs);
    let part = |need: CutoutNeed| {
        let MediaRange { start, end } = need.span;
        let ends = [start, end].map(|at| (at.as_secs_f64() * 1000.0).round() / 1000.0);
        (need.cutout.source.display().to_string(), ends)
    };
    needs.map(part).collect()
}

fn part(name: &str, from: f64, to: f64) -> (String, [f64; 2]) {
    let ends = [from, to].map(|at| (at * 1000.0).round() / 1000.0);
    (name.to_owned(), ends)
}

/// Секунда длинного монтажа: чужих плёнок не трогают, а от своей нужен показанный кусок и соседние кадры. Реже кадры у файла — больше и запас.
#[test]
fn a_second_of_the_film_needs_its_own_masks_only() {
    let montage = timeline(vec![
        vec![
            cut(1, "early", range(0.0, 1.5)),
            cut(2, "own", range(1.5, 5.0)),
        ],
        vec![cut(3, "late", range(5.0, 6.0))],
    ]);
    let second = range(2.0, 3.0);
    // Второй клип начинается с полутора секунд монтажа и с начала своего файла.
    let own = part("own", 0.5 - SPARE, 1.5 - FRAME + SPARE);
    assert_eq!(parts(&montage, second, RATE), [own]);
    let slow = FrameRate {
        numerator: 5,
        denominator: 1,
    };
    let spare = 1.0 / 5.0 + 2.0 / 30.0;
    let own = part("own", 0.5 - spare, 1.5 - 1.0 / 5.0 + spare);
    assert_eq!(parts(&montage, second, slow), [own]);
    let whole = montage.takes_to_make().len();
    assert_eq!(
        (whole, parts(&montage, range(0.0, 6.0), RATE).len()),
        (3, 3)
    );
}

/// Составной клип показывает своё содержимое быстрее и не с начала: внутри нужен тот кусок, который видно снаружи, и того, чего не видно, не нужно вовсе.
#[test]
fn a_compound_needs_the_part_that_is_seen_through_it() {
    let inner = timeline(vec![vec![
        cut(1, "first", range(0.0, 3.0)),
        cut(2, "second", range(3.0, 6.0)),
    ]]);
    let material = Material::Montage(Arc::new(inner));
    let content = VisualContent::Media(MediaSegment {
        pace: steady(2),
        ..MediaSegment::new(material, MediaTime::ZERO)
    });
    let mut outer = clip(10, content, VisualStyle::default());
    outer.range = range(1.0, 4.0);
    let montage = timeline(vec![vec![outer]]);
    // Снаружи полторы — две секунды: внутри с первой по вторую, и последний показанный кадр на два раньше её конца. Запас — кадры самого содержимого.
    let first = part("first", 1.0 - SPARE, 2.0 - 2.0 * FRAME + SPARE);
    assert_eq!(parts(&montage, range(1.5, 2.0), RATE), [first]);
}

/// Снег помнит, обо что бились хлопья с самого начала, а падающий — обо что стукался. Обрезать это по началу отрезка нельзя: файл вышел бы не таким, как показ.
#[test]
fn what_remembers_the_past_needs_all_of_it() {
    let plate = |id, name: &str| {
        let content = VisualContent::Plate(Plate {
            segment: segment(name.into(), 0.0),
            sides: [1920.0, 1080.0],
        });
        let mut clip = clip(id, content, VisualStyle::default());
        clip.range = range(0.0, 100.0);
        clip.masks = vec![object(name)].into();
        VisualTrack {
            clips: vec![clip],
            ..VisualTrack::default()
        }
    };
    let neighbours = DustNeighbours {
        lands_on: vec![plate(9, "snow")],
        ..DustNeighbours::default()
    };
    let mut montage = montage_of(&rain(LandingKind::Stays), neighbours);
    montage.felt_tracks = vec![plate(8, "felt")];
    let since = montage.visual_tracks[0].clips[0].range.start.as_secs_f64();
    let found = parts(&montage, range(3.0, 4.0), RATE);
    let from_the_start = |name: &str, first: f64| {
        let own = found.iter().find(|(own, _)| own == name);
        let (_, [from, to]) = own.unwrap();
        assert!(*from <= first && *to >= 4.0, "{name}: {from}–{to}");
        assert!(*to < 5.0, "{name}: будущего не нужно, а просят до {to}");
    };
    from_the_start("snow", since);
    from_the_start("felt", 0.0);
}

/// Накидка у поверхности одна на весь ролик, но той, которой в отрезке нет, файлу не надо.
#[test]
fn only_veils_of_the_seen_clips_are_needed() {
    let veiled = |id, shown| {
        let mut clip = cut(id, "surface", shown);
        clip.veil = Some(Arc::new(Veil {
            source: "surface".into(),
            profile: None,
            frames: Vec::new().into(),
            shelf: VeilShelf::new("/veils".into()),
        }));
        clip
    };
    let montage = timeline(vec![vec![
        veiled(1, range(0.0, 2.0)),
        veiled(2, range(2.0, 4.0)),
    ]]);
    let clips = |span| {
        let needs = montage.veils_for(&Frames::of_film(span, RATE)).into_iter();
        needs.map(|need| need.clip).collect::<Vec<_>>()
    };
    assert_eq!(clips(range(2.5, 3.0)), [2]);
    assert_eq!(clips(range(0.0, 4.0)), [1, 2]);
    assert!(clips(range(5.0, 6.0)).is_empty());
}
