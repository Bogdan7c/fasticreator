//! Частицы до самого кадра. Файлов здесь нет, поэтому проверки идут и на программном Vulkan.
#![allow(clippy::unwrap_used)]
use crate::{render::*, test_support::*, timeline::*};
use std::sync::Arc;

const SECOND: f64 = 1.0;

/// Снег на маленьком холсте. Ветер переключается на шаге `gust`.
#[derive(Clone, Debug)]
pub(crate) struct Snow {
    pub(crate) step: DustStep,
    pub(crate) look: DustLook,
    pub(crate) plan: DustPlan,
    gust: u32,
    /// Насколько расчёт старше клипа, секунды.
    earlier: f64,
    picture: Option<[f64; 4]>,
}

impl DustSource for Snow {
    fn plan(&self, _: Moment<'_>) -> DustPlan {
        self.plan
    }

    fn clock(&self, at: Moment<'_>) -> i64 {
        at.at.ticks() + seconds(self.earlier).ticks()
    }

    fn step(&self, number: u32, _: Moment<'_>) -> DustStep {
        let wind = if number < self.gust { 0.0 } else { 60.0 };
        DustStep {
            wind: [wind, 0.0],
            ..self.step.clone()
        }
    }

    fn look_at(&self, _: Moment<'_>) -> DustLook {
        self.look.clone()
    }

    fn picture_place(&self, _: Moment<'_>) -> Option<[f64; 4]> {
        self.picture
    }

    fn listens_outside(&self) -> bool {
        false
    }
}

fn snow() -> Snow {
    Snow {
        step: DustStep {
            rate: 60.0,
            burst: 0,
            origin: DustOrigin::Line,
            place: [0.0, -90.0],
            sides: [320.0, 0.0],
            turn_degrees: 0.0,
            depth: 200.0,
            fills_view: true,
            wraps: false,
            camera: 1000.0,
            direction_degrees: 90.0,
            spread_degrees: 20.0,
            speed: 60.0,
            speed_random: 0.3,
            life: 3.0,
            life_random: 0.2,
            wind: [0.0; 2],
            drag: 1.0,
            gravity: [0.0, 40.0],
            swirl: 20.0,
            swirl_size: 80.0,
            swirl_pace: 0.4,
            forces: Vec::new(),
            outer: Vec::new(),
            meeting: None,
            lead: None,
            ride: None,
        },
        look: DustLook {
            shape: DustShape::Disc,
            size: 8.0,
            size_random: 0.3,
            size_end: 1.0,
            fade_in: 0.0,
            fade_out: 0.1,
            stretch: 0.0,
            spin: 0.0,
            tumble: 0.0,
            softness: 0.0,
            depth_blur: 0.0,
            depth: 200.0,
            camera: 1000.0,
            coloring: DustColoring::OverLife,
            colors: Arc::new([[1.0; 4]; DUST_COLORS]),
            opacity: 1.0,
            stands_at: 0.0,
            hides_from: 0.0,
        },
        plan: DustPlan {
            crowd: 240,
            longest_life: 3.6,
            seed: 7,
        },
        gust: u32::MAX,
        earlier: 0.0,
        picture: None,
    }
}

/// Клип в этом монтаже длиннее всех проверок.
fn montage(snow: &Snow) -> Timeline {
    let content = VisualContent::Dust(DustContent::new(snow.clone(), DustNeighbours::default()));
    let mut clip = clip(1, content, VisualStyle::default());
    clip.range.end = seconds(20.0);
    let mut timeline = timeline(vec![vec![clip]]);
    timeline.duration = seconds(20.0);
    timeline
}

fn renderer() -> FrameRenderer {
    FrameRenderer::new(gpu(), RenderPace::Offline)
}

fn shoot(renderer: &mut FrameRenderer, timeline: &Timeline, at: f64) -> Pixels {
    let frame = renderer.render(timeline, seconds(at), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

fn alone(snow: &Snow, at: f64) -> Pixels {
    shoot(&mut renderer(), &montage(snow), at)
}

/// Сколько точек кадра светится и где в среднем, от нуля до единицы.
fn light(pixels: &Pixels) -> (usize, [f64; 2]) {
    let (width, height) = (CANVAS.width, CANVAS.height);
    let mut count = 0;
    let mut sum = [0.0; 2];
    for y in 0..height {
        for x in 0..width {
            let at = [
                (f64::from(x) + 0.5) / f64::from(width),
                (f64::from(y) + 0.5) / f64::from(height),
            ];
            if pixels.at(at[0], at[1])[0] > 100 {
                count += 1;
                sum = [sum[0] + at[0], sum[1] + at[1]];
            }
        }
    }
    (count, sum.map(|sum| sum / f64::from(count.max(1) as u32)))
}

/// Главное обещание: кадр не зависит от того, как до него дошли.
#[test]
fn a_frame_is_the_same_whichever_way_it_was_reached() {
    let snow = snow();
    let jumped = alone(&snow, 8.0);
    assert!(light(&jumped).0 > 200, "снег виден: {:?}", light(&jumped));

    let timeline = montage(&snow);
    let mut walking = renderer();
    let mut walked = None;
    for frame in 0..=100 {
        walked = Some(shoot(&mut walking, &timeline, f64::from(frame) * 0.08));
    }
    assert!(walked.unwrap() == jumped, "шли кадр за кадром");

    // Назад по кадру, потом снова вперёд, потом в самое начало и обратно.
    for frame in (0..40).rev() {
        shoot(&mut walking, &timeline, 7.0 + f64::from(frame) / 30.0);
    }
    assert!(shoot(&mut walking, &timeline, 8.0) == jumped, "вернулись");
    shoot(&mut walking, &timeline, 0.2);
    assert!(shoot(&mut walking, &timeline, 8.0) == jumped, "издалека");
    walking.close_sources();
    assert!(
        shoot(&mut walking, &timeline, 8.0) == jumped,
        "память отдавали"
    );
}

#[test]
fn every_frame_backward_matches_the_same_frame_forward() {
    let timeline = montage(&snow());
    let mut forward = renderer();
    let moments: Vec<f64> = (0..30).map(|frame| 5.0 + f64::from(frame) / 25.0).collect();
    let shown: Vec<_> = moments
        .iter()
        .map(|at| shoot(&mut forward, &timeline, *at))
        .collect();
    let mut backward = renderer();
    for (at, expected) in moments.iter().zip(&shown).rev() {
        assert!(shoot(&mut backward, &timeline, *at) == *expected, "{at}");
    }
}

/// Прыжок считает одну самую долгую жизнь, а не всё от начала; шаг вперёд — только новые шаги, а назад — от
/// ближайшего снимка.
#[test]
fn only_what_the_frame_needs_is_computed() {
    let snow = snow();
    let timeline = montage(&snow);
    let mut renderer = renderer();
    let crowd = u64::from(snow.plan.crowd);
    let mut steps = |at: f64| {
        let before = renderer.dust.worked;
        shoot(&mut renderer, &timeline, at);
        (renderer.dust.worked - before) / crowd
    };
    let life = (snow.plan.longest_life * 60.0).ceil() as u64 + 1;
    assert_eq!(steps(15.0), life);
    assert_eq!(steps(15.0), 0, "тот же кадр");
    assert_eq!(steps(15.0 + SECOND / 30.0), 2);
    // Первый кадр назад считает с запасом ещё в одну жизнь и расставляет частые снимки. Остальные стоят не больше
    // восьми шагов.
    assert_eq!(steps(14.9), life * 2);
    for frame in 1..90 {
        let back = steps(14.9 - f64::from(frame) / 30.0);
        assert!(back <= 8, "{frame}: {back}");
    }
}

/// Правка ключа на девятой секунде не трогает то, что посчитано до неё, а после неё меняет всё как надо.
#[test]
fn a_change_recomputes_from_its_place() {
    let calm = snow();
    let gusty = Snow {
        gust: 540,
        ..snow()
    };
    let mut renderer = renderer();
    shoot(&mut renderer, &montage(&calm), 10.0);
    let before = renderer.dust.worked;
    let changed = shoot(&mut renderer, &montage(&gusty), 10.0);
    let steps = (renderer.dust.worked - before) / u64::from(calm.plan.crowd);
    assert_eq!(steps, 60, "снимок девятой секунды годится");
    assert!(changed == alone(&gusty, 10.0));
    assert!(changed != alone(&calm, 10.0));
    let (_, [blown, _]) = light(&changed);
    let (_, [still, _]) = light(&alone(&calm, 10.0));
    assert!(blown > still + 0.02, "ветер сносит вправо: {still} {blown}");
}

/// Расчёт бывает старше клипа: снег уже идёт на первом кадре, а отрезанное начало картинку не меняет.
#[test]
fn an_older_cloud_is_the_same_cloud_later() {
    let young = snow();
    assert_eq!(light(&alone(&young, 0.0)).0, 0, "ещё ничего не родилось");
    let older = Snow {
        earlier: 4.0,
        ..snow()
    };
    assert!(alone(&older, 0.0) == alone(&young, 4.0));
    assert!(alone(&older, 1.5) == alone(&young, 5.5));
}

/// Два клипа с одной и той же настройкой и общий кадр: состояния у них свои.
#[test]
fn neighbours_do_not_share_their_state() {
    let cloud = |id: u64, earlier: f64| {
        let content = DustContent::new(Snow { earlier, ..snow() }, DustNeighbours::default());
        let mut clip = clip(id, VisualContent::Dust(content), VisualStyle::default());
        clip.range.end = seconds(20.0);
        clip
    };
    let mut renderer = renderer();
    let both = timeline(vec![vec![cloud(1, 0.0)], vec![cloud(2, 5.0)]]);
    let first = shoot(&mut renderer, &both, 0.5);
    for at in [0.1, 0.9] {
        shoot(&mut renderer, &both, at);
    }
    assert!(shoot(&mut renderer, &both, 0.5) == first);
}

/// Частицы рождаются внутри чужой фигуры или на её краю.
#[test]
fn particles_are_born_on_the_guide_and_inside_it() {
    let square = |half: f32| {
        let corners = [[-half, -half], [half, -half], [half, half], [-half, half]];
        let sides = (0..4).map(|side| {
            let ([x0, y0], [x1, y1]) = (corners[side], corners[(side + 1) % 4]);
            [x0, y0, x1, y1]
        });
        Arc::new(Guide::new(sides.collect()).unwrap())
    };
    let still = |origin| {
        let mut snow = snow();
        snow.step = DustStep {
            origin,
            rate: 600.0,
            depth: 0.0,
            speed: 0.0,
            gravity: [0.0, 0.0],
            swirl: 0.0,
            life: 1.0,
            life_random: 0.0,
            ..snow.step
        };
        snow.plan.crowd = 700;
        snow.look.size = 3.0;
        snow.look.fade_out = 0.0;
        alone(&snow, 2.0)
    };
    let lit = |pixels: &Pixels, x: f64, y: f64| {
        pixels.at(
            0.5 + x / f64::from(CANVAS.width),
            0.5 + y / f64::from(CANVAS.height),
        )[0] > 60
    };
    let inside = still(DustOrigin::Inside(square(40.0)));
    let edge = still(DustOrigin::Edge(square(40.0)));
    let share = |pixels: &Pixels, reach: std::ops::Range<i32>| {
        let points = reach
            .clone()
            .flat_map(|y| reach.clone().map(move |x| (x, y)));
        let all = points.clone().count();
        points
            .filter(|(x, y)| lit(pixels, f64::from(*x), f64::from(*y)))
            .count() as f64
            / all as f64
    };
    assert!(share(&inside, -38..38) > 0.3, "внутри густо");
    assert_eq!(share(&edge, -36..36), 0.0, "внутри края пусто");
    for pixels in [&inside, &edge] {
        for at in -80..80 {
            for (x, y) in [(at, 60), (at, -60), (60, at), (-60, at)] {
                assert!(!lit(pixels, f64::from(x), f64::from(y)), "снаружи пусто");
            }
        }
    }
    let on_edge = (-38..38)
        .filter(|x| lit(&edge, f64::from(*x), -40.0))
        .count();
    assert!(on_edge > 40, "край покрыт: {on_edge}");
}

/// Каждая сила делает своё дело с одним и тем же облачком.
#[test]
fn forces_pull_blow_and_spin() {
    let cloud = |forces: Vec<DustForce>| {
        let mut snow = snow();
        snow.step = DustStep {
            origin: DustOrigin::Ellipse,
            place: [-40.0, 0.0],
            sides: [30.0; 2],
            burst: 0,
            depth: 0.0,
            speed: 0.0,
            gravity: [0.0, 0.0],
            swirl: 0.0,
            drag: 0.0,
            forces,
            ..snow.step
        };
        light(&alone(&snow, 1.0)).1
    };
    let force = |push, strength| DustForce {
        push,
        place: [40.0, 0.0],
        radius: 400.0,
        strength,
        direction_degrees: 90.0,
    };
    let [x, y] = cloud(Vec::new());
    let pulled = cloud(vec![force(DustPush::Attract, 200.0)]);
    assert!(pulled[0] > x + 0.02, "{x} {pulled:?}");
    let pushed = cloud(vec![force(DustPush::Attract, -200.0)]);
    assert!(pushed[0] < x - 0.02, "{x} {pushed:?}");
    let blown = cloud(vec![force(DustPush::Blow, 80.0)]);
    assert!(blown[1] > y + 0.05, "вниз: {y} {blown:?}");
    let spun = cloud(vec![force(DustPush::Vortex, 80.0)]);
    assert!(spun[1] < y - 0.05, "слева от вихря вверх: {y} {spun:?}");
}

/// Снег идёт по всему кадру, даже когда клип сдвинули: у облака нет краёв, у картинки их видеть не должны.
#[test]
fn a_moved_cloud_has_no_edge_inside_the_frame() {
    let mut wide = snow();
    wide.step.sides[0] = 900.0;
    wide.step.rate = 400.0;
    wide.plan.crowd = 1500;
    let style = VisualStyle {
        offset_x: 100.0,
        ..VisualStyle::default()
    };
    let content = VisualContent::Dust(DustContent::new(wide, DustNeighbours::default()));
    let mut moved = clip(1, content, style);
    moved.range.end = seconds(20.0);
    let timeline = timeline(vec![vec![moved]]);
    let pixels = shoot(&mut renderer(), &timeline, 4.0);
    let left = (0..CANVAS.width / 4).flat_map(|x| (0..CANVAS.height).map(move |y| (x, y)));
    let lit = left.filter(|(x, y)| {
        let at = [
            f64::from(*x) / f64::from(CANVAS.width),
            f64::from(*y) / f64::from(CANVAS.height),
        ];
        pixels.at(at[0], at[1])[0] > 100
    });
    assert!(lit.count() > 50);
}

/// Каждая частица — картинка другого клипа, со своими сторонами и где бы тот ни лежал.
#[test]
fn a_particle_can_be_any_picture() {
    let mut one = snow();
    one.step = DustStep {
        rate: 0.0,
        burst: 1,
        origin: DustOrigin::Point,
        place: [0.0; 2],
        depth: 0.0,
        speed: 0.0,
        gravity: [0.0, 0.0],
        swirl: 0.0,
        ..one.step
    };
    one.look = DustLook {
        shape: DustShape::Picture,
        size: 40.0,
        size_random: 0.0,
        fade_out: 0.0,
        depth: 0.0,
        ..one.look
    };
    one.picture = Some([50.0, 30.0, 60.0, 30.0]);
    let plate = ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size: [60.0, 30.0],
        shift: [50.0, 30.0],
        fill: Some(ShapeInk::Flat([1.0, 0.0, 0.0, 1.0])),
        line: None,
    };
    let plate = VisualContent::Shape(ShapeContent::Constant(Box::new(plate)));
    let track = VisualTrack {
        clips: vec![clip(9, plate, VisualStyle::default())],
        ..VisualTrack::default()
    };
    let shown = |tracks| {
        let neighbours = DustNeighbours {
            picture: tracks,
            ..DustNeighbours::default()
        };
        let content = VisualContent::Dust(DustContent::new(one.clone(), neighbours));
        let timeline = timeline(vec![vec![clip(1, content, VisualStyle::default())]]);
        shoot(&mut renderer(), &timeline, 0.5)
    };
    let pixels = shown(vec![track]);
    let at = |x: f64, y: f64| {
        pixels.at(
            0.5 + x / f64::from(CANVAS.width),
            0.5 + y / f64::from(CANVAS.height),
        )
    };
    assert_color(at(0.0, 0.0), [255, 0, 0]);
    assert_color(at(-18.0, 8.0), [255, 0, 0]);
    assert_color(at(0.0, 12.0), [0, 0, 0]);
    assert_color(at(22.0, 0.0), [0, 0, 0]);
    // Картинку ещё не выбрали: пусто, но не ошибка.
    assert_eq!(shown(Vec::new()).brightest(), 0);
}

/// Не проверка, а картинка для глаз: все виды частиц. Папку задаёт `FASTICREATOR_DUST_LAB`.
#[test]
#[ignore = "рисует картинки, смотрит на них человек"]
fn dust_lab() {
    let folder = std::env::var("FASTICREATOR_DUST_LAB").unwrap();
    let size = PixelSize {
        width: 1280,
        height: 720,
    };
    let shapes = [
        ("soft", DustShape::Soft, 40.0),
        ("disc", DustShape::Disc, 30.0),
        ("square", DustShape::Square, 34.0),
        ("flake", DustShape::Flake, 60.0),
        ("ring", DustShape::Ring, 60.0),
        ("spark", DustShape::Spark, 30.0),
    ];
    for (name, shape, big) in shapes {
        let mut snow = snow();
        snow.look.shape = shape;
        snow.look.size = big / 4.0;
        snow.look.spin = 90.0;
        snow.look.depth_blur = 1.0;
        snow.look.tumble = if name == "square" { 0.9 } else { 0.0 };
        snow.look.stretch = if name == "spark" { 0.1 } else { 0.0 };
        let mut colors = [[1.0, 1.0, 1.0, 1.0]; DUST_COLORS];
        for (at, color) in colors.iter_mut().enumerate() {
            color[2] = 1.0 - at as f32 / 31.0;
        }
        snow.look.colors = Arc::new(colors);
        let frame = renderer()
            .render(&montage(&snow), seconds(5.0), size)
            .unwrap();
        assert_eq!(frame.issues, vec![]);
        let pixels = read_pixels(&frame);
        let mut ppm = format!("P6 {} {} 255\n", size.width, size.height).into_bytes();
        ppm.extend(
            pixels
                .tight()
                .chunks(4)
                .flat_map(|dot| [dot[0], dot[1], dot[2]]),
        );
        std::fs::write(format!("{folder}/{name}.ppm"), ppm).unwrap();
    }
}

#[path = "dust_meeting_tests.rs"]
pub(crate) mod meeting;
