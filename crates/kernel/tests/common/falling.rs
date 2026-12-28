//! Коробка, которая падает, и верёвка, которую за неё цепляют: правка, которой не обойтись без ответа физики.
use document::{
    model::{
        ids::ClipId,
        knowledge::{Knowledge, Told},
        mask::MaskVector,
        physics::{Bodies, LinkKind, Physics, PhysicsRole, Readiness, Ride, Rings, Strike},
        project::{ClipSpec, Project, TrackKind},
        shape::{Shape, ShapeKind},
        test_support_bodies::TellsRide,
        time::{Time, TimeRange},
    },
    test_support::DirectEdits,
};
use protocol::Command;
use serde_json::json;
use std::{any::Any, sync::Arc};

pub struct Falling {
    pub project: Project,
    pub rope: String,
    pub boxed: String,
}

impl Falling {
    pub fn new() -> Self {
        let mut project = Project::new(Default::default());
        let frame = project.settings().frame_size();
        let end = Time::try_from_secs_f64(4.0).unwrap();
        let mut put = |kind: ShapeKind, role: PhysicsRole| {
            let track = project.add_track(TrackKind::Text, "T");
            let timeline = TimeRange::new(Time::ZERO, end).unwrap();
            let spec = ClipSpec::shape(Shape::fitting(kind, frame), timeline);
            let clip = project.add_clip(track, spec.with_physics(Physics::new(role)));
            format!("clip:{}", clip.unwrap().value())
        };
        let boxed = put(ShapeKind::Rectangle, PhysicsRole::Solid);
        let rope = put(ShapeKind::Line, PhysicsRole::Link(LinkKind::Rope));
        Self {
            project,
            rope,
            boxed,
        }
    }

    /// Верёвку цепляют за коробку там, куда та упадёт к третьей секунде.
    pub fn hold_on(&self) -> Command {
        super::desk::command(
            "physics.grip",
            json!({
                "clip": self.rope, "end": "start", "seen_at": "3s",
                "held": { "clip": self.boxed, "place": { "x": 0.0, "y": 100.0 } },
            }),
        )
    }

    /// Физика посчитана для `document`, и коробка уехала вниз на столько точек.
    pub fn fell_by(known: &Knowledge, document: &Project, down: f32) -> Knowledge {
        let ride = Ride {
            start: MaskVector::ZERO,
            place: MaskVector::new(0.0, down),
            turn: 0.0,
        };
        known.with_bodies(document, Some(Arc::new(TellsRide(Told::Exact(Some(ride))))))
    }

    /// Физика ещё считает: есть только прошлое место.
    pub fn still_falls(known: &Knowledge, document: &Project) -> Knowledge {
        let ride = Ride {
            start: MaskVector::ZERO,
            place: MaskVector::new(0.0, 40.0),
            turn: 0.0,
        };
        known.with_bodies(document, Some(Arc::new(TellsRide(Told::Rough(ride)))))
    }
}

/// Расчёт, который падает на любом вопросе о том, где тело.
pub struct Crashes;

impl Crashes {
    pub fn known(known: &Knowledge, document: &Project) -> Knowledge {
        known.with_bodies(document, Some(Arc::new(Self)))
    }
}

impl Bodies for Crashes {
    fn ride_at(&self, _: ClipId, _: Time) -> Told<Ride> {
        panic!("расчёт упал");
    }

    fn rings_at(&self, _: ClipId, _: Time) -> Told<Rings> {
        panic!("расчёт упал");
    }

    fn ends_at(&self, _: ClipId, _: Time) -> Told<[Option<MaskVector>; 2]> {
        panic!("расчёт упал");
    }

    fn way_of(&self, _: ClipId, _: &[Time]) -> Told<Vec<Vec<MaskVector>>> {
        panic!("расчёт упал");
    }

    fn rides_of(&self, _: ClipId, _: &[Time]) -> Told<Vec<Ride>> {
        panic!("расчёт упал");
    }

    fn unhurried(&self) -> Arc<dyn Bodies> {
        Arc::new(Self)
    }

    fn stage(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }

    fn readiness(&self) -> Option<Readiness> {
        None
    }

    fn is_ready_until(&self, _: Time) -> bool {
        true
    }

    fn strikes_of(&self, _: ClipId, _: TimeRange) -> Vec<Strike> {
        Vec::new()
    }
}
