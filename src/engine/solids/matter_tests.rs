//! Вода, песок и снег от документа до кадра.
#![allow(clippy::unwrap_used)]
use super::{
    picture_tests::VIEW,
    stage_of,
    tests::{Stage, choice, range, seconds, stock},
};
use crate::engine::plan::{PlaybackPlan, Purpose};
use crate::model::knowledge::Knowledge;
use crate::model::{
    ids::ClipId,
    keyframe::KeyframeParameter,
    mask::MaskVector,
    physics::{MatterKind, Physics, PhysicsKnob as Knob, PhysicsRole},
    project::{ClipSpec, LinkPolicy},
    shape::{Shape, ShapeKind, ShapeKnob},
};
use crate::test_support::DirectEdits;
use media_engine::test_support::Pixels;
use property::KnobValue;

impl Stage {
    fn matter(&mut self, kind: MatterKind, place: [f32; 2]) -> ClipId {
        let frame = self.project.settings().frame_size();
        self.put(ClipSpec::matter(kind, frame, range(0.0, 6.0)), place)
    }

    /// Коробка вещества, полная с самого начала.
    fn heap(&mut self, kind: MatterKind, place: [f32; 2], sides: [f32; 2]) -> ClipId {
        let heap = self.matter(kind, place);
        self.set(heap, Knob::ComesFrom, choice("box"));
        self.set(heap, Knob::BoxSides, KnobValue::Vector2(sides));
        heap
    }

    fn block(&mut self, role: PhysicsRole, place: [f32; 2], [width, height]: [f32; 2]) -> ClipId {
        let block = self.square(role, place);
        self.restyle(block, |style| {
            style.set_uniform_scale(false);
            style.set_scale_axes(width, height);
        });
        block
    }

    /// Стакан из трёх стенок: внутри 400 на 300, дно на `bottom`.
    fn glass(&mut self, bottom: f32) {
        let wall = PhysicsRole::Obstacle;
        self.block(wall, [-210.0, bottom - 150.0], [20.0, 320.0]);
        self.block(wall, [210.0, bottom - 150.0], [20.0, 320.0]);
        self.block(wall, [0.0, bottom + 10.0], [440.0, 20.0]);
    }

    /// Сколько крупинок у клипа к этому моменту и отпечаток их мест.
    fn flow(&self, clip: ClipId, at: f64) -> (usize, u64) {
        let whole = stage_of(&self.plan().bodies().unwrap()).unwrap();
        let flow = whole.flow_at(clip, seconds(at)).unwrap();
        (flow.grains, flow.print)
    }
}

/// Точка кадра от его середины, как в документе.
pub(super) fn seen(pixels: &Pixels, [x, y]: [f64; 2]) -> [u8; 3] {
    pixels.at(x / 1920.0 + 0.5, y / 1080.0 + 0.5)
}

/// Вода синяя: синего в ней вдвое больше, чем красного.
fn is_water(pixels: &Pixels, at: [f64; 2]) -> bool {
    let [red, _, blue] = seen(pixels, at);
    blue > 90 && blue / 2 > red
}

/// Самая высокая точка столбца, с которой ниже идёт одна вода.
fn top_of(
    pixels: &Pixels,
    x: f64,
    bottom: i32,
    is_there: impl Fn(&Pixels, [f64; 2]) -> bool,
) -> i32 {
    let mut rows = (-540..bottom).rev();
    rows.find(|y| !is_there(pixels, [x, f64::from(*y)]))
        .unwrap_or(-540)
}

/// Струя наполняет стакан, вода не вытекает, а брошенная плашка плавает в ней наполовину.
#[test]
fn a_stream_fills_a_glass_and_a_plate_floats() {
    let mut stage = Stage::new();
    stage.glass(400.0);
    let water = stage.matter(MatterKind::Water, [-60.0, -300.0]);
    stage.set(water, Knob::JetWidth, 100.0.into());
    stage.set(water, Knob::JetSpeed, 400.0.into());
    stage.set(water, Knob::Foam, 0.0.into());
    stage.set(water, Knob::Splash, 0.0.into());
    // Кран закрывают на второй секунде: налито 80 000 квадратных точек, это 200 точек высоты.
    let flow = crate::model::keyframe::KeyframeParameter::Physics(Knob::Flow.id());
    for (at, open) in [(1.99, 100.0), (2.0, 0.0)] {
        stage
            .project
            .set_clip_keyframe(water, flow, seconds(at), KnobValue::Number(open))
            .unwrap();
    }
    let plate = stage.block(PhysicsRole::Solid, [100.0, -100.0], [120.0, 60.0]);
    let pouring = stage.shoot(1.0);
    assert!(is_water(&pouring, [-60.0, -200.0]), "струя");
    let after = stage.shoot(5.8);
    assert!(!is_water(&after, [-60.0, -200.0]), "кран закрыт");
    let level = top_of(&after, -150.0, 395, is_water);
    assert!((level - 200).abs() < 25, "уровень {level}");
    for x in [-300.0, 300.0] {
        for y in [250.0, 430.0, 530.0] {
            assert!(!is_water(&after, [x, y]), "вытекло в {x} {y}");
        }
    }
    let floats = stage.look(plate, 5.8).0;
    assert!(
        (f64::from(level) - f64::from(floats.y)).abs() < 25.0,
        "плашка на {floats:?}, вода на {level}"
    );
}

/// Предмет без всякой физики наполняется изнутри до своего уровня, а когда он качается, вода остаётся в нём.
#[test]
fn an_object_fills_like_a_vessel() {
    let mut stage = Stage::new();
    let ball = ClipSpec::shape(Shape::new(ShapeKind::Ellipse), range(0.0, 6.0));
    let ball = stage.put(ball, [0.0, 0.0]);
    stage.restyle(ball, |style| style.set_scale_axes(150.0, 150.0));
    let water = stage.matter(MatterKind::Water, [700.0, 0.0]);
    stage.set(water, Knob::ComesFrom, choice("fills"));
    stage.set(water, Knob::FillLevel, 50.0.into());
    stage.set(water, Knob::Foam, 0.0.into());
    assert_eq!(stage.flow(water, 5.0).0, 0, "предмет ещё не выбран");
    stage.project.set_matter_object(water, Some(ball)).unwrap();
    // Самого предмета на картинке нет: форму он даёт и выключенный.
    let clips = [ball];
    let hide = stage
        .project
        .set_clips_enabled(&clips, false, LinkPolicy::IgnoreLinks);
    hide.unwrap();
    let half = stage.shoot(1.0);
    let full = stage.shoot(4.0);
    let level = |pixels: &Pixels, bottom: i32| top_of(pixels, 0.0, bottom, is_water);
    let area = crate::engine::visible_area(
        &stage.project,
        stage.project.clip(ball).unwrap(),
        seconds(1.0),
        &Knowledge::default(),
    );
    let radius = area.unwrap().size.y / 2.0 * 1.5;
    let bottom = radius as i32 - 8;
    let (first, last) = (level(&half, bottom), level(&full, bottom));
    assert!(last.abs() < 20, "середина круга: {last}, радиус {radius}");
    assert!(first > last + radius as i32 / 5, "на полпути {first}");
    for at in [
        [0.0, f64::from(radius) + 14.0],
        [f64::from(radius) + 14.0, 0.0],
    ] {
        assert!(!is_water(&full, at), "снаружи {at:?}");
    }
}

/// Фигуру из одной обводки наполняют внутри, а вода из сосуда не выходит за край предмета даже на точку.
#[test]
fn a_hollow_shape_fills_inside_and_water_keeps_to_the_edge() {
    let mut stage = Stage::new();
    let mut ring = Shape::new(ShapeKind::Ellipse);
    let ids = [ShapeKnob::Fill, ShapeKnob::Outline, ShapeKnob::OutlineWidth].map(ShapeKnob::id);
    ring.set_constant(ids[0], &choice("none"));
    ring.set_constant(ids[1], &KnobValue::Flag(true));
    ring.set_constant(ids[2], &KnobValue::Number(20.0));
    let ring = stage.put(ClipSpec::shape(ring, range(0.0, 6.0)), [-400.0, 0.0]);
    stage.restyle(ring, |style| style.set_scale_axes(200.0, 200.0));
    let square = stage.put(
        ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range(0.0, 6.0)),
        [400.0, 0.0],
    );
    stage.restyle(square, |style| style.set_scale_axes(200.0, 200.0));
    for (object, level) in [(ring, 100.0), (square, 60.0)] {
        let water = stage.matter(MatterKind::Water, [0.0, 0.0]);
        stage.set(water, Knob::ComesFrom, choice("fills"));
        stage.set(water, Knob::FillLevel, level.into());
        stage.set(water, Knob::FillTime, 1.0.into());
        stage
            .project
            .set_matter_object(water, Some(object))
            .unwrap();
    }
    // Сам прямоугольник закрывал бы воду: она лежит дорожкой ниже.
    let hidden = [square];
    let hide = stage
        .project
        .set_clips_enabled(&hidden, false, LinkPolicy::IgnoreLinks);
    hide.unwrap();
    let after = stage.shoot(4.0);
    assert!(is_water(&after, [-400.0, 0.0]), "кольцо наполнено");
    // Прямоугольник 480 на 270 увеличен вдвое.
    let (right, bottom) = (400.0 + 480.0, 270.0);
    for step in 0..40 {
        let y = bottom - 4.0 - f64::from(step) * 6.0;
        assert!(is_water(&after, [right - 4.0, y]), "у края сухо на {y}");
        assert!(!is_water(&after, [right + 3.0, y]), "вылезла на {y}");
        let x = right - 4.0 - f64::from(step) * 10.0;
        assert!(is_water(&after, [x, bottom - 4.0]), "у дна сухо на {x}");
        assert!(!is_water(&after, [x, bottom + 3.0]), "протекла на {x}");
    }
}

/// Песок лежит кучей, вода растекается, а желе остаётся кубиком.
#[test]
fn each_kind_behaves_its_own_way() {
    let width_of = |kind: MatterKind| {
        let mut stage = Stage::new();
        let heap = stage.heap(kind, [0.0, 340.0], [300.0, 400.0]);
        stage.set(heap, Knob::Tint, KnobValue::Color([1.0; 4]));
        stage.set(heap, Knob::Shine, 0.0.into());
        stage.set(heap, Knob::Mottled, 0.0.into());
        let after = stage.shoot(4.0);
        let is_lit = |x: &i32| seen(&after, [f64::from(*x), 525.0])[0] > 120;
        let lit = (-950..950).step_by(4).filter(is_lit).count() * 4;
        let height = 540 - top_of(&after, 0.0, 530, |pixels, at| seen(pixels, at)[0] > 120);
        (lit, height)
    };
    let (water, water_high) = width_of(MatterKind::Water);
    let (sand, sand_high) = width_of(MatterKind::Sand);
    let (jelly, jelly_high) = width_of(MatterKind::Jelly);
    assert!(water > 1700 && water_high < 90, "вода {water} {water_high}");
    assert!(
        (450..1500).contains(&sand) && sand_high > 110,
        "песок {sand} {sand_high}"
    );
    assert!(
        (290..420).contains(&jelly) && jelly_high > 300,
        "желе {jelly} {jelly_high}"
    );
}

/// Звезда рассыпается песком: он появляется ровно там, где она стояла, и падает.
#[test]
fn an_object_turns_into_sand() {
    let mut stage = Stage::new();
    let star = ClipSpec::shape(Shape::new(ShapeKind::Star), range(0.0, 6.0));
    let star = stage.put(star, [0.0, -200.0]);
    let sand = stage.matter(MatterKind::Sand, [800.0, 0.0]);
    let whole = stage.shoot(0.0);
    stage.set(sand, Knob::ComesFrom, choice("object"));
    stage.project.set_matter_object(sand, Some(star)).unwrap();
    let hide = [star];
    let hide = stage
        .project
        .set_clips_enabled(&hide, false, LinkPolicy::IgnoreLinks);
    hide.unwrap();
    let born = stage.shoot(1.0 / 60.0);
    let (mut same, mut all) = (0, 0);
    for y in (-540..200).step_by(12) {
        for x in (-400..400).step_by(12) {
            let at = [f64::from(x), f64::from(y)];
            let is_there = |pixels: &Pixels| seen(pixels, at)[0] > 90;
            all += usize::from(is_there(&whole));
            same += usize::from(is_there(&whole) && is_there(&born));
        }
    }
    assert!(all > 50 && same * 100 > all * 85, "{same} из {all}");
    let after = stage.shoot(4.0);
    assert!(seen(&after, [0.0, 520.0])[0] > 90 && seen(&after, [0.0, -200.0])[0] < 30);
}

/// Каждая ручка меняет кадр, а цвет не меняет расчёта.
#[test]
fn every_knob_reaches_the_frame() {
    let scene = |change: &dyn Fn(&mut Stage, ClipId), kind: MatterKind, from: &str| {
        let mut stage = Stage::new();
        stage.block(PhysicsRole::Obstacle, [0.0, 350.0], [300.0, 40.0]);
        let own = stage.matter(kind, [40.0, -200.0]);
        stage.set(own, Knob::ComesFrom, choice(from));
        change(&mut stage, own);
        let pixels = stage.shoot(1.6);
        let all = (0..VIEW.height)
            .step_by(3)
            .flat_map(|y| (0..VIEW.width).step_by(3).map(move |x| [x, y]));
        let place = |at: u32, side: u32| (f64::from(at) + 0.5) / f64::from(side);
        let all = all.map(|[x, y]| pixels.at(place(x, VIEW.width), place(y, VIEW.height)));
        (all.collect::<Vec<_>>(), stage.flow(own, 1.6).1)
    };
    /// Вещество, источник и ручки с другими значениями.
    type Case = (MatterKind, &'static str, &'static [(Knob, f32)]);
    let cases: [Case; 4] = [
        (
            MatterKind::Water,
            "stream",
            &[
                (Knob::Flow, 40.0),
                (Knob::Thickness, 5000.0),
                (Knob::Splash, 0.0),
                (Knob::JetWidth, 200.0),
                (Knob::JetSpeed, 1500.0),
                (Knob::Aim, 20.0),
                (Knob::Shine, 0.0),
                (Knob::Foam, 100.0),
                (Knob::Density, 20.0),
                (Knob::Detail, 48.0),
                (Knob::Pattern, 9.0),
            ],
        ),
        (
            MatterKind::Sand,
            "box",
            &[
                (Knob::Slope, 0.0),
                (Knob::Grip, 0.0),
                (Knob::Mottled, 0.0),
                (Knob::GrainSize, 60.0),
            ],
        ),
        (MatterKind::Jelly, "box", &[(Knob::Firmness, 150.0)]),
        (MatterKind::Snow, "box", &[(Knob::Firmness, 150.0)]),
    ];
    let looks = [
        Knob::Shine,
        Knob::Foam,
        Knob::Mottled,
        Knob::GrainSize,
        Knob::Tint,
    ];
    for (kind, from, knobs) in cases {
        let usual = scene(&|_, _| {}, kind, from);
        for (knob, value) in knobs {
            let own = scene(
                &|stage, own| stage.set(own, *knob, (*value).into()),
                kind,
                from,
            );
            assert!(
                own.0 != usual.0,
                "{kind:?} {knob:?} ничего не меняет на кадре"
            );
            let same = own.1 == usual.1;
            assert_eq!(same, looks.contains(knob), "{kind:?} {knob:?}: расчёт");
        }
    }
    let usual = scene(&|_, _| {}, MatterKind::Water, "stream");
    let red = KnobValue::Color([1.0, 0.0, 0.0, 1.0]);
    let red = scene(
        &|stage, own| stage.set(own, Knob::Tint, red.clone()),
        MatterKind::Water,
        "stream",
    );
    assert!(red.0 != usual.0 && red.1 == usual.1);
}

/// Готовое вещество видно с первого же кадра клипа, где бы клип ни начинался: на склейке с титром не мигнёт пустота.
/// А струя в первом кадре только открывается.
#[test]
fn ready_matter_is_there_in_the_very_first_frame() {
    // Второе начало не попадает на шаг расчёта.
    for start in [0.0, 1.01] {
        let mut stage = Stage::new();
        let frame = stage.project.settings().frame_size();
        let mut put = |x: f32, from: &str| {
            let spec = ClipSpec::matter(MatterKind::Sand, frame, range(start, 4.0));
            let own = stage.put(spec, [x, 0.0]);
            stage.set(own, Knob::ComesFrom, choice(from));
            stage.set(own, Knob::BoxSides, KnobValue::Vector2([200.0, 200.0]));
        };
        put(-400.0, "box");
        put(400.0, "stream");
        let first = stage.shoot(start);
        assert!(seen(&first, [-400.0, 0.0])[0] > 90, "пусто на {start}");
        assert!(
            seen(&first, [400.0, 40.0])[0] < 30,
            "струя готова на {start}"
        );
        if start > 0.0 {
            assert!(seen(&stage.shoot(start - 0.02), [-400.0, 0.0])[0] < 30);
        }
    }
}

/// Предмет, который кончился там, где начался песок, рассыпается с того места, до которого доехал.
#[test]
fn an_object_crumbles_from_where_it_stopped() {
    let mut stage = Stage::new();
    let star = ClipSpec::shape(Shape::new(ShapeKind::Star), range(0.0, 1.0));
    let star = stage.put(star, [-500.0, 0.0]);
    for (at, x) in [(0.0, -500.0), (1.0, 300.0)] {
        let place = KeyframeParameter::Position;
        let spot = MaskVector::new(x, 0.0);
        let own = &mut stage.project;
        own.set_clip_keyframe(star, place, seconds(at), spot)
            .unwrap();
    }
    let frame = stage.project.settings().frame_size();
    let sand = ClipSpec::matter(MatterKind::Sand, frame, range(1.0, 4.0));
    let sand = stage.put(sand, [0.0, 0.0]);
    stage.set(sand, Knob::ComesFrom, choice("object"));
    stage.project.set_matter_object(sand, Some(star)).unwrap();
    let born = stage.shoot(1.0);
    let [there, left_behind] = [300.0, -500.0].map(|x| seen(&born, [x, 0.0])[0] > 90);
    assert!(there && !left_behind, "{there} {left_behind}");
}

/// Черновик виден только на монтаже: он считает меньше крупинок, а экспорт остаётся чистовым.
#[test]
fn a_draft_is_only_for_editing() {
    let grains = |quality: &str, purpose: Purpose| {
        let mut stage = Stage::new();
        let heap = stage.heap(MatterKind::Water, [0.0, 0.0], [600.0, 300.0]);
        stage.set(heap, Knob::WhileEditing, choice(quality));
        let stock = crate::engine::solids::Stock { purpose, ..stock() };
        let maker = stage.works.maker(stock);
        let plan = PlaybackPlan::snapshot_with(&stage.project, &Knowledge::default(), Some(maker))
            .unwrap();
        let whole = stage_of(&plan.bodies().unwrap()).unwrap();
        whole.flow_at(heap, seconds(0.5)).unwrap().grains
    };
    let whole = grains("final", Purpose::Final);
    assert_eq!(grains("final", Purpose::Editing), whole);
    assert_eq!(grains("draft", Purpose::Final), whole);
    let draft = grains("draft", Purpose::Editing);
    assert!(draft * 3 < whole && draft * 5 > whole, "{draft} из {whole}");
}

/// Тяжёлое давит снег и глину, и след остаётся после того, как предмет убрали. Вода же затягивается.
#[test]
fn a_dent_stays_in_snow_and_clay_but_not_in_water() {
    let middle_and_side = |kind: MatterKind| {
        let mut stage = Stage::new();
        let heap = stage.heap(kind, [0.0, 390.0], [1000.0, 300.0]);
        stage.set(heap, Knob::Tint, KnobValue::Color([1.0, 1.0, 1.0, 1.0]));
        let weight = stage.block(PhysicsRole::Solid, [0.0, 0.0], [240.0, 240.0]);
        stage.set(weight, Knob::Density, 8.0.into());
        // Через две секунды груза уже нет.
        let rest = stage.project.split_clip(weight, seconds(2.0)).unwrap();
        stage.project.delete_clip(rest).unwrap();
        let frame = stage.shoot(4.0);
        let is_there = |pixels: &Pixels, at| seen(pixels, at)[0] > 60;
        [0.0, 200.0].map(|x| top_of(&frame, x, 520, is_there))
    };
    for kind in [MatterKind::Snow, MatterKind::Clay] {
        let [dent, side] = middle_and_side(kind);
        assert!(dent > side + 12, "{kind:?}: яма {dent}, рядом {side}");
    }
    let [middle, side] = middle_and_side(MatterKind::Water);
    assert!((middle - side).abs() < 25, "вода {middle} и {side}");
}

/// Вещество пропускает того, с кем ему запретили сталкиваться.
#[test]
fn matter_passes_through_the_named_one() {
    let lands_on = |is_named: bool| {
        let mut stage = Stage::new();
        let shelf = stage.block(PhysicsRole::Obstacle, [0.0, 200.0], [900.0, 40.0]);
        let sand = stage.heap(MatterKind::Sand, [0.0, 0.0], [300.0, 200.0]);
        if is_named {
            stage.set(sand, Knob::Meets, choice("except"));
            stage.project.toggle_physics_name(sand, shelf).unwrap();
        }
        let frame = stage.shoot(2.0);
        [150.0, 500.0].map(|y| seen(&frame, [0.0, y])[0] > 90)
    };
    assert_eq!(lands_on(false), [true, false]);
    assert_eq!(lands_on(true), [false, true]);
}

/// Разрезанный клип льётся дальше, как целый, а после конца клипа вещества нет.
#[test]
fn a_cut_keeps_flowing_and_the_end_dries_up() {
    let mut stage = Stage::new();
    let water = stage.matter(MatterKind::Water, [0.0, -200.0]);
    let whole = stage.shoot(3.0);
    let (count, _) = stage.flow(water, 3.0);
    let rest = stage.project.split_clip(water, seconds(2.0)).unwrap();
    assert_eq!(stage.flow(rest, 3.0).0, count);
    let cut = stage.shoot(3.0);
    for y in (-540..540).step_by(20) {
        for x in (-960..960).step_by(20) {
            let at = [f64::from(x), f64::from(y)];
            assert_eq!(seen(&whole, at), seen(&cut, at), "{at:?}");
        }
    }
    // Вода поддерживает плашку, пока её клип не кончился.
    let mut stage = Stage::new();
    stage.glass(400.0);
    let pool = stage.heap(MatterKind::Water, [0.0, 280.0], [380.0, 200.0]);
    let plate = stage.block(PhysicsRole::Solid, [0.0, 100.0], [120.0, 60.0]);
    let rest = stage.project.split_clip(pool, seconds(3.0)).unwrap();
    stage.project.delete_clip(rest).unwrap();
    assert!(stage.look(plate, 2.9).0.y < 260.0);
    assert!(stage.look(plate, 5.0).0.y > 355.0);
}

pub(super) fn save(path: &std::path::Path, pixels: &Pixels) {
    let mut bytes = format!("P6 {} {} 255\n", VIEW.width, VIEW.height).into_bytes();
    for y in 0..VIEW.height {
        for x in 0..VIEW.width {
            let place = |at: u32, side: u32| (f64::from(at) + 0.5) / f64::from(side);
            bytes.extend(pixels.at(place(x, VIEW.width), place(y, VIEW.height)));
        }
    }
    std::fs::write(path, bytes).unwrap();
}

/// Кадры сцен крупно: смотреть глазами. `MATTER_FRAMES=папка cargo test … matter_scenes -- --ignored`
#[test]
#[ignore = "рисует картинки, а не проверяет"]
fn matter_scenes() {
    let folder = std::path::PathBuf::from(std::env::var("MATTER_FRAMES").unwrap());
    let save = |name: String, pixels: &Pixels| save(&folder.join(name), pixels);
    for kind in MatterKind::ALL {
        let mut stage = Stage::new();
        stage.matter(kind, [0.0, -410.0]);
        for at in [60, 100, 160, 300] {
            save(
                format!("jet-{}-{at}.ppm", kind.label()),
                &stage.shoot(f64::from(at) / 100.0),
            );
        }
        let mut stage = Stage::new();
        stage.heap(kind, [0.0, 340.0], [300.0, 400.0]);
        for at in [30, 60, 100, 400] {
            save(
                format!("heap-{}-{at}.ppm", kind.label()),
                &stage.shoot(f64::from(at) / 100.0),
            );
        }
        let mut stage = Stage::new();
        stage.glass(420.0);
        let stream = stage.matter(kind, [-60.0, -350.0]);
        stage.set(stream, Knob::JetWidth, 120.0.into());
        stage.block(PhysicsRole::Solid, [100.0, -250.0], [120.0, 60.0]);
        let ball = ClipSpec::shape(Shape::new(ShapeKind::Ellipse), range(0.0, 6.0));
        let ball = ball.with_physics(Physics::new(PhysicsRole::Obstacle));
        let ball = stage.put(ball, [-600.0, 100.0]);
        stage.restyle(ball, |style| style.set_scale_axes(60.0, 60.0));
        let heap = stage.heap(kind, [-600.0, -300.0], [300.0, 200.0]);
        stage.set(heap, Knob::Pattern, 3.0.into());
        let title = stage.title("LIQUID", [600.0, -100.0]);
        stage.set(title, Knob::Acts, choice("obstacle"));
        stage.restyle(title, |style| style.set_scale_axes(160.0, 160.0));
        let own = stage.matter(kind, [0.0, 0.0]);
        stage.set(own, Knob::ComesFrom, choice("fills"));
        stage.project.set_matter_object(own, Some(title)).unwrap();
        for at in [50, 120, 250, 500] {
            save(
                format!("scene-{}-{at}.ppm", kind.label()),
                &stage.shoot(f64::from(at) / 100.0),
            );
        }
    }
}
