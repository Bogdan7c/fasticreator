//! Физика от документа до мест клипов на экране.
#![allow(clippy::unwrap_used)]
use super::{SolidsWorks, Stock, stage_of};
use crate::model::knowledge::Knowledge;
use crate::model::knowledge::Told;
use crate::test_support::DirectEdits;
use crate::{
    engine::{
        effect_permits::EffectPermits,
        plan::{PlaybackPlan, track::PlaybackClip},
        shelves::Shelves,
    },
    model::{
        ids::ClipId,
        mask::MaskVector,
        motion::{Edge, MotionKind, MovePreset, Subject},
        physics::{ForceKind, Physics, PhysicsKnob, PhysicsRole, Readiness, Ride},
        project::{ClipSpec, MotionEdit, Project, TrackKind},
        shape::{Shape, ShapeKind, ShapeKnob},
        time::{Time, TimeRange},
    },
};
use media_engine::{render::Glance, test_support::gpu, timeline::Posture};
use property::{Id, KnobValue};
use std::{collections::HashSet, sync::Arc};

pub(super) fn seconds(count: f64) -> Time {
    Time::try_from_secs_f64(count).unwrap()
}

pub(super) fn stock() -> Stock {
    Stock {
        offline: HashSet::new(),
        shelves: Shelves::within("/nonexistent"),
        permits: EffectPermits::default(),
        purpose: crate::engine::plan::Purpose::Final,
    }
}

/// Кадр 1920 на 1080: низ кадра на 540 ниже середины.
pub(super) struct Stage {
    pub(super) project: Project,
    pub(super) works: SolidsWorks,
}

impl Stage {
    pub(super) fn new() -> Self {
        Self {
            project: Project::new(Default::default()),
            works: SolidsWorks::new(gpu(), Arc::new(|| {})).unwrap(),
        }
    }

    pub(super) fn put(&mut self, spec: ClipSpec, place: [f32; 2]) -> ClipId {
        let track = self.project.add_track(TrackKind::Text, "T");
        let clip = self.project.add_clip(track, spec).unwrap();
        self.restyle(clip, |style| {
            (style.pos_x, style.pos_y) = (place[0], place[1]);
        });
        clip
    }

    pub(super) fn restyle(
        &mut self,
        clip: ClipId,
        change: impl FnOnce(&mut crate::model::clip_style::ClipStyle),
    ) {
        let mut style = self.project.clip(clip).unwrap().style().clone();
        change(&mut style);
        self.project
            .set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
    }

    /// Квадрат сто на сто от нулевой до шестой секунды.
    pub(super) fn square(&mut self, role: PhysicsRole, place: [f32; 2]) -> ClipId {
        let clip = self.put(square(role), place);
        self.set(clip, PhysicsKnob::Bounce, 0.0.into());
        clip
    }

    pub(super) fn title(&mut self, text: &str, place: [f32; 2]) -> ClipId {
        let spec = ClipSpec::text("T", text, range(0.0, 6.0));
        let clip = self.put(spec.with_physics(Physics::new(PhysicsRole::Solid)), place);
        self.set(clip, PhysicsKnob::Bounce, 0.0.into());
        clip
    }

    pub(super) fn set(&mut self, clip: ClipId, knob: PhysicsKnob, value: KnobValue) {
        let values = [(knob.id(), value)];
        self.project
            .set_physics_values(clip, &values.into())
            .unwrap();
    }

    pub(super) fn plan(&self) -> PlaybackPlan {
        PlaybackPlan::snapshot_with(
            &self.project,
            &Knowledge::default(),
            Some(self.works.maker(stock())),
        )
        .unwrap()
    }

    /// Где середина клипа и как он повёрнут.
    pub(super) fn look(&self, clip: ClipId, at: f64) -> (MaskVector, f32) {
        let plan = self.plan();
        look_in(&plan, clip, at)
    }

    /// Поза клипа, посчитанная видеокартой: по списку мест на каждую часть.
    pub(super) fn stood(&self, clip: ClipId, at: f64) -> Vec<Option<Vec<[f32; 4]>>> {
        let bodies = self.plan().bodies().unwrap();
        let stage = stage_of(&bodies).unwrap();
        let posed = stage.posture_at(clip, seconds(at), None).unwrap();
        places_of(&posed.posture)
    }

    /// На сколько точек кадра уехала каждая буква.
    pub(super) fn letters(&self, clip: ClipId, at: f64) -> Vec<MaskVector> {
        let rides = self.stood(clip, at).into_iter().flatten();
        let rides = rides.map(|own| ride_of(&own));
        rides.map(|ride| ride.place.minus(ride.start)).collect()
    }
}

fn places_of(posture: &Posture) -> Vec<Option<Vec<[f32; 4]>>> {
    let gpu = gpu();
    Glance::build(&gpu).unwrap().places(&gpu, posture).unwrap()
}

/// Поворот и место твёрдой части, как их читает рисование.
fn ride_of(places: &[[f32; 4]]) -> Ride {
    let ([_, _, angle, _], [x, y, now_x, now_y]) = (places[0], places[1]);
    Ride {
        start: MaskVector::new(x, y),
        place: MaskVector::new(now_x, now_y),
        turn: angle.to_degrees(),
    }
}

/// Где в кадре середина клипа и как он повёрнут: место, где его отпустили, и поза, которую посчитала видеокарта.
pub(super) fn look_in(plan: &PlaybackPlan, clip: ClipId, at: f64) -> (MaskVector, f32) {
    look_of(found(plan, clip), at)
}

pub(super) fn look_of(own: &PlaybackClip, at: f64) -> (MaskVector, f32) {
    let look = own.posed_look_at(seconds(at));
    let Some(posed) = own.carrier_posture_at(seconds(at)) else {
        return (look.middle, look.style.rotation);
    };
    let places = places_of(&posed.posture);
    let ride = ride_of(places[0].as_ref().unwrap());
    (ride.carried(look.middle), look.style.rotation + ride.turn)
}

fn square(role: PhysicsRole) -> ClipSpec {
    let mut shape = Shape::new(ShapeKind::Rectangle);
    for side in ShapeKnob::SIZE {
        shape.set_constant(side.id(), &KnobValue::Number(100.0));
    }
    ClipSpec::shape(shape, range(0.0, 6.0)).with_physics(Physics::new(role))
}

pub(super) fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

pub(super) fn choice(name: &str) -> KnobValue {
    KnobValue::Choice(Id::new(name).unwrap())
}

pub(super) fn found(plan: &PlaybackPlan, clip: ClipId) -> &PlaybackClip {
    let mut clips = plan.montage().clips();
    clips.find(|own| own.id() == clip).unwrap()
}

#[track_caller]
pub(super) fn near(value: f32, expected: f32, tolerance: f32) {
    assert!(
        (value - expected).abs() < tolerance,
        "{value} вместо {expected}"
    );
}

/// Линия в сотню раз длиннее своей толщины держит предмет не хуже толстой полки.
#[test]
fn a_thin_line_holds_what_falls_on_it() {
    let mut stage = Stage::new();
    let line = stage.square(PhysicsRole::Obstacle, [0.0, 100.0]);
    stage.restyle(line, |style| {
        style.set_uniform_scale(false);
        style.set_scale_axes(1400.0, 10.0);
    });
    let block = stage.square(PhysicsRole::Solid, [0.0, -200.0]);
    let (place, turn) = look_in(&stage.plan(), block, 4.0);
    assert!(
        (place.y - 45.0).abs() < 1.0 && turn.abs() < 2.0,
        "{place:?} {turn}"
    );
}

/// Квадрат падает на нижний край кадра и лежит на нём; за край монтажа он не уходит.
#[test]
fn a_shape_falls_to_the_bottom_of_the_frame() {
    let mut stage = Stage::new();
    let clip = stage.square(PhysicsRole::Solid, [200.0, -300.0]);
    assert_eq!(stage.look(clip, 0.0).0, MaskVector::new(200.0, -300.0));
    // За полсекунды — половина g·t²: четверть от тысячи точек… в единицах расчёта сто точек на единицу.
    let fallen = stage.look(clip, 0.5).0;
    near(fallen.y, -300.0 + 125.0, 6.0);
    let (lying, turn) = stage.look(clip, 4.0);
    near(lying.y, 490.0, 1.5);
    near(lying.x, 200.0, 1.5);
    near(turn, 0.0, 0.5);
}

/// Сначала появляется, потом падает, и ждёт своей секунды, если так велели.
#[test]
fn a_body_waits_for_its_moment() {
    let mut stage = Stage::new();
    let clip = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
    let mut movement = MovePreset::Fade.movement(Subject::Drawing);
    movement.duration = seconds(1.0);
    let edge = Edge::In;
    let motion = MotionEdit::Add(MotionKind::Move { edge, movement });
    stage.project.edit_clip_motion(clip, motion).unwrap();
    near(stage.look(clip, 0.99).0.y, 0.0, 0.1);
    near(stage.look(clip, 1.5).0.y, 125.0, 6.0);
    stage.set(clip, PhysicsKnob::Starts, choice("at_time"));
    stage.set(clip, PhysicsKnob::StartTime, 2.0.into());
    near(stage.look(clip, 1.99).0.y, 0.0, 0.1);
    near(stage.look(clip, 2.5).0.y, 125.0, 6.0);
}

/// Буквы падают порознь, складываются на полку и в пол не проваливаются.
#[test]
fn letters_fall_one_by_one() {
    let mut stage = Stage::new();
    let title = stage.title("FALL IT", [0.0, -200.0]);
    let letters = stage.letters(title, 5.0);
    assert_eq!(letters.len(), 6, "пробел не падает");
    for letter in &letters {
        assert!((500.0..760.0).contains(&letter.y), "{letters:?}");
    }
    // Клип рисуется на месте: место уже в позах букв.
    stage.set(title, PhysicsKnob::Pieces, choice("words"));
    assert_eq!(stage.letters(title, 5.0).len(), 2);
    stage.set(title, PhysicsKnob::Pieces, choice("whole"));
    let (middle, _) = stage.look(title, 5.0);
    assert!(middle.y > 200.0, "{middle:?}");
}

/// Полка держит, выключенная — нет, а названная в исключениях пропускает. Связь обоюдная: исключить может любой.
#[test]
fn an_obstacle_holds_unless_it_is_told_not_to() {
    let mut stage = Stage::new();
    let ball = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let shelf = stage.square(PhysicsRole::Obstacle, [0.0, 100.0]);
    stage.restyle(shelf, |style| {
        style.set_uniform_scale(false);
        style.set_scale_axes(500.0, 40.0);
    });
    let rests = |stage: &Stage| stage.look(ball, 5.0).0.y;
    near(rests(&stage), 100.0 - 20.0 - 50.0, 2.0);
    for (one, other) in [(ball, shelf), (shelf, ball)] {
        stage.set(one, PhysicsKnob::Meets, choice("except"));
        stage.project.toggle_physics_name(one, other).unwrap();
        near(rests(&stage), 490.0, 2.0);
        stage.set(one, PhysicsKnob::Meets, choice("only"));
        near(rests(&stage), 30.0, 2.0);
        stage.project.toggle_physics_name(one, other).unwrap();
        near(rests(&stage), 490.0, 2.0);
        stage.set(one, PhysicsKnob::Meets, choice("everything"));
    }
    stage
        .project
        .set_clips_enabled(
            &[shelf],
            false,
            crate::model::project::LinkPolicy::IgnoreLinks,
        )
        .unwrap();
    near(rests(&stage), 490.0, 2.0);
}

/// Полку ведут ключами: она сбивает висящий квадрат, который ждал удара.
#[test]
fn a_moving_obstacle_knocks_a_waiting_body_down() {
    let mut stage = Stage::new();
    let waiting = stage.square(PhysicsRole::Solid, [0.0, -100.0]);
    stage.set(waiting, PhysicsKnob::Starts, choice("when_hit"));
    let ram = stage.square(PhysicsRole::Obstacle, [-600.0, -100.0]);
    for (at, x) in [(1.0, -600.0), (2.0, -50.0)] {
        stage
            .project
            .set_clip_path_point(
                ram,
                seconds(at),
                MaskVector::new(x, -100.0),
                Default::default(),
            )
            .unwrap();
    }
    near(stage.look(waiting, 1.7).0.y, -100.0, 0.5);
    let knocked = stage.look(waiting, 4.0).0;
    near(knocked.y, 490.0, 30.0);
    assert!(knocked.x > 80.0, "{knocked:?}");
}

/// Разрез падения не прерывает: вторая половина продолжает с того же места.
#[test]
fn a_cut_does_not_stop_the_fall() {
    for starts in ["after_in", "at_time"] {
        let mut stage = Stage::new();
        let clip = stage.square(PhysicsRole::Solid, [0.0, -400.0]);
        stage.restyle(clip, |style| style.rotation = 20.0);
        stage.set(clip, PhysicsKnob::Starts, choice(starts));
        stage.set(clip, PhysicsKnob::StartTime, 0.6.into());
        let whole = [1.0, 1.4, 3.0].map(|at| stage.look(clip, at));
        for cut in [0.4, 0.9] {
            let mut stage = Stage {
                project: stage.project.clone(),
                works: SolidsWorks::new(gpu(), Arc::new(|| {})).unwrap(),
            };
            let right = stage.project.split_clip(clip, seconds(cut)).unwrap();
            for (at, (place, turn)) in [1.0, 1.4, 3.0].into_iter().zip(whole) {
                let (now, turned) = stage.look(right, at);
                near(now.minus(place).length(), 0.0, 0.5);
                near(turned, turn, 0.5);
            }
        }
    }
}

/// Своя тяжесть заменяет обычную, ветер сносит, притяжение держит.
#[test]
fn forces_change_the_fall() {
    let mut stage = Stage::new();
    let clip = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
    let wind = stage.put(ClipSpec::force(ForceKind::Wind, range(0.0, 6.0)), [0.0; 2]);
    stage.set(clip, PhysicsKnob::Grip, 0.0.into());
    assert!(stage.look(clip, 2.0).0.x > 100.0, "снесло вправо");
    stage.set(wind, PhysicsKnob::Direction, 180.0.into());
    assert!(stage.look(clip, 2.0).0.x < -100.0, "теперь влево");
    stage.set(wind, PhysicsKnob::Strength, 0.0.into());
    let gravity = ClipSpec::force(ForceKind::Gravity, range(0.0, 6.0));
    let gravity = stage.put(gravity, [0.0; 2]);
    stage.set(gravity, PhysicsKnob::Direction, (-90.0).into());
    assert!(stage.look(clip, 1.0).0.y < -300.0, "упал вверх");
    stage.set(gravity, PhysicsKnob::Strength, 0.0.into());
    let pull = ClipSpec::force(ForceKind::Pull, range(0.0, 6.0));
    stage.put(pull, [150.0, -100.0]);
    let pulled = stage.look(clip, 0.4).0;
    assert!(pulled.x > 20.0 && pulled.y < -10.0, "{pulled:?}");
}

/// Правка в конце не пересчитывает начало, и ответ после неё тот же, что с чистого листа.
#[test]
fn an_edit_recomputes_only_what_comes_after_it() {
    let mut stage = Stage::new();
    let clip = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let ram = stage.square(PhysicsRole::Obstacle, [-900.0, 400.0]);
    let lead = |stage: &mut Stage, x: f32| {
        for (at, x) in [(3.0, -900.0), (4.0, x)] {
            let place = MaskVector::new(x, 490.0);
            let project = &mut stage.project;
            project
                .set_clip_path_point(ram, seconds(at), place, Default::default())
                .unwrap();
        }
    };
    lead(&mut stage, -300.0);
    let before = stage.look(clip, 5.5);
    let changed = {
        lead(&mut stage, 100.0);
        stage.look(clip, 5.5)
    };
    assert!(changed.0.x > before.0.x + 100.0, "{before:?} {changed:?}");
    let fresh = Stage {
        project: stage.project.clone(),
        works: SolidsWorks::new(gpu(), Arc::new(|| {})).unwrap(),
    };
    assert_eq!(fresh.look(clip, 5.5), changed, "до последнего знака");
    lead(&mut stage, -300.0);
    assert_eq!(stage.look(clip, 5.5), before, "отмена");
}

/// Интерфейс ответа не ждёт, а полоска готовности доходит до конца.
#[test]
fn the_window_never_waits() {
    let mut stage = Stage::new();
    let clip = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let plan = stage.plan();
    let bodies = plan.bodies().unwrap();
    let unhurried = bodies.unhurried();
    let _ = unhurried.ride_at(clip, seconds(5.0));
    assert_eq!(
        bodies.ride_at(clip, seconds(5.0)),
        Told::NotReady,
        "рисованию мест не говорят"
    );
    let drawn = look_in(&plan, clip, 5.9).0;
    let Readiness { start, ready, end } = unhurried.readiness().unwrap();
    assert_eq!(start, Time::ZERO);
    assert!(ready >= seconds(5.9) && end >= seconds(6.0));
    // Окно узнаёт то же место, что увидит рисование, но кадром позже.
    let started = std::time::Instant::now();
    let told = loop {
        if let Some(ride) = unhurried.ride_at(clip, seconds(5.9)).shown() {
            let place = ride.carried(MaskVector::new(0.0, -300.0));
            if place.minus(drawn).length() < 0.01 {
                break place;
            }
        }
        assert!(started.elapsed().as_secs() < 5, "окну не ответили");
        std::thread::yield_now();
    };
    near(told.y, 490.0, 2.0);
}

/// Без падающих мира нет, а без того, кто считает, клипы стоят на месте.
#[test]
fn nobody_falls_without_physics() {
    let mut stage = Stage::new();
    stage.square(PhysicsRole::Obstacle, [0.0, 0.0]);
    assert!(stage.plan().bodies().is_none());
    let clip = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
    let still = PlaybackPlan::snapshot(&stage.project).unwrap();
    let look = found(&still, clip).posed_look_at(seconds(3.0));
    assert_eq!(look.middle, MaskVector::ZERO);
}

/// Силу не рисуют, но её правка меняет картинку: плеер обязан взять новый монтаж, а не решить, что он прежний.
#[test]
fn an_edited_force_is_news_for_the_player() {
    let mut stage = Stage::new();
    stage.square(PhysicsRole::Solid, [0.0, 0.0]);
    let wind = stage.put(
        ClipSpec::force(ForceKind::Vortex, range(0.0, 6.0)),
        [0.0; 2],
    );
    let mut before = stage.plan();
    assert!(before.has_same_playback_as(&stage.plan()));
    let mut expect_news = |stage: &Stage, why: &str| {
        let now = stage.plan();
        assert!(!before.has_same_playback_as(&now), "{why}");
        before = now;
    };
    stage.set(wind, PhysicsKnob::Strength, 300.0.into());
    expect_news(&stage, "сильнее");
    stage.restyle(wind, |style| style.pos_x = 200.0);
    expect_news(&stage, "в другом месте");
    stage.project.set_force_kind(wind, ForceKind::Wind).unwrap();
    expect_news(&stage, "другая сила");
}

/// Падение на несколько минут: досчитать его до конца за время теста нельзя.
fn endless_fall(stage: &mut Stage, height: f32) -> ClipId {
    let shape = Shape::new(ShapeKind::Rectangle);
    let spec = ClipSpec::shape(shape, range(0.0, 600.0));
    let physics = Physics::new(PhysicsRole::Solid);
    stage.put(spec.with_physics(physics), [0.0, height])
}

fn is_counted_whole(plan: &PlaybackPlan) -> bool {
    let readiness = plan.bodies().unwrap().unhurried().readiness();
    readiness.is_some_and(|known| known.ready >= known.end)
}

/// Пока тянут ручку, плеер рисует кадр прежнего мира. Ждать, пока досчитают новый, он не должен.
#[test]
fn a_frame_in_progress_does_not_wait_for_the_newest_world() {
    let mut stage = Stage::new();
    let clip = endless_fall(&mut stage, -300.0);
    let older = stage.plan();
    stage.set(clip, PhysicsKnob::Bounce, 90.0.into());
    let newest = stage.plan();
    assert!(look_in(&older, clip, 1.0).0.y > -300.0);
    assert!(!is_counted_whole(&newest), "сначала досчитали новый");
    // А новый никуда не делся.
    assert!(look_in(&newest, clip, 2.0).0.y > -300.0);
}

/// Брошенный мир видеокарту не занимает, но если на него снова смотрят, его досчитывают.
#[test]
fn an_abandoned_world_waits_until_somebody_looks_again() {
    let mut stage = Stage::new();
    let clip = endless_fall(&mut stage, -300.0);
    let ready_of = |plan: &PlaybackPlan| {
        let readiness = plan.bodies().unwrap().unhurried().readiness();
        readiness.map_or(Time::ZERO, |known| known.ready)
    };
    let first = stage.plan();
    look_in(&first, clip, 0.5);
    drop(first);
    stage.set(clip, PhysicsKnob::Bounce, 90.0.into());
    let second = stage.plan();
    // Начатая порция могла застать момент, когда на прежний мир ещё смотрели.
    look_in(&second, clip, 0.5);
    let peek = |stage: &mut Stage, bounce: f32| {
        stage.set(clip, PhysicsKnob::Bounce, bounce.into());
        ready_of(&stage.plan())
    };
    let left_at = peek(&mut stage, 45.0);
    look_in(&second, clip, 4.0);
    let found_at = peek(&mut stage, 45.0);
    let grown = found_at.as_secs_f64() - left_at.as_secs_f64();
    assert!(
        grown < 2.0,
        "считали без зрителей: {left_at:?} {found_at:?}"
    );
    let again = stage.plan();
    let later = found_at.as_secs_f64().max(5.0);
    assert!(look_in(&again, clip, later).0.y > -300.0);
}
