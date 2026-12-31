#![allow(clippy::unwrap_used)]
//! Что возьмёт рисование, то и подготовлено: на любой скорости, в обе стороны и с какими угодно кадрами файла.
use super::{
    super::{
        film::{Cover, FilmWriter},
        tests::{Shelf, need},
    },
    *,
};
use crate::{
    render::Shutter,
    test_support::{clip, range, seconds, segment, timeline},
    time::{FrameRate, Frames},
    timeline::{
        FrameFill, Mask, MaskAnchor, MaskOperation, MaskShape, MediaSegment, ObjectMask, Pace,
        PlaybackSpeed, ShownTakes, Takes, Timeline, VisualContent, VisualStyle,
    },
};
use std::sync::Arc;

const RATE: FrameRate = FrameRate {
    numerator: 25,
    denominator: 1,
};
/// Кадров в монтаже.
const FRAMES: i64 = 50;

/// Замедление в разы и чуть-чуть, обычный ход, ускорение, и всё это ещё и назад.
const SPEEDS: [(i64, i64); 12] = [
    (1, 10),
    (1, 4),
    (3, 10),
    (1, 2),
    (9, 10),
    (1, 1),
    (11, 10),
    (2, 1),
    (7, 2),
    (-1, 10),
    (-1, 2),
    (-3, 1),
];

/// Сколько секунд виден каждый кадр файла, по кругу. Телефон снимает и неровно.
const FILES: [&[f64]; 4] = [
    &[1.0 / 25.0],
    &[1.0 / 60.0],
    &[1.0 / 10.0],
    &[1.0 / 30.0, 1.0 / 30.0, 0.2, 1.0 / 60.0],
];

/// Плёнка, на которой есть все кадры файла.
fn film_of(cutout: &Cutout, lengths: &[f64]) -> OpenFilm {
    let films = Films::of(cutout).unwrap();
    let path = films.fine.unwrap();
    let mut writer = FilmWriter::open(&path, &|| true).unwrap();
    let cover = Cover {
        width: 1,
        height: 1,
        points: vec![255],
    };
    let mut start = 0.0;
    for length in lengths.iter().cycle() {
        if start > 12.0 {
            break;
        }
        writer.add(range(start, start + length), &cover).unwrap();
        start += length;
    }
    OpenFilm::open(&path).unwrap()
}

fn montage(cutout: &Arc<Cutout>, (numerator, denominator): (i64, i64)) -> (Timeline, MediaSegment) {
    let source = MediaSegment {
        pace: Pace::Steady(PlaybackSpeed {
            numerator,
            denominator,
        }),
        frames: FrameFill::Blend,
        ..segment(
            cutout.source.clone(),
            if numerator < 0 { 10.0 } else { 2.0 },
        )
    };
    let content = VisualContent::Media(source.clone());
    let mut shown = clip(1, content, VisualStyle::default());
    shown.range = MediaRange::new(MediaTime::ZERO, RATE.frame_start(FRAMES));
    shown.masks = vec![Mask {
        shape: MaskShape::Object(ObjectMask {
            takes: Takes::new(vec![cutout.clone()]).unwrap(),
            crispness: 0.0,
            quiet: 1.0,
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
    }]
    .into();
    let mut montage = timeline(vec![vec![shown]]);
    montage.frame_rate = RATE;
    (montage, source)
}

/// Кадры файла, маски которых возьмёт рисование: те, что смешивает затвор, и соседи, по которым успокоят край.
fn drawn_from(film: &OpenFilm, segment: &MediaSegment, at: MediaTime) -> Vec<MediaRange> {
    let shutter = Shutter::new(segment, at, RATE.frame_start(1));
    let shown = film.seen_at(shutter.opens).unwrap();
    let mut taken = Vec::new();
    for (moment, _) in shutter.moments((shown.start, shown.end)) {
        let own = film.seen_at(moment).unwrap();
        let before = film.seen_at(own.start.saturating_sub(TICK));
        taken.extend(
            [Some(own), before, film.seen_at(own.end)]
                .into_iter()
                .flatten(),
        );
    }
    taken
}

#[test]
fn everything_the_drawing_takes_is_prepared() {
    for (number, lengths) in FILES.into_iter().enumerate() {
        let shelf = Shelf::new(&format!("beside-{number}"));
        let cutout = need(&shelf, 0.0, range(0.0, 1.0)).cutout;
        let film = film_of(&cutout, lengths);
        for speed in SPEEDS {
            let (montage, segment) = montage(&cutout, speed);
            for (first, count) in (0..FRAMES).flat_map(|first| [1, 2, 9].map(|own| (first, own))) {
                let last = (first + count).min(FRAMES);
                let span = MediaRange::new(RATE.frame_start(first), RATE.frame_start(last));
                let frames = Frames::of_film(span, RATE);
                let takes = montage.takes_for(&frames);
                let needs: Vec<_> = takes.iter().flat_map(ShownTakes::needs).collect();
                let [need] = &needs[..] else {
                    panic!("предмет один: {needs:?}");
                };
                let ready = film.reach(need.span, BESIDE).unwrap();
                for at in frames.moments() {
                    for own in drawn_from(&film, &segment, at) {
                        assert!(
                            ready.start <= own.start && own.end <= ready.end,
                            "кадры {lengths:?}, скорость {speed:?}, с {first} по {last}: на {at:?} нужен {own:?}, а готово {ready:?}"
                        );
                    }
                }
            }
        }
    }
}

/// Лишнего не считают: на краю ролика соседей нет, а в середине их столько, сколько возьмут.
#[test]
fn only_the_nearest_frames_are_beside() {
    let shelf = Shelf::new("beside-edges");
    let cutout = need(&shelf, 0.0, range(0.0, 1.0)).cutout;
    let film = film_of(&cutout, &[0.5]);
    let reach = |start, end| film.reach(range(start, end), BESIDE);
    assert_eq!(reach(3.0, 4.0), Some(range(2.5, 5.0)));
    assert_eq!(reach(3.2, 3.3), Some(range(2.5, 4.5)), "показан один кадр");
    assert_eq!(reach(0.0, 0.5), Some(range(0.0, 1.5)));
    // Кадры на плёнке кончились раньше, чем файл: дальше их ещё нет.
    let last = film.seen_at(seconds(12.0)).unwrap();
    assert_eq!(film.reach(last, BESIDE), None);
}
