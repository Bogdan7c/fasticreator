//! Почему физику посчитали заново: сравнивают силуэты и шаги, а не правки документа.
#![allow(clippy::unwrap_used)]
use super::{
    stage_of,
    tests::{Stage, range, seconds},
    works::SolidsWorks,
};
use crate::{
    model::{
        ids::ClipId,
        physics::{Basis, PhysicsRole, Recount},
        time::Time,
    },
    music_tests::{after, wire},
};
use media_engine::test_support::gpu;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    sync::Arc,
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
