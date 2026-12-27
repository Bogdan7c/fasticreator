//! Инструменты из папки в монтаже: свой расчёт, ключи, разрезы и ветер с таймлайна.
use super::{
    particles::{assert_same, difference, sharp},
    *,
};
use crate::model::knowledge::Knowledge;
use crate::test_support::DirectEdits;
use crate::{
    model::{
        creative::EffectKind,
        ids::{ClipId, EffectId},
        keyframe::KeyframeParameter,
        physics::{ForceKind, PhysicsKnob},
        project::ClipEdge,
        shape::{Shape, ShapeKind},
    },
    test_support::folder_effect,
};
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{Pixels, gpu, read_pixels},
};
use property::{Id, KnobValue};

const FRAME: PixelSize = PixelSize {
    width: 480,
    height: 270,
};

/// Большой прямоугольник, а на нём — инструмент из папки `name`.
struct Bench {
    montage: Montage,
    clip: ClipId,
    effect: EffectId,
    renderer: FrameRenderer,
}

impl Bench {
    fn new(name: &str, at: TimeRange) -> Self {
        let mut montage = sharp();
        let frame = montage.project.settings().frame_size();
        let track = montage.project.add_track(TrackKind::Text, "Plate");
        let shape = Shape::fitting(ShapeKind::Rectangle, frame);
        let clip = montage
            .project
            .add_clip(track, ClipSpec::shape(shape, at))
            .unwrap();
        let mut style = montage.project.clip(clip).unwrap().style().clone();
        style.scale = 300.0;
        montage
            .project
            .set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
        let effect = montage
            .project
            .add_clip_effect(clip, folder_effect(name))
            .unwrap();
        Self {
            montage,
            clip,
            effect,
            renderer: FrameRenderer::new(gpu(), RenderPace::Offline),
        }
    }

    fn tune(&mut self, knob: &str, value: KnobValue) {
        let project = &mut self.montage.project;
        let own = project.clip(self.clip).unwrap().effects().instances();
        let own = own.iter().find(|own| own.id() == self.effect).unwrap();
        let settings = own.kind().settings().unwrap();
        let changed = settings.with_value(Id::new(knob).unwrap(), &value);
        let kind = EffectKind::Catalog(changed.unwrap());
        project
            .set_clip_effect_kind(self.clip, self.effect, kind)
            .unwrap();
    }

    fn blow(&mut self, turn: f32, strength: f32) {
        let project = &mut self.montage.project;
        let track = project.add_track(TrackKind::Text, "Force");
        let spec = ClipSpec::force(ForceKind::Wind, range(0.0, 9.0));
        let force = project.add_clip(track, spec).unwrap();
        let values = [
            (PhysicsKnob::Direction.id(), turn.into()),
            (PhysicsKnob::Strength.id(), strength.into()),
        ];
        project.set_physics_values(force, &values.into()).unwrap();
    }

    fn shoot(&mut self, at: f64) -> Pixels {
        let mut permits = EffectPermits::default();
        let own = self.montage.project.clip(self.clip).unwrap().effects();
        for effect in own.instances() {
            let effect = effect.kind().settings().unwrap().effect();
            permits.allow(
                effect.fingerprint(),
                media_engine::effect_cost::EffectCost::BUILT_IN,
            );
        }
        self.shoot_with(at, &permits)
    }

    fn shoot_with(&mut self, at: f64, permits: &EffectPermits) -> Pixels {
        let timeline = self.montage.build_with(permits);
        let at = to_media_time(seconds(at));
        let frame = self.renderer.render(&timeline, at, FRAME).unwrap();
        assert_eq!(frame.issues, []);
        read_pixels(&frame)
    }
}

/// Середина того, что инструмент добавил к картинке, от середины кадра по горизонтали, в долях кадра.
fn added_middle(pixels: &Pixels, plain: &Pixels) -> f64 {
    let (mut sum, mut whole) = (0.0, 0.0);
    let pairs = pixels.tight();
    let plain = plain.tight();
    for (number, (dot, bare)) in pairs.chunks(4).zip(plain.chunks(4)).enumerate() {
        let added = f64::from(dot[2].abs_diff(bare[2]));
        whole += added;
        let column = number as u32 % FRAME.width;
        sum += added * (f64::from(column) / f64::from(FRAME.width) - 0.5);
    }
    sum / whole
}

#[test]
fn a_tool_from_a_folder_lives_on_the_timeline() {
    for name in ["falling-snow", "flying-flag", "drifting-smoke"] {
        let mut bench = Bench::new(name, range(1.0, 7.0));
        if name == "falling-snow" {
            // Белый снег на белом не виден.
            bench.tune("color", KnobValue::Color([0.1, 0.1, 0.2, 1.0]));
        }
        let plain = bench.shoot_with(2.0, &EffectPermits::default());
        let one = bench.shoot(2.0);
        assert!(difference(&one, &plain) > 0.5, "{name}: виден");
        let other = bench.shoot(3.0);
        assert!(difference(&one, &other) > 0.2, "{name}: движется");
    }
}

/// Разрез, сдвиг и обрезка не сбивают часов инструмента.
#[test]
fn cutting_and_moving_leave_the_calculation_alone() {
    let mut bench = Bench::new("drifting-smoke", range(1.0, 7.0));
    let whole = bench.shoot(5.0);
    let first = bench.clip;
    let project = &mut bench.montage.project;
    let right = project.split_clip(first, seconds(3.0)).unwrap();
    bench.clip = right;
    assert_same(&bench.shoot(5.0), &whole, "после разреза");
    let project = &mut bench.montage.project;
    project
        .trim_clip(right, ClipEdge::Start, seconds(4.0))
        .unwrap();
    assert_same(&bench.shoot(5.0), &whole, "после обрезки");
    let track = project_track(&bench.montage.project, right);
    let project = &mut bench.montage.project;
    project.move_clip(right, track, seconds(10.0)).unwrap();
    assert_same(&bench.shoot(11.0), &whole, "после сдвига");
}

fn project_track(project: &Project, clip: ClipId) -> TrackId {
    let mut tracks = project.tracks().iter();
    tracks
        .find(|track| track.clip(clip).is_some())
        .unwrap()
        .id()
}

/// Ключ меняет только то, что после него, и меняет на своём месте.
#[test]
fn keys_drive_every_step() {
    let mut bench = Bench::new("drifting-smoke", range(0.0, 8.0));
    let calm = [1.5, 4.0].map(|at| bench.shoot(at));
    let knob = KeyframeParameter::Effect {
        effect: bench.effect,
        key: Id::new("density").unwrap(),
    };
    for (at, value) in [(2.0, 100.0), (2.1, 0.0)] {
        let project = &mut bench.montage.project;
        project
            .set_clip_keyframe(bench.clip, knob, seconds(at), value)
            .unwrap();
    }
    assert_same(&bench.shoot(1.5), &calm[0], "до ключа");
    assert!(
        difference(&bench.shoot(4.0), &calm[1]) > 0.5,
        "источник иссяк"
    );
}

/// Ветер, который качает траву и буквы, сносит и дым из чужой папки.
#[test]
fn the_wind_of_the_timeline_reaches_a_tool() {
    let middle = |wind: Option<f32>| {
        let mut bench = Bench::new("drifting-smoke", range(0.0, 8.0));
        if let Some(turn) = wind {
            bench.blow(turn, 45.0);
        }
        let plain = bench.shoot_with(3.0, &EffectPermits::default());
        added_middle(&bench.shoot(3.0), &plain)
    };
    let [left, calm, right] = [Some(180.0), None, Some(0.0)].map(middle);
    assert!(right > calm + 0.05, "{left} {calm} {right}");
    assert!(left < calm - 0.05, "{left} {calm} {right}");
}

/// Сколько ждать первый кадр каждого инструмента и сколько стоят остальные. Запускать с `--release -- --ignored --nocapture`.
#[test]
#[ignore = "замер, а не проверка"]
fn waiting_for_the_first_frame() {
    for name in ["falling-snow", "flying-flag", "drifting-smoke"] {
        let mut bench = Bench::new(name, range(0.0, 9.0));
        for at in [0.0, 0.033, 0.066, 0.1, 7.0, 7.033, 7.066, 0.5] {
            let started = std::time::Instant::now();
            bench.shoot(at);
            eprintln!("{name} {at}: {:?}", started.elapsed());
        }
    }
}
