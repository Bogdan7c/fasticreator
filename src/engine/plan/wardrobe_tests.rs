//! Своё значение копии от документа до готового кадра. Файлов здесь нет, поэтому всё идёт и на
//! программном Vulkan.
use crate::{
    engine::{
        automation::SoundAutomation,
        effect_permits::EffectPermits,
        plan::PlaybackPlan,
        shelves::Shelves,
        timeline::{TimelineBuilder, build_timeline},
        untouched_area,
    },
    model::{
        ids::{ClipId, CompoundId},
        keyframe::{KeyframeParameter, StyleParameter},
        outside::{OutsideValue, OutsideWhat, Socket},
        project::{
            ClipSpec, LinkPolicy, OutsideEdit, OutsideListEdit, Project, SequenceId, TrackKind,
        },
        shape::{Shape, ShapeEdit, ShapeKind, ShapeKnob},
        time::{Time, TimeRange},
    },
};
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{Pixels, gpu, read_pixels},
    time::MediaTime,
    timeline::{Level, Material, MediaSegment, Moment, PixelSize, Timeline, VisualContent},
};
use property::{Id, KnobValue};
use std::{collections::HashSet, sync::Arc};

const POSITION: KeyframeParameter = KeyframeParameter::Position;
const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);
const CANVAS: PixelSize = PixelSize {
    width: 192,
    height: 108,
};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Белый квадрат 480×480 в середине кадра, свёрнутый в графику, и её копия следом.
struct Scene {
    project: Project,
    square: ClipId,
    compound: CompoundId,
    copies: [ClipId; 2],
}

impl Scene {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Text, "");
        let mut shape = Shape::new(ShapeKind::Rectangle);
        let number = KnobValue::Number;
        shape.edit(ShapeEdit::Values(
            [
                (ShapeKnob::FillColor.id(), KnobValue::Color([1.0; 4])),
                (ShapeKnob::Width.id(), number(480.0)),
                (ShapeKnob::Height.id(), number(480.0)),
            ]
            .into(),
        ));
        let span = TimeRange::new(Time::ZERO, secs(4.0)).unwrap();
        let square = project
            .add_clip(track, ClipSpec::shape(shape, span))
            .unwrap();
        let folded = project
            .fold_into_compound(&[square], LinkPolicy::PreserveLinks)
            .unwrap();
        let first = folded.clips[0];
        let copied = project.copy_clip_fragment(&[first]).unwrap();
        let second = project
            .paste_clip_fragment(&copied, secs(4.0), LinkPolicy::PreserveLinks)
            .unwrap()[0];
        let mut scene = Self {
            project,
            square,
            compound: folded.compound,
            copies: [first, second],
        };
        scene.project.tie_together();
        scene
    }

    fn show(&mut self, parameter: KeyframeParameter) -> Id {
        let what = OutsideWhat::Knob(parameter);
        let clip = self.square;
        self.project
            .edit_outside_list(self.compound, OutsideListEdit::Show(Socket { clip, what }))
            .unwrap();
        self.project.tie_together();
        self.project.face_of(self.compound).last().unwrap().id
    }

    fn put(&mut self, copy: usize, id: Id, value: KnobValue) {
        let edit = OutsideEdit::Put(vec![(id, OutsideValue::Knob(value))]);
        self.project.edit_outside(self.copies[copy], edit).unwrap();
        self.project.tie_together();
    }

    /// Квадрат едет слева направо за четыре секунды копии: ключи стоят на ней самой.
    fn slide(&mut self, copy: usize, id: Id) {
        for (at, x) in [(0.0, -700.0), (4.0, 700.0)] {
            let place = KnobValue::Vector2([x, 0.0]);
            let knob = KeyframeParameter::Outside(id);
            self.project
                .set_clip_keyframe(self.copies[copy], knob, secs(at), place)
                .unwrap();
        }
        self.project.tie_together();
    }

    fn timeline(&self) -> Timeline {
        timeline_of(&self.project)
    }

    /// Светлые места по горизонтали через середину кадра, в долях ширины.
    fn bright(&self, at: f64) -> Vec<f64> {
        bright(&shoot(&self.timeline(), at))
    }
}

fn timeline_of(project: &Project) -> Timeline {
    let plan = PlaybackPlan::snapshot(project).unwrap();
    build_timeline(
        &plan,
        &HashSet::new(),
        &SoundAutomation::default(),
        &Shelves::within("/nonexistent"),
        &EffectPermits::default(),
    )
}

fn shoot(timeline: &Timeline, at: f64) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let at = MediaTime::from_secs_f64(at);
    let frame = renderer.render(timeline, at, CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

fn bright(pixels: &Pixels) -> Vec<f64> {
    let places = (0..40).map(|place| (f64::from(place) + 0.5) / 40.0);
    places
        .filter(|across| pixels.at(*across, 0.5)[0] > 128)
        .collect()
}

fn middle_of(places: &[f64]) -> f64 {
    places.iter().sum::<f64>() / places.len() as f64
}

/// Своё место у одной копии другую не трогает, и рамка выделения стоит там же, где картинка.
#[test]
fn a_copy_is_drawn_with_its_own_values() {
    let mut scene = Scene::new();
    let place = scene.show(POSITION);
    scene.put(1, place, KnobValue::Vector2([480.0, 0.0]));
    let [first, second] = [1.0, 5.0].map(|at| middle_of(&scene.bright(at)));
    assert!((first - 0.5).abs() < 0.03, "первая копия уехала: {first}");
    assert!(
        (second - 0.75).abs() < 0.03,
        "вторая копия не уехала: {second}"
    );
    let clip = scene.project.clip(scene.copies[1]).unwrap();
    let area = untouched_area(&scene.project, clip, secs(5.0)).unwrap();
    assert!((area.center.x - 480.0).abs() < 2.0, "{area:?}");
}

/// Ключи снаружи идут по часам копии: на стоп-кадре графики они всё равно движутся.
#[test]
fn keys_outside_run_by_the_clock_of_the_copy() {
    let mut scene = Scene::new();
    let place = scene.show(POSITION);
    scene.slide(1, place);
    let along = |scene: &Scene| [4.5, 6.0, 7.5].map(|at| middle_of(&scene.bright(at)));
    let [early, half, late] = along(&scene);
    assert!(early < 0.35 && (half - 0.5).abs() < 0.03 && late > 0.65);
    assert!((middle_of(&scene.bright(1.0)) - 0.5).abs() < 0.03);
    // Та же картина внутри ещё одной графики: часов снаружи становится двое.
    let folded = scene
        .project
        .fold_into_compound(&scene.copies, LinkPolicy::PreserveLinks)
        .unwrap();
    assert_eq!(folded.clips.len(), 1);
    scene.project.tie_together();
    let nested = along(&scene);
    for (nested, own) in nested.iter().zip([early, half, late]) {
        assert!((nested - own).abs() < 0.03, "{nested} вместо {own}");
    }
}

/// Ручка вложенной графики, вынесенная до самого верха, движется ключами верхней копии.
#[test]
fn a_knob_shown_through_two_graphics_moves() {
    let mut scene = Scene::new();
    let place = scene.show(POSITION);
    let folded = scene
        .project
        .fold_into_compound(&scene.copies, LinkPolicy::PreserveLinks)
        .unwrap();
    scene.project.tie_together();
    let (outer, clip) = (folded.clips[0], scene.copies[0]);
    let what = OutsideWhat::Knob(KeyframeParameter::Outside(place));
    scene
        .project
        .edit_outside_list(
            folded.compound,
            OutsideListEdit::Show(Socket { clip, what }),
        )
        .unwrap();
    scene.project.tie_together();
    let top = scene.project.face_of(folded.compound)[0].id;
    for (at, x) in [(0.0, -700.0), (4.0, 700.0)] {
        let value = KnobValue::Vector2([x, 0.0]);
        scene
            .project
            .set_clip_keyframe(outer, KeyframeParameter::Outside(top), secs(at), value)
            .unwrap();
    }
    scene.project.tie_together();
    let [early, late] = [0.5, 3.5].map(|at| middle_of(&scene.bright(at)));
    assert!(early < 0.35 && late > 0.65, "{early} и {late}");
    // Вторая копия внутри стоит как стояла.
    assert!((middle_of(&scene.bright(5.0)) - 0.5).abs() < 0.03);
}

/// Деталь, которую двигают снаружи, смазывается так же, как своими ключами.
#[test]
fn a_part_driven_from_outside_is_blurred() {
    let mut scene = Scene::new();
    let place = scene.show(POSITION);
    scene.slide(1, place);
    let timeline = scene.timeline();
    let mut clips = timeline.visual_tracks.iter().flat_map(|track| &track.clips);
    let copy = clips
        .find(|clip| clip.id == scene.copies[1].value())
        .unwrap();
    let VisualContent::Media(MediaSegment {
        material: Material::Montage(inside),
        ..
    }) = &copy.content
    else {
        panic!("копия графики показывает монтаж")
    };
    let mut parts = inside.visual_tracks.iter().flat_map(|track| &track.clips);
    assert!(parts.next().unwrap().shutter.is_some());
}

/// Пока копию не трогают, движок продолжает её содержимое с того же места, а правка одной копии не
/// пересобирает другую.
#[test]
fn untouched_copies_keep_their_content() {
    let mut scene = Scene::new();
    let opacity = scene.show(OPACITY);
    scene.put(0, opacity, KnobValue::Number(50.0));
    scene.put(1, opacity, KnobValue::Number(30.0));
    let mut builder = TimelineBuilder::default();
    let automation = Arc::new(SoundAutomation::default());
    let mut insides = |project: &Project| {
        let plan = Arc::new(PlaybackPlan::snapshot(project).unwrap());
        let permits = EffectPermits::default();
        let shelves = Shelves::within("/nonexistent");
        let timeline = builder.build(&plan, &HashSet::new(), &automation, &shelves, &permits);
        let clips = timeline.visual_tracks.iter().flat_map(|track| &track.clips);
        let insides = clips.map(|clip| match &clip.content {
            VisualContent::Media(MediaSegment {
                material: Material::Montage(inside),
                ..
            }) => inside.clone(),
            _ => panic!("здесь только графика"),
        });
        insides.collect::<Vec<_>>()
    };
    let before = insides(&scene.project);
    let same = insides(&scene.project);
    assert!((0..2).all(|copy| Arc::ptr_eq(&before[copy], &same[copy])));
    scene.put(1, opacity, KnobValue::Number(70.0));
    let after = insides(&scene.project);
    assert!(Arc::ptr_eq(&before[0], &after[0]));
    assert!(!Arc::ptr_eq(&before[1], &after[1]));
    // Правка внутри меняет обе.
    let square = scene.square;
    scene
        .project
        .enter_sequence(SequenceId::Compound(scene.compound))
        .unwrap();
    scene
        .project
        .set_clip_keyframe(square, StyleParameter::Rotation.into(), secs(0.0), 45.0)
        .unwrap();
    scene.project.enter_sequence(SequenceId::Root).unwrap();
    scene.project.tie_together();
    let changed = insides(&scene.project);
    assert!((0..2).all(|copy| !Arc::ptr_eq(&after[copy], &changed[copy])));
}

/// Сколько стоят сто копий со своими значениями: собрать показ после правки и спросить один кадр.
/// Запускать в сборке с оптимизацией: `cargo test --release -- --ignored --nocapture hundred_copies`.
#[test]
#[ignore = "замер времени, а не проверка"]
fn hundred_copies_are_measured() {
    let mut scene = Scene::new();
    let place = scene.show(POSITION);
    let copied = scene
        .project
        .copy_clip_fragment(&[scene.copies[0]])
        .unwrap();
    for copy in 0..100 {
        let at = secs(8.0 + 4.0 * f64::from(copy));
        let pasted = scene
            .project
            .paste_clip_fragment(&copied, at, LinkPolicy::PreserveLinks)
            .unwrap();
        scene.copies[0] = pasted[0];
        scene.project.tie_together();
        if copy % 2 == 0 {
            scene.slide(0, place);
        } else {
            scene.put(0, place, KnobValue::Vector2([copy as f32, 0.0]));
        }
    }
    let timed = |name: &str, work: &mut dyn FnMut()| {
        let started = std::time::Instant::now();
        for _ in 0..20 {
            work();
        }
        println!("{name}: {:?}", started.elapsed() / 20);
    };
    timed("порядок после правки", &mut || {
        scene.project.tie_together()
    });
    let mut plan = None;
    timed("снимок", &mut || {
        plan = Some(Arc::new(PlaybackPlan::snapshot(&scene.project).unwrap()));
    });
    let plan = plan.unwrap();
    let automation = Arc::new(SoundAutomation::default());
    let (shelves, permits) = (Shelves::within("/nonexistent"), EffectPermits::default());
    let mut builder = TimelineBuilder::default();
    let mut timeline = None;
    timed("сборка показа", &mut || {
        let built = builder.build(&plan, &HashSet::new(), &automation, &shelves, &permits);
        timeline = Some(built);
    });
    let clips = plan.every_montage().flat_map(|montage| montage.clips());
    let mut moving = clips.filter(|clip| clip.changes_from_outside());
    let clip = moving.next().unwrap();
    let mut tick = 0;
    timed(
        "переодеть на новый момент",
        &mut || {
            tick += 1;
            let level = Level {
                at: MediaTime::from_ticks(tick * 1000),
                frame: MediaTime::from_ticks(1),
            };
            let above = [level];
            let moment = Moment::inside(MediaTime::ZERO, &above, 0.0);
            assert_eq!(clip.worn_at(moment).id(), clip.id());
        },
    );
}
