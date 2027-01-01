#![allow(clippy::unwrap_used)]
//! Поверхности с заранее известными углами: сцена нарисована формулой, и ответ сверяют с ней.
use super::{
    edges::Edges,
    finder::{guesses, likeliest},
    scene::Scene,
    space::{Plane, Vector, dot, plus},
    *,
};
use crate::{
    error::EngineError,
    test_support::{gpu, media},
    time::MediaTime,
};
use gpu::{Format, Purpose, Size};
use neural::{
    Neural,
    follow::{Cutout, Reading, Silhouette},
    relief::{Relief, Spot},
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
const ASPECT: f64 = HEIGHT as f64 / WIDTH as f64;
/// Угол объектива сцены и прибавка к глубине, которую сеть не знает.
const FOCAL: f64 = 0.85;
const HIDDEN_SHIFT: f64 = 1.3;

fn seen_at([x, y, z]: Vector) -> Point {
    [x / z * FOCAL, y / z * FOCAL]
}

/// Стол, наклонённый от камеры.
fn table() -> Plane {
    let (sin, cos) = 60.0_f64.to_radians().sin_cos();
    Plane {
        at: [0.0, 0.3, 3.0],
        normal: [0.0, sin, cos],
    }
}

/// Прямоугольник на столе: середина, половины сторон и поворот в градусах.
fn card(middle: Point, half: Point, turn: f64) -> Quad {
    let table = table();
    let [across, down] = table.sides();
    let (sin, cos) = turn.to_radians().sin_cos();
    Quad::upright([0.0, 0.0], [half[0] * 2.0, half[1] * 2.0]).map(|[x, y]| {
        let (x, y) = (middle[0] + cos * x - sin * y, middle[1] + sin * x + cos * y);
        seen_at(plus(plus(table.at, across, x), down, y))
    })
}

/// Рельеф, где стол занимает нижнюю часть кадра, а за ним стоит стена.
fn relief() -> Relief {
    let [width, height] = [WIDTH / 2, HEIGHT / 2];
    let wall = Plane {
        at: [0.0, 0.0, 6.0],
        normal: [0.0, 0.0, 1.0],
    };
    let cells = (0..height).flat_map(|row| (0..width).map(move |column| [column, row]));
    let spots = cells.map(|[column, row]| {
        let share = [
            (f64::from(column) + 0.5) / f64::from(width),
            (f64::from(row) + 0.5) / f64::from(height),
        ];
        let [x, y] = centered(share, ASPECT);
        let ray = [x / FOCAL, y / FOCAL, 1.0];
        let hit = |plane: &Plane| {
            let along = dot(plane.at, plane.normal) / dot(ray, plane.normal);
            if along > 0.0 { along } else { f64::MAX }
        };
        let near = if hit(&table()) < hit(&wall) {
            table()
        } else {
            wall
        };
        let [x, y, z] = ray.map(|side| side * hit(&near));
        Spot {
            normal: near.normal.map(|side| side as f32),
            place: [x, y, z - HIDDEN_SHIFT].map(|side| side as f32),
            is_solid: true,
        }
    });
    Relief::new(width, height, spots.collect()).unwrap()
}

fn is_inside(quad: &Quad, [x, y]: Point) -> bool {
    (0..4).all(|index| {
        let ([ax, ay], [bx, by]) = (quad.0[index], quad.0[(index + 1) % 4]);
        (bx - ax) * (y - ay) - (by - ay) * (x - ax) >= 0.0
    })
}

/// Вырез, каким его отдала бы сеть: точки, для которых верно правило.
fn cutout(rule: impl Fn(Point) -> bool) -> Cutout {
    const SIDE: u32 = 256;
    let numbers: Vec<f32> = (0..SIDE * SIDE / 16)
        .map(|word| {
            let bits = (0..16).map(|bit| {
                let place = word * 16 + bit;
                let share = [place % SIDE, place / SIDE]
                    .map(|place| (f64::from(place) + 0.5) / f64::from(SIDE));
                u32::from(rule(centered(share, ASPECT))) << bit
            });
            bits.sum::<u32>() as f32
        })
        .collect();
    Cutout {
        silhouette: Silhouette::read(SIDE, &numbers).unwrap(),
        quality: 0.9,
        reading: Reading::from_number(1),
    }
}

fn worst(a: &Quad, b: &Quad) -> f64 {
    let apart = a.0.iter().zip(&b.0);
    apart
        .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
        .fold(0.0, f64::max)
}

#[test]
fn a_thing_on_a_tilted_table_gets_its_four_corners() {
    let scene = Scene::new(&relief(), ASPECT).unwrap();
    let card = card([0.1, 0.1], [0.5, 0.3], 20.0);
    let middle = projection::Projection::between(&Quad::upright([0.0; 2], [1.0; 2]), &card)
        .and_then(|plane| plane.apply([0.0, 0.0]))
        .unwrap();
    // У настоящей карточки закруглённые углы: вырез обрезает их.
    let round = card.map(|corner| [0, 1].map(|axis| corner[axis] * 0.93 + middle[axis] * 0.07));
    let is_card = |at: Point| {
        is_inside(&card, at) && {
            let near = card.0.iter().zip(&round.0);
            near.into_iter().all(|(corner, inner)| {
                let away = |to: &Point| (at[0] - to[0]).hypot(at[1] - to[1]);
                away(corner) > away(inner) * 0.35
            })
        }
    };
    let at = shared(middle, ASPECT);
    let facets = guesses(&scene, at, &[cutout(is_card)]);
    // Стол под карточкой — тоже ответ, и он больше.
    let [likely, below] = facets[..] else {
        panic!("{facets:?}");
    };
    assert!(below.corners.area() > likely.corners.area() * 2.0);
    let miss = worst(&likely.corners, &card);
    assert!(miss < 0.008, "промах {miss}: {likely:?} вместо {card:?}");
    assert!(likely.fit > 0.9);
    // Обе видны одинаково хорошо, но карточка — прямоугольник целиком.
    assert_eq!(likeliest(&facets, &[0.8, 0.8]), 0);
    assert_eq!(likeliest(&facets, &[0.0, 0.9]), 1);
    assert_eq!(likeliest(&[], &[]), 0);
}

#[test]
fn without_cutouts_the_whole_table_is_found_and_the_wall_is_another_surface() {
    let scene = Scene::new(&relief(), ASPECT).unwrap();
    let table = guesses(&scene, [0.5, 0.9], &[]);
    let wall = guesses(&scene, [0.5, 0.1], &[]);
    let (table, wall) = (&table[0], &wall[0]);
    let top = |facet: &Facet| facet.corners.0.map(|corner| corner[1]);
    assert!(top(wall)[2] < top(table)[2] && top(wall)[0] < top(table)[0]);
    // Стена стоит лицом к камере: её углы прямые и на картинке.
    let [a, b, c, d] = wall.corners.sides();
    assert!((a / c - 1.0).abs() < 0.03 && (b / d - 1.0).abs() < 0.03);
}

#[test]
fn a_ball_and_a_point_outside_the_picture_are_not_surfaces() {
    let scene = Scene::new(&relief(), ASPECT).unwrap();
    assert_eq!(guesses(&scene, [1.2, 0.5], &[]), []);
    let sky: Vec<Spot> = relief()
        .spots()
        .iter()
        .map(|spot| Spot {
            is_solid: false,
            ..*spot
        })
        .collect();
    let sky = Relief::new(WIDTH / 2, HEIGHT / 2, sky).unwrap();
    assert!(
        Scene::new(&sky, ASPECT).is_none(),
        "у неба нет поверхностей"
    );
}

#[test]
fn sides_jump_to_the_visible_edges() {
    const W: u32 = 1280;
    const H: u32 = 720;
    let gpu = gpu();
    let known = Quad([[-0.21, -0.13], [0.24, -0.09], [0.19, 0.16], [-0.25, 0.11]]);
    let mut pixels = Vec::new();
    for row in 0..H {
        for column in 0..W {
            // Край сглажен: точка собрана из шестнадцати частей.
            let parts = (0..16).filter(|part| {
                let x = f64::from(column) + (f64::from(part % 4) + 0.5) / 4.0;
                let y = f64::from(row) + (f64::from(part / 4) + 0.5) / 4.0;
                is_inside(
                    &known,
                    [
                        x / f64::from(W) - 0.5,
                        (y - f64::from(H) / 2.0) / f64::from(W),
                    ],
                )
            });
            // Внутри и снаружи свой узор: яркие точки не должны сбить с края.
            let grain = (column * 7919 + row * 104_729) % 61;
            let light = 60 + parts.count() as u32 * 5 + grain;
            pixels.extend([light as u8, light as u8, light as u8, 255]);
        }
    }
    let size = Size {
        width: W,
        height: H,
    };
    let picture = gpu
        .upload_texture(
            Purpose::Source,
            size,
            Format::Rgba8,
            &pixels,
            W as usize * 4,
        )
        .unwrap();
    let edges = Edges::new(gpu.clone()).unwrap();
    let off = |shift: f64| {
        let mut corners = known.0;
        for (index, corner) in corners.iter_mut().enumerate() {
            let turn = (index as f64 * 1.9 + shift).sin_cos();
            *corner = [corner[0] + turn.0 * 0.006, corner[1] + turn.1 * 0.006];
        }
        Quad(corners)
    };
    let mut quads = [off(0.0), off(1.0), off(2.0)];
    let clarity = edges.snap(&picture, &mut quads).unwrap();
    assert!(clarity.iter().all(|share| *share > 0.6), "{clarity:?}");
    for quad in &quads {
        let miss = worst(quad, &known) * f64::from(W);
        assert!(miss < 0.8, "промах {miss} пикселя");
    }
    // На ровном месте краёв нет, и двигать стороны некуда.
    let empty = vec![128; pixels.len()];
    let picture = gpu
        .upload_texture(Purpose::Source, size, Format::Rgba8, &empty, W as usize * 4)
        .unwrap();
    let mut quads = [off(0.0)];
    assert_eq!(edges.snap(&picture, &mut quads).unwrap(), [0.0]);
    assert!(worst(&quads[0], &off(0.0)) < 1e-9);
    edges.snap(&picture, &mut []).unwrap();
}

/// Папка с крошечной моделью из тестов нейромодуля. Удаляется вместе с тестом.
struct Folder(PathBuf);

impl Folder {
    fn new(from: &str, name: &str) -> Self {
        let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../neural/models");
        let folder =
            std::env::temp_dir().join(format!("fasticreator-facets-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(models.join(from), folder.join(name)).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait_for(scout: &FacetScout, rule: impl Fn(&FacetView) -> bool) -> FacetView {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let view = scout.view();
        if rule(&view) {
            return view;
        }
        assert!(Instant::now() < deadline, "не дождались: {view:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Весь путь: файл → кадр → обе сети → ответ о точке. Сети крошечные и видят чепуху, поэтому
/// проверяется порядок работы, а не углы.
#[test]
fn a_frame_of_a_file_is_studied_once_and_answers_about_points() {
    let relief = Folder::new("relief/model.pt", "model.pt");
    let cutout = Folder::new("follow/reference.safetensors", "model.safetensors");
    let file = media(
        "facets.mkv",
        "-f lavfi -i testsrc2=s=320x180:r=30:d=1 -c:v ffv1 -pix_fmt yuv420p",
    );
    let order = |at: f64| FacetOrder {
        file: file.clone(),
        profile: None,
        at: MediaTime::from_secs_f64(at),
        relief: relief.0.clone(),
        cutout: Some(cutout.0.clone()),
    };
    let neural = Neural::start(gpu(), || {}).unwrap();
    let scout = FacetScout::start(gpu(), neural.clone(), || {}).unwrap();
    assert_eq!(scout.view(), FacetView::default());
    // Первый кадр бросили на полпути: отвечать должен второй.
    scout.look(Some(order(0.0)));
    scout.look(Some(order(0.5)));
    scout.point([0.3, 0.4]);
    let asked = |at: Point| {
        move |view: &FacetView| view.under.as_ref().is_some_and(|(known, _)| *known == at)
    };
    let first = wait_for(&scout, asked([0.3, 0.4]));
    assert_eq!(first.study, Study::Ready);
    // Мышь пробежала мимо многих точек: ответ — о последней.
    for step in 0..20 {
        scout.point([0.3 + f64::from(step) * 0.02, 0.6]);
    }
    scout.point([0.3, 0.4]);
    scout.point([0.7, 0.6]);
    wait_for(&scout, asked([0.7, 0.6]));
    scout.point([0.3, 0.4]);
    assert_eq!(wait_for(&scout, asked([0.3, 0.4])), first);
    // Кто спросил об одной точке сам, слышит то же.
    let asked_once = |is_wanted: crate::looking::Watching<'_>| {
        facets_at(&gpu(), &neural, &order(0.5), [0.3, 0.4], is_wanted)
    };
    let (_, seen) = first.under.unwrap();
    assert_eq!(asked_once(&|_| true).unwrap(), seen);
    assert_eq!(asked_once(&|_| false), Err(EngineError::Cancelled));
    scout.look(None);
    assert_eq!(scout.view(), FacetView::default());
}

#[test]
fn a_missing_model_or_file_is_told_and_the_next_order_still_works() {
    let relief = Folder::new("relief/model.pt", "other.pt");
    let file = media(
        "facets.mkv",
        "-f lavfi -i testsrc2=s=320x180:r=30:d=1 -c:v ffv1 -pix_fmt yuv420p",
    );
    let order = FacetOrder {
        file,
        profile: None,
        at: MediaTime::ZERO,
        relief: relief.0.clone(),
        cutout: None,
    };
    let neural = Neural::start(gpu(), || {}).unwrap();
    let scout = FacetScout::start(gpu(), neural, || {}).unwrap();
    let has_failed = |view: &FacetView| matches!(view.study, Study::Failed(_));
    scout.look(Some(order.clone()));
    let view = wait_for(&scout, has_failed);
    assert!(matches!(view.study, Study::Failed(EngineError::Neural(_))));
    let lost = FacetOrder {
        file: "/нет/файла.mp4".into(),
        ..order.clone()
    };
    scout.look(Some(lost));
    wait_for(&scout, has_failed);
    std::fs::rename(relief.0.join("other.pt"), relief.0.join("model.pt")).unwrap();
    scout.look(Some(order));
    wait_for(&scout, |view| view.study == Study::Ready);
}

/// Настоящие сети на настоящем видео: печатает углы, их накладывают на кадр снаружи.
/// `FASTICREATOR_FACETS` — файл, секунда, затем точки в долях кадра, всё через пробел;
/// `FASTICREATOR_FACETS_ASPECT` — высота кадра, делённая на ширину;
/// `FASTICREATOR_RELIEF_FOLDER` и `FASTICREATOR_FOLLOW_MODEL` — папки моделей.
#[test]
#[ignore = "нужны скачанные модели и видео"]
fn real_networks_find_real_surfaces() {
    let variable = |name: &str| std::env::var(name).unwrap();
    let request = variable("FASTICREATOR_FACETS");
    let mut words = request.split_whitespace();
    let mut next = || words.next();
    let order = FacetOrder {
        file: next().unwrap().into(),
        profile: None,
        at: MediaTime::from_secs_f64(next().unwrap().parse().unwrap()),
        relief: variable("FASTICREATOR_RELIEF_FOLDER").into(),
        cutout: Some(variable("FASTICREATOR_FOLLOW_MODEL").into()),
    };
    let neural = Neural::start(gpu(), || {}).unwrap();
    let scout = FacetScout::start(gpu(), neural, || {}).unwrap();
    let clock = Instant::now();
    scout.look(Some(order));
    let view = wait_for(&scout, |view| !matches!(view.study, Study::Looking { .. }));
    println!("кадр {:?} за {:?}", view.study, clock.elapsed());
    while let Some(point) = next().zip(next()) {
        let share = [point.0, point.1].map(|share| share.parse().unwrap());
        let aspect = variable("FASTICREATOR_FACETS_ASPECT").parse().unwrap();
        let at = centered(share, aspect);
        let clock = Instant::now();
        scout.point(at);
        let view = wait_for(&scout, |view| {
            matches!(view.study, Study::Failed(_))
                || view.under.as_ref().is_some_and(|(known, _)| *known == at)
        });
        let spent = clock.elapsed().as_millis();
        let (_, facets) = view.under.unwrap();
        println!("ТОЧКА {share:?} {spent} мс, лучший {}", facets.likely);
        for facet in &facets.found {
            println!("УГЛЫ {:.2} {:?}", facet.fit, facet.corners.0);
        }
    }
}
