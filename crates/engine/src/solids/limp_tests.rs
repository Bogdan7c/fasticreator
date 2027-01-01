//! Верёвка, ткань, мягкое, пружина и шарнир: от документа до мест на экране.
#![allow(clippy::unwrap_used)]
use super::tests::{Stage, choice, found, near, range, seconds};
use crate::model::{
    ids::ClipId,
    mask::MaskVector,
    physics::{ForceKind, JointKind, LinkKind, Physics, PhysicsKnob as Knob, PhysicsRole},
    project::ClipSpec,
    shape::{LineEnd, Shape, ShapeKind, ShapeKnob},
};
use crate::test_support::DirectEdits;
use property::KnobValue;

fn at(x: f32, y: f32) -> MaskVector {
    MaskVector::new(x, y)
}

impl Stage {
    /// Верёвка или пружина по прямой, от нулевой до шестой секунды.
    fn link(&mut self, kind: LinkKind, from: MaskVector, to: MaskVector) -> ClipId {
        let frame = self.project.settings().frame_size();
        let line = Shape::between(ShapeKind::Line, frame, from, to);
        let spec = ClipSpec::shape(line, range(0.0, 6.0));
        let physics = Physics::new(PhysicsRole::Link(kind));
        self.put(spec.with_physics(physics), [0.0; 2])
    }

    fn grip(&mut self, link: ClipId, end: LineEnd, held: ClipId, place: MaskVector) {
        let held = Some((held, place));
        let project = &mut self.project;
        project.set_grip(link, end, held, seconds(0.0)).unwrap();
    }

    fn places(&self, clip: ClipId, time: f64) -> Vec<MaskVector> {
        let parts = self.stood(clip, time).into_iter().flatten();
        parts.flatten().map(|[x, y, ..]| at(x, y)).collect()
    }

    /// Ход линии, который увидит рисование: по куску на каждый обрывок.
    fn course(&self, link: ClipId, time: f64) -> Vec<Vec<MaskVector>> {
        let mut runs = Vec::new();
        for part in self.stood(link, time).into_iter().flatten() {
            let mut run = Vec::new();
            for [x, y, _, is_torn] in part {
                run.push(at(x, y));
                if is_torn > 0.5 {
                    runs.push(std::mem::take(&mut run));
                }
            }
            runs.push(run);
        }
        runs.retain(|run| run.len() > 1);
        runs
    }
}

fn length(places: &[MaskVector]) -> f32 {
    let pairs = places.windows(2);
    pairs.map(|pair| pair[1].minus(pair[0]).length()).sum()
}

fn lowest(places: &[MaskVector]) -> f32 {
    places.iter().map(|place| place.y).fold(f32::MIN, f32::max)
}

fn highest(places: &[MaskVector]) -> f32 {
    places.iter().map(|place| place.y).fold(f32::MAX, f32::min)
}

/// Вывеска висит на двух верёвках: не падает, а верёвки не растягиваются и доходят до неё.
#[test]
fn a_sign_hangs_on_two_ropes() {
    let mut stage = Stage::new();
    let sign = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
    let ropes = [-40.0, 40.0].map(|x| {
        let (nail, corner) = (at(x, -300.0), at(x, -40.0));
        let rope = stage.link(LinkKind::Rope, nail, corner);
        stage.grip(rope, LineEnd::Finish, sign, corner);
        (rope, nail)
    });
    near(stage.look(sign, 5.0).0.y, 0.0, 6.0);
    for (rope, nail) in ropes {
        let places = stage.places(rope, 5.0);
        near(length(&places), 260.0, 4.0);
        assert_eq!(places[0], nail);
        let course = stage.course(rope, 5.0);
        assert_eq!(course.len(), 1);
        near(
            course[0].last().unwrap().y,
            stage.look(sign, 5.0).0.y - 40.0,
            0.5,
        );
    }
    // Одну верёвку отпустили от гвоздя: вывеска повисает на другой боком.
    stage.set(ropes[0].0, Knob::StartHeld, KnobValue::Flag(false));
    let (middle, turn) = stage.look(sign, 5.0);
    assert!(middle.x > 10.0 && turn.abs() > 20.0, "{middle:?} {turn}");
}

/// Верёвку ведут и от предмета к гвоздю, и от предмета к предмету: какой конец первый, человеку всё равно.
#[test]
fn a_rope_may_start_at_an_object() {
    let mut stage = Stage::new();
    let sign = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
    let (corner, nail) = (at(0.0, -40.0), at(0.0, -300.0));
    let rope = stage.link(LinkKind::Rope, corner, nail);
    stage.grip(rope, LineEnd::Start, sign, corner);
    // Соседу держаться не за что. По нему видно, что мир посчитан: в сорвавшемся на месте висят все.
    let loose = stage.square(PhysicsRole::Solid, [500.0, 0.0]);
    near(stage.look(loose, 5.0).0.y, 490.0, 2.0);
    near(stage.look(sign, 5.0).0.y, 0.0, 6.0);
    // Под ней висит ещё один, и держат его двое: верёвка и тот, что выше.
    let weight = stage.square(PhysicsRole::Solid, [0.0, 250.0]);
    let (below, above) = (at(0.0, 40.0), at(0.0, 210.0));
    let second = stage.link(LinkKind::Rope, below, above);
    stage.grip(second, LineEnd::Start, sign, below);
    stage.grip(second, LineEnd::Finish, weight, above);
    near(stage.look(loose, 5.0).0.y, 490.0, 2.0);
    near(stage.look(weight, 5.0).0.y, 250.0, 12.0);
    near(stage.look(sign, 5.0).0.y, 0.0, 12.0);
}

/// Свободный конец верёвки падает, а на полке она лежит и сквозь неё не проходит.
#[test]
fn a_loose_rope_drapes_over_a_shelf() {
    let mut stage = Stage::new();
    let shelf = stage.square(PhysicsRole::Obstacle, [0.0, 100.0]);
    let rope = stage.link(LinkKind::Rope, at(-150.0, 0.0), at(150.0, 0.0));
    for knob in [Knob::StartHeld, Knob::FinishHeld] {
        stage.set(rope, knob, KnobValue::Flag(false));
    }
    let places = stage.places(rope, 4.0);
    let middle = &places[places.len() / 2];
    near(middle.y, 50.0, 8.0);
    assert!(places[0].y > 90.0, "края свисают: {places:?}");
    near(length(&places), 300.0, 8.0);
    let _ = shelf;
}

/// Верёвка, туго натянутая между двумя гвоздями, висит на них, а не осыпается: звеньям у прямой почти нечем
/// ответить на вес, и расчёт обязан это выдержать.
#[test]
fn a_taut_rope_stays_on_its_nails() {
    let mut stage = Stage::new();
    let rope = stage.link(LinkKind::Rope, at(-350.0, 0.0), at(350.0, 0.0));
    for time in [0.5, 2.0, 5.5] {
        let places = stage.places(rope, time);
        assert!(lowest(&places) < 40.0, "провисла на {}", lowest(&places));
        near(length(&places), 700.0, 10.0);
    }
}

/// Верёвка, которую провели по предмету с краю, ложится на него, а проведённая через середину висит перед ним. Ни та,
/// ни другая не дёргается.
#[test]
fn a_rope_drawn_over_an_object_wraps_it_or_hangs_in_front() {
    let mut stage = Stage::new();
    let frame = stage.project.settings().frame_size();
    let circle = Shape::fitting(ShapeKind::Ellipse, frame);
    let radius = circle.own_area().size.x / 2.0;
    let physics = Physics::new(PhysicsRole::Obstacle);
    let circle = ClipSpec::shape(circle, range(0.0, 6.0));
    stage.put(circle.with_physics(physics), [0.0; 2]);
    // Прогиб линии вниз: первая верёвка идёт сквозь середину круга, вторая — у самого верха, третья прямая.
    for (height, bend) in [(-160.0, 190.0), (-160.0, 100.0), (-40.0, 0.0)] {
        let mut line = Shape::between(
            ShapeKind::Line,
            frame,
            at(-346.0, height),
            at(346.0, height),
        );
        line.set_constant(ShapeKnob::Bend.id(), &at(0.0, bend).into());
        let physics = Physics::new(PhysicsRole::Link(LinkKind::Rope));
        let spec = ClipSpec::shape(line, range(0.0, 6.0)).with_physics(physics);
        let rope = stage.put(spec, [0.0; 2]);
        let [before, after] = [5.0, 5.2].map(|time| stage.places(rope, time));
        let moved = before.iter().zip(&after);
        let fastest = moved.map(|(from, to)| to.minus(*from).length());
        let fastest = fastest.fold(0.0, f32::max);
        assert!(
            fastest < 12.0,
            "{bend}: за пятую долю секунды ушла на {fastest}"
        );
        if bend > 150.0 {
            near(after[after.len() / 2].y, height + bend, 15.0);
            stage.project.delete_clip(rope).unwrap();
            continue;
        }
        let deepest = after.iter().map(|place| radius - place.length());
        let deepest = deepest.fold(f32::MIN, f32::max);
        assert!(deepest < 4.0, "{bend}: внутри круга на {deepest}");
        stage.project.delete_clip(rope).unwrap();
    }
}

/// Перегруженная верёвка рвётся в одном месте, у гвоздя, а не рассыпается, и улетает вместе с грузом.
#[test]
fn an_overloaded_rope_breaks_once() {
    let mut stage = Stage::new();
    let load = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
    let rope = stage.link(LinkKind::Rope, at(0.0, -300.0), at(0.0, -50.0));
    stage.grip(rope, LineEnd::Finish, load, at(0.0, -50.0));
    stage.set(rope, Knob::Breaks, KnobValue::Flag(true));
    stage.set(rope, Knob::BreaksAt, 1.0.into());
    near(stage.look(load, 5.0).0.y, 490.0, 5.0);
    let falling = stage.stood(rope, 1.0).remove(0).unwrap();
    let torn: Vec<usize> = (0..falling.len())
        .filter(|place| falling[*place][3] > 0.5)
        .collect();
    assert_eq!(torn, [0]);
    let course = stage.course(rope, 1.0);
    assert_eq!(course.len(), 1, "от гвоздя осталась одна точка");
    assert!(highest(&course[0]) > 0.0, "летит вместе с грузом");
    stage.set(rope, Knob::BreaksAt, 500.0.into());
    near(stage.look(load, 5.0).0.y, 0.0, 6.0);
    assert_eq!(stage.course(rope, 5.0).len(), 1);
}

/// Пряди висят рядом, каждая сама по себе.
#[test]
fn strands_hang_side_by_side() {
    let mut stage = Stage::new();
    let rope = stage.link(LinkKind::Rope, at(0.0, -300.0), at(0.0, 0.0));
    stage.set(rope, Knob::FinishHeld, KnobValue::Flag(false));
    stage.set(rope, Knob::Strands, 5.0.into());
    stage.set(rope, Knob::Spread, 400.0.into());
    let strands = stage.stood(rope, 3.0).into_iter().flatten();
    let tops: Vec<f32> = strands.map(|strand| strand[0][0]).collect();
    assert_eq!(tops.len(), 5);
    near((tops[4] - tops[0]).abs(), 400.0, 0.5);
    assert_eq!(stage.course(rope, 3.0).len(), 5);
}

/// Груз качается на пружине столько раз в секунду, сколько велели, каким бы тяжёлым он ни был.
#[test]
fn a_spring_swings_at_its_own_pace() {
    for weight in [1.0, 5.0] {
        let mut stage = Stage::new();
        let load = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
        let weight_of = stage.project.clip(load).unwrap().physics().unwrap();
        let usual = weight_of.number_at(Knob::Weight, seconds(0.0));
        stage.set(load, Knob::Weight, (usual * weight).into());
        let spring = stage.link(LinkKind::Spring, at(0.0, -300.0), at(0.0, -50.0));
        stage.grip(spring, LineEnd::Finish, load, at(0.0, -50.0));
        stage.set(spring, Knob::Pace, 1.0.into());
        stage.set(spring, Knob::Wobble, 100.0.into());
        // Тяжесть растягивает её до середины размаха, а через полпериода груз в самом низу.
        let low = stage.look(load, 0.5).0.y;
        let high = stage.look(load, 1.0).0.y;
        assert!(low > 35.0 && high < 0.4 * low, "{weight}: {low} {high}");
        // Витки между концами рисует видеокарта, а нижний конец держится за груз.
        let ends = stage.places(spring, 0.5);
        assert_eq!(ends[0], at(0.0, -300.0));
        near(ends[1].y, low - 50.0, 1.0);
    }
}

/// Шарнир держит точку, а мотор крутит предмет вокруг неё.
#[test]
fn a_motor_turns_what_a_hinge_only_holds() {
    for (kind, turns) in [(JointKind::Hinge, false), (JointKind::Motor, true)] {
        let mut stage = Stage::new();
        let wheel = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
        let joint = stage.put(ClipSpec::joint(kind, range(0.0, 6.0)), [0.0; 2]);
        let project = &mut stage.project;
        project
            .fasten_joint(joint, [Some(wheel), None], seconds(0.0))
            .unwrap();
        let (middle, turn) = stage.look(wheel, 2.0);
        near(middle.length(), 0.0, 1.5);
        assert_eq!(turn.abs() > 200.0, turns, "{kind:?}: {turn}");
    }
}

/// Шарнир без имён держит то, что под ним: одно тело — за картинку, а два — друг за друга. Мимо предмета — никого.
#[test]
fn a_hinge_finds_what_is_under_it() {
    let mut stage = Stage::new();
    let wheel = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
    let joint = ClipSpec::joint(JointKind::Hinge, range(0.0, 6.0));
    let joint = stage.put(joint, [0.0; 2]);
    near(stage.look(wheel, 3.0).0.length(), 0.0, 1.5);
    stage.restyle(joint, |style| style.pos_x = 300.0);
    near(stage.look(wheel, 3.0).0.y, 490.0, 2.0);
    stage.restyle(joint, |style| style.pos_x = 0.0);
    let plank = stage.square(PhysicsRole::Solid, [40.0, 0.0]);
    let (one, other) = (stage.look(wheel, 1.0).0, stage.look(plank, 1.0).0);
    assert!(one.y > 300.0, "оба падают: {one:?}");
    near(one.minus(other).length(), 40.0, 2.0);
}

/// Два предмета на одном шарнире: второй качается под первым, приколотым к картинке.
#[test]
fn a_hinge_joins_two_bodies() {
    let mut stage = Stage::new();
    let beam = stage.square(PhysicsRole::Obstacle, [0.0, -200.0]);
    let arm = stage.square(PhysicsRole::Solid, [80.0, -200.0]);
    let joint = ClipSpec::joint(JointKind::Hinge, range(0.0, 6.0));
    let joint = stage.put(joint, [40.0, -200.0]);
    let project = &mut stage.project;
    project
        .fasten_joint(joint, [Some(arm), Some(beam)], seconds(0.0))
        .unwrap();
    // Плечо — сорок точек: дальше от шарнира середина не уйдёт.
    for time in [1.0, 3.0, 5.5] {
        let far = stage.look(arm, time).0.minus(at(40.0, -200.0)).length();
        near(far, 40.0, 2.0);
    }
}

/// Флаг: без ветра висит у древка, на ветру летит, а приколотый край остаётся на месте.
#[test]
fn a_flag_hangs_and_flies() {
    let mut stage = Stage::new();
    let flag = stage.square(PhysicsRole::Cloth, [0.0, 0.0]);
    let right_edge = |stage: &Stage| {
        let places = stage.stood(flag, 4.0).remove(0).unwrap();
        // У квадратного полотнища столбцов столько же, сколько рядов.
        let columns = places.len().isqrt();
        assert_eq!(columns * columns, places.len());
        let rows: Vec<_> = places.chunks(columns).collect();
        for row in &rows {
            near(row[0][0], -50.0, 1.0);
        }
        rows.iter().map(|row| row[columns - 1][0]).sum::<f32>() / rows.len() as f32
    };
    assert!(right_edge(&stage) < 25.0, "висит: {}", right_edge(&stage));
    let wind = ClipSpec::force(ForceKind::Wind, range(0.0, 6.0));
    let wind = stage.put(wind, [0.0; 2]);
    stage.set(wind, Knob::Strength, 200.0.into());
    assert!(right_edge(&stage) > 30.0, "летит: {}", right_edge(&stage));
}

/// Ткань без булавок падает на предмет и накрывает его.
#[test]
fn a_loose_cloth_covers_what_it_falls_on() {
    let mut stage = Stage::new();
    let ball = stage.square(PhysicsRole::Obstacle, [0.0, 200.0]);
    let cloth = stage.square(PhysicsRole::Cloth, [0.0, -100.0]);
    stage.restyle(cloth, |style| {
        style.set_uniform_scale(false);
        style.set_scale_axes(400.0, 60.0);
    });
    stage.set(cloth, Knob::HeldBy, choice("nothing"));
    let places = stage.places(cloth, 4.0);
    for place in &places {
        let inside = place.minus(at(0.0, 200.0));
        let is_inside = inside.x.abs() < 45.0 && inside.y.abs() < 45.0;
        assert!(!is_inside, "провалилась: {place:?}");
    }
    near(highest(&places), 150.0, 25.0);
    assert!(lowest(&places) > 200.0, "края свисают: {}", lowest(&places));
    let _ = ball;
}

/// Ткань, упавшая на острое, рвётся швом: клеток пропадает немного, и почти все стоят рядом, а не россыпью по месту удара.
#[test]
fn a_cloth_tears_along_a_seam() {
    for (strength, tears) in [(100.0, true), (300.0, false)] {
        let mut stage = Stage::new();
        stage.square(PhysicsRole::Obstacle, [0.0, 250.0]);
        let cloth = stage.square(PhysicsRole::Cloth, [0.0, 0.0]);
        stage.restyle(cloth, |style| {
            style.set_uniform_scale(false);
            style.set_scale_axes(700.0, 400.0);
        });
        stage.set(cloth, Knob::HeldBy, choice("nothing"));
        stage.set(cloth, Knob::Breaks, KnobValue::Flag(true));
        stage.set(cloth, Knob::BreaksAt, strength.into());
        let knots = stage.stood(cloth, 1.2).remove(0).unwrap();
        // У полотнища столбцов столько же, сколько рядов: клетки тянутся вместе с ним.
        let columns = knots.len().isqrt();
        assert_eq!(columns * columns, knots.len());
        let torn = knots.iter().enumerate().filter(|(_, knot)| knot[3] > 0.5);
        let torn: Vec<[usize; 2]> = torn
            .map(|(own, _)| [own % columns, own / columns])
            .collect();
        assert_eq!(!torn.is_empty(), tears, "{strength}: {}", torn.len());
        assert!(torn.len() < knots.len() / 10, "{} дыр", torn.len());
        let in_seam = torn.iter().filter(|own| {
            torn.iter().any(|other| {
                let apart = [0, 1].map(|axis| own[axis].abs_diff(other[axis]));
                other != *own && apart[0].max(apart[1]) <= 2
            })
        });
        // Одинокий надрыв — это начало второго шва: где он появится, зависит от последних знаков видеокарты.
        let in_seam = in_seam.count();
        assert!(in_seam * 4 >= torn.len() * 3, "{in_seam} в шве из {torn:?}");
    }
}

/// Мягкий квадрат от удара сплющивается, а потом возвращается; надутый становится больше.
#[test]
fn a_soft_square_squashes_and_puffs_up() {
    let mut stage = Stage::new();
    let soft = stage.square(PhysicsRole::Soft, [0.0, -100.0]);
    stage.set(soft, Knob::Firmness, 20.0.into());
    let tall = |stage: &Stage, time: f64| {
        let places = stage.places(soft, time);
        lowest(&places) - highest(&places)
    };
    let usual = tall(&stage, 0.1);
    let flattest = (10..30).map(|step| tall(&stage, f64::from(step) * 0.05));
    let flattest = flattest.fold(f32::MAX, f32::min);
    assert!(flattest < usual * 0.92, "{flattest} из {usual}");
    let rested = tall(&stage, 5.5);
    assert!(rested > usual * 0.85, "{rested} из {usual}");
    stage.set(soft, Knob::Puff, 100.0.into());
    assert!(tall(&stage, 5.5) > rested * 1.15);
}

/// Мягкий титр падает по буквам, а сетка каждой лежит на своей букве.
#[test]
fn a_soft_title_falls_letter_by_letter() {
    let mut stage = Stage::new();
    let title = stage.title("SOFT", [0.0, -200.0]);
    stage.set(title, Knob::Acts, choice("soft"));
    let letters: Vec<_> = stage.stood(title, 0.1).into_iter().flatten().collect();
    assert_eq!(letters.len(), 4);
    let left =
        |letter: &Vec<[f32; 4]>| letter.iter().map(|place| place[0]).fold(f32::MAX, f32::min);
    for pair in letters.windows(2) {
        assert!(left(&pair[0]) < left(&pair[1]));
    }
    for letter in stage.stood(title, 4.0).into_iter().flatten() {
        assert!(letter.iter().all(|place| place[1] < 640.0));
        let own = letter.iter().map(|place| place[1]);
        assert!(own.fold(f32::MIN, f32::max) > 380.0, "лежит внизу");
    }
}

/// Верёвка за букву рассыпавшегося титра держит именно её.
#[test]
fn a_rope_holds_one_letter_of_a_falling_title() {
    let mut stage = Stage::new();
    let title = stage.title("AB", [0.0, 0.0]);
    let still = stage.plan();
    let letters = found(&still, title).letters_area(seconds(0.0)).unwrap();
    let spot = letters
        .center
        .minus(at(letters.size.x / 4.0, letters.size.y / 4.0));
    let rope = stage.link(LinkKind::Rope, spot.minus(at(0.0, 250.0)), spot);
    stage.grip(rope, LineEnd::Finish, title, spot);
    let moved = stage.letters(title, 5.0);
    assert!(moved[0].y < 60.0, "висит: {moved:?}");
    assert!(moved[1].y > 300.0, "упала: {moved:?}");
}

/// Разрез не прерывает ни верёвки, ни ткани, а повторный расчёт даёт то же самое до последнего знака.
#[test]
fn cuts_and_repeats_change_nothing() {
    let mut stage = Stage::new();
    let rope = stage.link(LinkKind::Rope, at(-300.0, -200.0), at(0.0, -200.0));
    stage.set(rope, Knob::FinishHeld, KnobValue::Flag(false));
    let flag = stage.square(PhysicsRole::Cloth, [200.0, 0.0]);
    let whole = [rope, flag].map(|clip| stage.places(clip, 3.0));
    let mut again = Stage::new();
    again.project = stage.project.clone();
    assert_eq!([rope, flag].map(|clip| again.places(clip, 3.0)), whole);
    for (clip, whole) in [rope, flag].into_iter().zip(whole) {
        let right = again.project.split_clip(clip, seconds(1.0)).unwrap();
        for (now, before) in again.places(right, 3.0).iter().zip(&whole) {
            near(now.minus(*before).length(), 0.0, 1.0);
        }
    }
}

/// Пучок держит тяжёлый груз и после разрыва никого не выстреливает: десять прядей — это больше тел, чем помещается на
/// одном вычислительном блоке видеокарты, и считать их он обязан так же, как одну верёвку. Рвётся у каждой несколько
/// звеньев из восемнадцати, а не все.
#[test]
fn a_bundle_of_strands_holds_and_breaks_calmly() {
    for (breaks, last) in [(false, 0..1), (true, 1..60)] {
        let mut stage = Stage::new();
        let load = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
        stage.set(load, Knob::Weight, 20.0.into());
        let rope = stage.link(LinkKind::Rope, at(485.0, -440.0), at(-30.0, -30.0));
        stage.grip(rope, LineEnd::Finish, load, at(-30.0, -30.0));
        stage.set(rope, Knob::Strands, 10.0.into());
        stage.set(rope, Knob::Spread, 300.0.into());
        stage.set(rope, Knob::Breaks, KnobValue::Flag(breaks));
        stage.set(rope, Knob::BreaksAt, 10.0.into());
        for moment in 1..=15 {
            let time = f64::from(moment) * 0.2;
            let place = stage.look(load, time).0;
            assert!(place.x.abs() < 960.0 && place.y.abs() < 545.0, "{place:?}");
        }
        let strands = stage.stood(rope, 3.0).into_iter().flatten();
        let torn = strands.flatten().filter(|knot| knot[3] > 0.5).count();
        assert!(last.contains(&torn), "{breaks}: {torn}");
    }
}

/// Пучок шире предмета сужается к месту крепления, а если помещается — держит свою ширину.
#[test]
fn a_bundle_narrows_to_the_object_it_holds() {
    for (spread, start, width) in [
        (80.0, 0.0, 78.0..82.0),
        (400.0, 0.0, 70.0..106.0),
        (400.0, 300.0, 0.0..30.0),
    ] {
        let mut stage = Stage::new();
        let load = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
        // Прикреплено к верхнему краю квадрата сто на сто.
        let rope = stage.link(LinkKind::Rope, at(start, -300.0), at(0.0, -50.0));
        stage.grip(rope, LineEnd::Finish, load, at(0.0, -50.0));
        stage.set(rope, Knob::Strands, 5.0.into());
        stage.set(rope, Knob::Spread, spread.into());
        let strands: Vec<_> = stage.stood(rope, 0.02).into_iter().flatten().collect();
        let across = |place: usize| {
            let [one, other] = [&strands[0], &strands[4]].map(|strand| {
                let knot = if place == 0 {
                    strand[0]
                } else {
                    *strand.last().unwrap()
                };
                at(knot[0], knot[1])
            });
            one.minus(other).length()
        };
        near(across(0), spread, 1.0);
        assert!(
            width.contains(&across(1)),
            "{spread} от {start}: {}",
            across(1)
        );
    }
}
