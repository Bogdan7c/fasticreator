//! Почему физику посчитали заново: сравнивают силуэты и шаги, а не правки документа.
#![allow(clippy::unwrap_used)]
use super::{
    basis::{prints_of, silhouettes},
    cast::{Films, Troupe},
    stage_of,
    tests::{Stage, range, seconds},
    works::SolidsWorks,
};
use crate::{
    model::{
        ids::ClipId,
        knowledge::{Knowledge, Told},
        physics::{Basis, Bodies, Physics, PhysicsRole, Recount},
        project::{ClipSpec, Project, TrackKind},
        shape::{Shape, ShapeKind},
        test_support_bodies::TellsRide,
        time::Time,
    },
    music_tests::{after, wire},
    plan::{PlaybackPlan, World, WorldMaker},
    test_support::DirectEdits as _,
};
use media_engine::test_support::gpu;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(20);

/// Ящик падает на пол: пол — препятствие, и лента о нём ничего не помнит.
struct Falling {
    stage: Stage,
    load: ClipId,
    floor: ClipId,
    /// Конец последнего посчитанного мира.
    end: Cell<Time>,
}

impl Falling {
    fn new() -> Self {
        let mut stage = Stage::new();
        let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
        let floor = stage.square(PhysicsRole::Obstacle, [0.0, 300.0]);
        Self {
            stage,
            load,
            floor,
            end: Cell::default(),
        }
    }

    /// Правка пола командой языка, как её сделал бы человек или программа.
    fn edit(&mut self, op: &str, mut input: Value) {
        input["clip"] = wire(self.floor).into();
        let commands = json!([{ "op": op, "input": input }]);
        self.stage.project = after(&self.stage.project, commands);
    }

    /// На чём стоит расчёт нынешнего монтажа, когда он весь готов.
    fn basis(&self) -> Basis {
        let bodies = self.stage.plan().bodies().unwrap();
        // Удары ждут весь расчёт: дальше следующему миру есть с чем себя сравнить.
        bodies.strikes_of(self.load, range(0.0, 6.0));
        // И сам мир обязан закончиться, а не только последний его удар: тогда поток расчёта разбирает его тела.
        let stage = stage_of(&bodies).unwrap();
        let started = Instant::now();
        while !stage.course().progress().is_over() {
            assert!(started.elapsed() < PATIENCE, "мир не кончается");
            std::thread::sleep(Duration::from_millis(1));
        }
        self.end.set(bodies.readiness().unwrap().end);
        bodies.basis().unwrap()
    }
}

/// Цвет препятствия физике не виден, а силуэт виден: в первом случае взято готовым всё, во втором — ничего, и назван тот, кто изменился.
#[test]
fn a_new_colour_keeps_the_fall_and_a_new_silhouette_counts_it_again() {
    let mut falling = Falling::new();
    let floor = falling.floor;
    let first = falling.basis();
    assert_eq!((first.reason, first.kept_until), (Recount::First, None));

    falling.edit(
        "shape.set",
        json!({ "values": { "fill_color": { "color": [1.0, 0.0, 0.0, 1.0] } } }),
    );
    let recoloured = falling.basis();
    assert_eq!(
        recoloured,
        Basis {
            reason: Recount::Nothing,
            kept_until: Some(falling.end.get()),
            reshaped: Vec::new(),
            edited: vec![floor],
        }
    );

    falling.edit("shape.set", json!({ "values": { "width": 900.0 } }));
    let widened = falling.basis();
    assert_eq!(
        widened,
        Basis {
            reason: Recount::Bodies,
            kept_until: None,
            reshaped: vec![floor],
            edited: vec![floor],
        }
    );

    // Сравнивают с самым свежим миром: у старых силуэт другой, и по ним пришлось бы считать заново.
    falling.edit(
        "shape.set",
        json!({ "values": { "fill_color": { "color": [0.0, 1.0, 0.0, 1.0] } } }),
    );
    assert_eq!(falling.basis().reason, Recount::Nothing);
}

/// Ленте не хватает места, и посчитанный мир собирают ещё раз ради выброшенного куска. Почему его считали, от этого не меняется.
#[test]
fn a_piece_brought_back_does_not_change_the_reason() {
    let mut falling = Falling::new();
    falling.stage.works = SolidsWorks::within(1, gpu(), Arc::new(|| {})).unwrap();
    falling.basis();
    falling.edit("shape.set", json!({ "values": { "width": 900.0 } }));
    let widened = falling.basis();
    assert_eq!(widened.reason, Recount::Bodies);
    let project = falling.stage.project.clone();
    // Другой мир вытесняет ленту этого, а отмена возвращает к нему.
    falling.edit("shape.set", json!({ "values": { "width": 700.0 } }));
    falling.basis();
    falling.stage.project = project;
    // Место тела читают с ленты, а почти вся она выброшена: ради неё мир собирают снова.
    for at in [0.5, 2.5, 4.5] {
        falling.stage.look(falling.load, at);
    }
    assert_eq!(falling.basis(), widened);
}

/// Тела те же, но с названного мига пол поехал: начало падения взято готовым.
#[test]
fn a_new_motion_keeps_what_was_before_it() {
    let mut falling = Falling::new();
    falling.basis();
    for (at, value) in [("4s", 0.0), ("5s", 30.0)] {
        falling.edit(
            "key.set",
            json!({ "knob": "rotation", "at": at, "value": value }),
        );
    }
    let moved = falling.basis();
    assert_eq!(moved.reason, Recount::Steps);
    let kept = moved.kept_until.unwrap();
    assert!(kept > Time::ZERO && kept <= seconds(4.0), "{kept:?}");
    assert_eq!(
        (moved.reshaped, moved.edited),
        (Vec::new(), vec![falling.floor])
    );
}

/// Запоминает мир, который просили посчитать, и ничего не считает.
#[derive(Default)]
struct Asked(Mutex<Option<World>>);

impl WorldMaker for Asked {
    fn bodies_of(&self, world: World) -> Arc<dyn Bodies> {
        *self.0.lock().unwrap() = Some(world);
        Arc::new(TellsRide(Told::NotReady))
    }
}

/// Тысячи предметов: каждое тело смотрят один раз. Прежде каждый предмет перебирал все тела мира, и на трёх тысячах это были девять
/// миллионов взглядов. Отпечатки при этом те же, что у перебора.
#[test]
fn thousands_of_bodies_are_looked_at_once() {
    const CROWD: usize = 3_000;
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T");
    for number in 0..CROWD {
        // Вплотную стоящие куски сошли бы за один разрезанный предмет.
        let start = number as f64 * 0.2;
        let shape = Shape::new(ShapeKind::Rectangle);
        let body = ClipSpec::shape(shape, range(start, start + 0.1));
        let body = body.with_physics(Physics::new(PhysicsRole::Solid));
        project.add_clip(track, body).unwrap();
    }
    let asked = Arc::new(Asked::default());
    PlaybackPlan::snapshot_with(&project, &Knowledge::default(), Some(asked.clone())).unwrap();
    let world = asked.0.lock().unwrap().take().unwrap();
    let cast = Troupe::of(&world).unwrap().into_cast(&Films::new());
    assert_eq!(cast.actors.len(), CROWD);

    let looks = Cell::new(0);
    let look = || looks.set(looks.get() + 1);
    let prints = prints_of(
        &cast.forms,
        CROWD,
        cast.bodies.iter().inspect(|_| look()),
        cast.strips.iter().inspect(|_| look()),
    );
    assert_eq!(looks.get(), cast.bodies.len() + cast.strips.len());
    for number in [0, CROWD / 2, CROWD - 1] {
        let own = cast.bodies.iter().filter(|body| body.actor == number);
        let alone = prints_of(&cast.forms, CROWD, own, std::iter::empty());
        assert_eq!(prints[number], alone[number]);
    }
    assert_eq!(silhouettes(&cast).len(), CROWD);
}
