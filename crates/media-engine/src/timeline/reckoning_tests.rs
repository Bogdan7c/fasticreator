//! Какой кусок расчёта попадает в показанное и в услышанное.
use super::*;
use crate::{
    render::{FrameRenderer, RenderPace},
    stacks::Lack,
    test_support::*,
    time::FrameRate,
    timeline::{
        AfterEnd, AudioTrack, LayerShutter, MatteReading, Moment, Pace, Sides, Stretch,
        StyleSource, Transition, VisualStyle,
    },
};
use std::{
    collections::BTreeSet,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

/// Досчитано всё: здесь важно только, о каком времени спросили.
#[derive(Debug)]
struct Counted;

impl Reckoning for Counted {
    fn is_done_until(&self, _: MediaTime) -> bool {
        true
    }
}

/// Предмет, который падает в этом отрезке.
fn falling(start: f64, end: f64) -> VisualClip {
    let mut clip = clip(1, VisualContent::Missing, VisualStyle::default());
    clip.range = range(start, end);
    clip.reckoning = Some(Arc::new(Counted));
    clip
}

/// Монтаж длиной `length` секунд, где предмет падает всё время.
fn inside(length: f64) -> Timeline {
    let mut inner = timeline(vec![vec![falling(0.0, length)]]);
    inner.duration = seconds(length);
    inner
}

/// Составной клип: `source` — с какого места содержимого он начинается.
fn graphic(inner: Timeline, place: MediaRange, source: f64, pace: Pace) -> VisualClip {
    let mut segment = MediaSegment::new(Material::Montage(Arc::new(inner)), seconds(source));
    segment.pace = pace;
    let mut clip = clip(2, VisualContent::Media(segment), VisualStyle::default());
    clip.range = place;
    clip
}

/// О каком времени расчёта спросят ради картинки `span`. `None` — ни о каком. Кадры здесь мельче допуска, и последний стоит у самого конца.
#[track_caller]
fn shown(timeline: &Timeline, span: MediaRange) -> Option<[f64; 2]> {
    let frames = Frames::of_montage(span, per_second(10_000));
    let mut found = timeline.picture_leans_on(&frames).into_iter();
    let first = found.next()?;
    assert!(found.next().is_none(), "расчёт один");
    Some(only_piece(&first))
}

const fn per_second(frames: u32) -> FrameRate {
    FrameRate {
        numerator: frames,
        denominator: 1,
    }
}

#[track_caller]
fn only_piece(leaning: &Leaning) -> [f64; 2] {
    let [piece] = leaning.pieces() else {
        panic!("ждали одного куска: {leaning:?}");
    };
    [piece.start, piece.end].map(MediaTime::as_secs_f64)
}

#[track_caller]
fn assert_near(found: Option<[f64; 2]>, expected: [f64; 2]) {
    let found = found.expect("ждали отрезка");
    let is_near = |(one, other): (f64, f64)| (one - other).abs() < 1e-3;
    assert!(
        found.into_iter().zip(expected).all(is_near),
        "{found:?} вместо {expected:?}"
    );
}

#[test]
fn a_clip_leans_on_the_time_it_is_shown() {
    let timeline = timeline(vec![vec![falling(1.0, 3.0)]]);
    assert_near(shown(&timeline, range(0.0, 2.0)), [1.0, 2.0]);
    assert_eq!(shown(&timeline, range(3.0, 4.0)), None);
}

/// Кадр рисуют по одному моменту. Поэтому нужен расчёт до последнего кадра, а не до конца отрезка, и отсчитывать кадры могут по-разному: окно —
/// от начала монтажа, экспорт — от начала отрезка.
#[test]
fn nothing_is_needed_after_the_last_frame() {
    let timeline = timeline(vec![vec![falling(0.0, 9.0)]]);
    let needed = |frames: fn(MediaRange, FrameRate) -> Frames, start: f64, end: f64| {
        let frames = frames(range(start, end), per_second(10));
        let found = timeline.picture_leans_on(&frames);
        found.first().map(only_piece)
    };
    for frames in [Frames::of_film, Frames::of_montage] {
        assert_near(needed(frames, 1.0, 2.0), [1.0, 1.9]);
        assert_near(needed(frames, 1.0, 1.1), [1.0, 1.0]);
        // Отрезок кончается посреди кадра.
        assert_near(needed(frames, 1.0, 1.95), [1.0, 1.9]);
        assert_eq!(needed(frames, 1.0, 1.0), None);
    }
    // Начало не на кадре: у ролика моменты идут в 1,05, 1,15 и так до 1,95, а у окна они прежние.
    assert_near(needed(Frames::of_film, 1.05, 2.0), [1.05, 1.95]);
    assert_near(needed(Frames::of_montage, 1.05, 2.0), [1.1, 1.9]);
}

/// В отрезок 0,980–1,010 с при 25 кадрах в секунду ложится один кадр ролика, в 0,980. Кадр окна стоит ещё и на 1,000, но в файл он не идёт.
#[test]
fn a_film_that_starts_off_the_grid_needs_only_its_own_frames() {
    let timeline = timeline(vec![vec![falling(0.0, 9.0)]]);
    let film = Frames::of_film(range(0.98, 1.01), per_second(25));
    let found = timeline.picture_leans_on(&film);
    assert_near(found.first().map(only_piece), [0.98, 0.98]);
}

/// Расчёт, который записывает, о каком времени его спросили.
#[derive(Debug, Default)]
struct Noted(Mutex<Vec<MediaRange>>);

impl Reckoning for Noted {
    fn is_done_until(&self, _: MediaTime) -> bool {
        true
    }

    fn broken_within(&self, within: MediaRange) -> Option<u64> {
        self.0.lock().unwrap().push(within);
        None
    }
}

/// Предсказание и рисование говорят об одном и том же времени, как бы ни менялась скорость графики и куда бы она ни шла. Последний кадр снимают
/// с открытым затвором, и скорость на нём уже не та, что в начале.
#[test]
fn what_is_foretold_is_what_is_drawn() {
    let stretch = |offset, source, speed| Stretch {
        offset: seconds(offset),
        source: seconds(source),
        speed,
    };
    let ways = [
        [stretch(0.0, 0.0, 0.5), stretch(1.0, 0.5, 4.0)],
        [stretch(0.0, 0.0, 4.0), stretch(1.0, 4.0, 0.5)],
        [stretch(0.0, 8.0, -0.5), stretch(1.0, 7.5, -4.0)],
    ];
    for way in ways {
        let noted = Arc::new(Noted::default());
        let plate = Plate {
            segment: MediaSegment::new(Material::Silence, MediaTime::ZERO),
            sides: [40.0, 40.0],
        };
        let mut body = clip(1, VisualContent::Plate(plate), VisualStyle::default());
        body.range = range(0.0, 10.0);
        body.reckoning = Some(noted.clone());
        body.shutter = Some(LayerShutter {
            share: 0.5,
            most_samples: 4,
        });
        let mut inner = timeline(vec![vec![body]]);
        inner.duration = seconds(10.0);
        let graphic = graphic(inner, range(0.0, 2.0), 0.0, Pace::Varying(way.into()));
        let timeline = timeline(vec![vec![graphic]]);
        let frames = Frames::of_film(range(0.0, 2.0), timeline.frame_rate);
        let foretold = timeline.picture_leans_on(&frames);

        let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
        for at in frames.moments() {
            renderer.render(&timeline, at, CANVAS).unwrap();
        }
        let drawn = std::mem::take(&mut *noted.0.lock().unwrap());
        let drawn = drawn.into_iter().reduce(MediaRange::joined_with);
        assert_eq!(foretold[0].pieces(), [drawn.unwrap()], "{way:?}");
    }
}

/// Из содержимого видно ровно то, что оставили обрезка и скорость.
#[test]
fn a_compound_leans_on_the_piece_it_shows() {
    let place = range(1.0, 2.0);
    let whole = range(0.0, 6.0);
    let ways = [
        (0.0, 1, [0.0, 1.0]),
        (2.0, 1, [2.0, 3.0]),
        (0.0, 2, [0.0, 2.0]),
        (3.0, -1, [2.0, 3.0]),
        // Стоп-кадр: один момент.
        (1.5, 0, [1.5, 1.5]),
    ];
    for (source, speed, expected) in ways {
        let graphic = graphic(inside(4.0), place, source, steady(speed));
        let timeline = timeline(vec![vec![graphic]]);
        assert_near(shown(&timeline, whole), expected);
    }
    // Спросили о половине клипа.
    let timeline = timeline(vec![vec![graphic(inside(4.0), place, 0.0, steady(1))]]);
    assert_near(shown(&timeline, range(1.5, 6.0)), [0.5, 1.0]);
}

/// Переход показывает клип раньше его места, и стоит там первый кадр содержимого.
#[test]
fn a_transition_shows_the_first_moment_early() {
    let mut plate = clip(1, VisualContent::Missing, VisualStyle::default());
    plate.range = range(0.0, 1.0);
    let graphic = graphic(inside(2.0), range(1.0, 3.0), 0.0, steady(1));
    let mut timeline = timeline(vec![vec![plate, graphic]]);
    timeline.visual_tracks[0].transitions =
        vec![transition("cross_dissolve", &[], range(0.5, 1.5))];
    assert_eq!(shown(&timeline, range(0.0, 0.4)), None);
    assert_near(shown(&timeline, range(0.0, 0.9)), [0.0, 0.0]);
    assert_near(shown(&timeline, range(0.0, 1.5)), [0.0, 0.5]);
}

/// Содержимое кончилось раньше клипа: дальше стоит последний кадр или пусто.
#[test]
fn after_the_end_the_last_moment_stays_or_nothing_does() {
    let long = |after_end| {
        let mut inner = inside(1.0);
        inner.after_end = after_end;
        timeline(vec![vec![graphic(inner, range(0.0, 3.0), 0.0, steady(1))]])
    };
    let late = range(2.0, 3.0);
    assert_near(shown(&long(AfterEnd::LastFrame), late), [1.0, 1.0]);
    assert_eq!(shown(&long(AfterEnd::Empty), late), None);
}

/// Маска-клип видна через того, кого режет, хотя сама на экран не выходит.
#[test]
fn a_matte_is_asked_about_too() {
    let mut cut = clip(3, VisualContent::Missing, VisualStyle::default());
    cut.range = range(0.0, 2.0);
    cut.matte = Some(Arc::new(LayerMatte {
        tracks: vec![VisualTrack {
            clips: vec![falling(0.0, 2.0)],
            ..VisualTrack::default()
        }],
        reading: MatteReading::Shape,
        is_inverted: false,
    }));
    let timeline = timeline(vec![vec![cut]]);
    assert_near(shown(&timeline, range(0.5, 1.0)), [0.5, 1.0]);
}

/// Монтаж, где барабан отвечает на удары предмета, который падает первые четыре секунды, и звенит после каждого секунду.
fn drummed(gain: f32) -> Timeline {
    let mut timeline = timeline(Vec::new());
    timeline.duration = seconds(60.0);
    timeline.echoes = vec![Echo {
        height: 0,
        reckoning: Arc::new(Counted),
        strikes: range(0.0, 4.0),
        rings: Arc::new(RingsFor(seconds(1.0))),
        heard: range(0.0, 60.0),
    }];
    timeline.audio_tracks = vec![AudioTrack {
        id: 7,
        height: 0,
        gain,
        balance: Default::default(),
        effects: Effects::default(),
        automation: Default::default(),
    }];
    timeline
}

fn heard(timeline: &Timeline, span: MediaRange) -> Option<[f64; 2]> {
    let found = timeline.sound_leans_on(span);
    found.first().map(only_piece)
}

/// Удар был до отрезка, а звон ещё слышен. Дальше звона не ищут, и заглушённая дорожка не звенит вовсе.
#[test]
fn a_strike_matters_while_it_rings() {
    let drum = drummed(1.0);
    assert_near(heard(&drum, range(4.5, 5.0)), [3.5, 4.0]);
    assert_eq!(heard(&drum, range(5.5, 6.0)), None);
    assert_eq!(heard(&drummed(0.0), range(0.0, 6.0)), None);
    // Внутри составного клипа то же самое, но во времени содержимого.
    let mut outer = timeline(Vec::new());
    let mut compound = audio_clip(9, "".into(), 10.0, 16.0, 0.0);
    compound.segment.material = Material::Montage(Arc::new(drummed(1.0)));
    outer.audio_clips = vec![compound];
    assert_near(heard(&outer, range(14.5, 15.0)), [3.5, 4.0]);
    assert_eq!(heard(&outer, range(0.0, 9.0)), None);
}

/// Расчёт, который сорвался на этой секунде.
#[derive(Debug)]
struct BrokenFrom(f64);

impl Reckoning for BrokenFrom {
    fn is_done_until(&self, _: MediaTime) -> bool {
        true
    }

    fn broken_within(&self, within: MediaRange) -> Option<u64> {
        (within.end > seconds(self.0)).then_some(7)
    }
}

/// До сбоя кадр точный, а после него сам говорит, что предметы стоят не там.
#[test]
fn a_drawn_frame_tells_that_its_physics_broke() {
    let mut body = falling(0.0, 2.0);
    body.reckoning = Some(Arc::new(BrokenFrom(1.01)));
    let timeline = timeline(vec![vec![body]]);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut lacking = |at: f64| {
        let frame = renderer.render(&timeline, seconds(at), CANVAS);
        frame.unwrap().lacking
    };
    assert_eq!(lacking(0.5), BTreeSet::new());
    // Сорвался он, пока этот кадр ещё на экране, но нарисован кадр по моменту до сбоя.
    assert_eq!(lacking(1.0), BTreeSet::new());
    assert_eq!(lacking(1.5), BTreeSet::from([Lack::Physics]));
}

/// Расчёт, который срывается, пока кадр ждёт от него позы.
#[derive(Debug, Default)]
struct BreaksMeanwhile(AtomicBool);

impl Reckoning for BreaksMeanwhile {
    fn is_done_until(&self, _: MediaTime) -> bool {
        true
    }

    fn broken_within(&self, _: MediaRange) -> Option<u64> {
        self.0.load(Ordering::Relaxed).then_some(7)
    }
}

impl StyleSource for BreaksMeanwhile {
    fn visual_at(&self, _: Moment<'_>) -> VisualStyle {
        self.0.store(true, Ordering::Relaxed);
        VisualStyle::default()
    }

    fn gain_at(&self, _: MediaTime) -> f32 {
        1.0
    }
}

/// До рисования расчёт был цел, а позы кадр уже не дождался. Говорит он о том, что вышло, а не о том, что было до него.
#[test]
fn a_count_that_breaks_while_the_frame_waits_is_noticed() {
    let own = Arc::new(BreaksMeanwhile::default());
    let mut body = falling(0.0, 2.0);
    body.reckoning = Some(own.clone());
    body.style = own;
    let timeline = timeline(vec![vec![body]]);
    let shown = Frames::around(seconds(0.5), timeline.frame_rate);
    assert!(timeline.picture_leans_on(&shown)[0].broken().is_none());
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer.render(&timeline, seconds(0.5), CANVAS).unwrap();
    assert_eq!(frame.lacking, BTreeSet::from([Lack::Physics]));
}

/// Пять тысяч клипов, и между каждыми двумя переход. Ради кадра смотрят только на тех, кто в нём виден, а дорожку обходят однажды. Прежде
/// каждый вопрос стоил двадцати пяти миллионов сравнений.
#[test]
fn a_frame_looks_only_at_the_clips_it_shows() {
    const CROWD: usize = 5_000;
    let crowd = |leans: bool| {
        let world: Arc<dyn Reckoning> = Arc::new(Counted);
        let clips = (0..CROWD).map(|number| {
            let mut clip = falling(number as f64, number as f64 + 1.0);
            clip.id = number as u64 + 1;
            clip.reckoning = leans.then(|| world.clone());
            clip
        });
        let mut timeline = timeline(vec![clips.collect()]);
        timeline.duration = seconds(CROWD as f64);
        let joints = (1..CROWD).map(|number| Transition {
            sides: Sides::Both {
                outgoing: number as u64,
                incoming: number as u64 + 1,
            },
            ..transition(
                "cross_dissolve",
                &[],
                range(number as f64 - 0.25, number as f64 + 0.25),
            )
        });
        timeline.visual_tracks[0].transitions = joints.collect();
        timeline
    };
    let falls = crowd(true);
    let track = &falls.visual_tracks[0];
    let mut looks = 0;
    for frame in 0..1_000 {
        let at = f64::from(frame) * 4.9;
        let shown = range(at, at + 1.0 / 30.0);
        looks += track.leaning_near(shown).len();
        let seen = track.clips.iter().filter(|clip| {
            let seen = track.seen_range(clip);
            seen.intersects(shown)
        });
        assert_eq!(track.leaning_within(shown).count(), seen.count());
    }
    assert!((1_000..=2_000).contains(&looks), "{looks}");
    // Расчёт у всех один, и целиком он отвечает с одного вопроса.
    let whole = Frames::of_montage(range(0.0, CROWD as f64), falls.frame_rate);
    let whole = falls.picture_leans_on(&whole);
    assert_eq!((whole.len(), whole[0].pieces().len()), (1, 1));
    // Никто не падает — и смотреть не на кого.
    let still = crowd(false);
    let near = still.visual_tracks[0].leaning_near(range(0.0, CROWD as f64));
    assert!(near.is_empty());
}
