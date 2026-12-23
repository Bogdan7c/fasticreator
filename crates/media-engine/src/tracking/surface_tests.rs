#![allow(clippy::unwrap_used)]
//! Подгонка плоскости по точкам: без видеокарты и видео.
use super::*;

const HOME: [f64; 2] = [400.0, 300.0];
const SIZE: [f64; 2] = [200.0, 120.0];

fn home() -> Quad {
    Quad::upright(HOME, SIZE)
}

/// Наклонённая рамка: правый край дальше левого.
fn tilted() -> Quad {
    Quad([
        [310.0, 236.0],
        [488.0, 262.0],
        [492.0, 340.0],
        [306.0, 372.0],
    ])
}

/// Точки сеткой по всей рамке, `miss` добавляет им промах по номеру.
fn pairs(plane: &Projection, miss: impl Fn(usize) -> [f64; 2]) -> Vec<Pair> {
    (0..120)
        .map(|index| {
            let share = [(index % 12) as f64 / 11.0, (index / 12) as f64 / 9.0];
            let before = [0, 1].map(|axis| HOME[axis] + (share[axis] - 0.5) * SIZE[axis]);
            let (after, off) = (plane.apply(before).unwrap(), miss(index));
            Pair {
                before,
                after: [after[0] + off[0], after[1] + off[1]],
            }
        })
        .collect()
}

fn worst_corner(found: &Quad, known: &Quad) -> f64 {
    let away = |(a, b): (&[f64; 2], &[f64; 2])| (a[0] - b[0]).hypot(a[1] - b[1]);
    found.0.iter().zip(&known.0).map(away).fold(0.0, f64::max)
}

/// Промах, который не повторяется от точки к точке, но одинаков от запуска к запуску.
fn noise(index: usize) -> [f64; 2] {
    let wave = |share: f64| (index as f64 * share).sin() * 0.3;
    [wave(12.9898), wave(78.233)]
}

#[test]
fn a_tilt_is_found_from_the_points_alone() {
    let plane = Projection::between(&home(), &tilted()).unwrap();
    let mut surface = Surface::new(home());
    assert!(surface.refine(
        &mut Flat::first(),
        &pairs(&plane, noise),
        &Motion::STILL,
        2.0
    ));
    let miss = worst_corner(&surface.corners(), &tilted());
    assert!(miss < 0.5, "{miss}: {:?}", surface.corners());
}

#[test]
fn points_of_the_background_do_not_bend_the_plane() {
    // Предмет наклоняется понемногу, а треть точек всё время едет вместе с фоном.
    let mut surface = Surface::new(home());
    let mut shown = home();
    for step in 1..=10 {
        let share = f64::from(step) / 10.0;
        shown = Quad(std::array::from_fn(|corner| {
            let (from, to) = (home().0[corner], tilted().0[corner]);
            [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * share)
        }));
        let plane = Projection::between(&home(), &shown).unwrap();
        let points = pairs(&plane, |index| match index % 3 {
            0 => [-25.0 * share, 14.0 * share],
            _ => noise(index),
        });
        surface.refine(&mut Flat::first(), &points, &Motion::STILL, 2.0);
    }
    let miss = worst_corner(&surface.corners(), &shown);
    assert!(miss < 1.0, "{miss}");
}

#[test]
fn without_points_the_tilt_rides_along() {
    let plane = Projection::between(&home(), &tilted()).unwrap();
    let mut surface = Surface::new(home());
    let few = &pairs(&plane, noise)[..10];
    let still = surface;
    assert!(!surface.refine(&mut Flat::first(), few, &Motion::STILL, 2.0));
    assert_eq!(surface, still, "по горстке точек наклон не меняется");
    assert!(surface.refine(
        &mut Flat::first(),
        &pairs(&plane, noise),
        &Motion::STILL,
        2.0
    ));
    let before = surface.corners();
    surface.carry(&Motion::STILL, &Motion::shift([30.0, -5.0]));
    let moved = before.map(|[x, y]| [x + 30.0, y - 5.0]);
    assert!(worst_corner(&surface.corners(), &moved) < 1e-6);
}

#[test]
fn a_crowd_without_a_plane_is_not_one() {
    let mut surface = Surface::new(home());
    let scattered = pairs(&Projection::STILL, |index| {
        noise(index * 7).map(|part| part * 130.0)
    });
    assert!(!surface.refine(&mut Flat::first(), &scattered, &Motion::STILL, 2.0));
    assert_eq!(surface, Surface::new(home()));
}

#[test]
fn a_plane_seen_from_its_edge_is_not_believed() {
    // Рамка сжалась почти в линию, а размер предмета по обычному движению прежний.
    let edge = Quad([
        [300.0, 298.0],
        [500.0, 298.0],
        [500.0, 304.0],
        [300.0, 304.0],
    ]);
    let plane = Projection::between(&home(), &edge).unwrap();
    let mut surface = Surface::new(home());
    let points = pairs(&plane, |_| [0.0; 2]);
    assert!(!surface.refine(&mut Flat::first(), &points, &Motion::STILL, 2.0));
}

#[test]
fn a_handful_of_chance_matches_is_not_the_plane() {
    let mut surface = Surface::new(home());
    let mut look = Flat::first();
    let all = pairs(&Projection::STILL, noise);
    surface.begin_frame();
    assert!(surface.refine(&mut look, &all, &Motion::STILL, 2.0));
    // Прежних точек почти не осталось, а оставшиеся складно лежат на другой плоскости.
    let other = Projection::between(&home(), &tilted()).unwrap();
    let few: Vec<Pair> = pairs(&other, noise).into_iter().step_by(6).collect();
    let before = surface.corners();
    for frame in 1..=8 {
        surface.begin_frame();
        assert!(!surface.refine(&mut look, &few, &Motion::STILL, 2.0));
        assert_eq!(surface.is_sure(), frame <= 4, "кадр {frame}");
    }
    assert_eq!(surface.corners(), before);
    surface.begin_frame();
    assert!(surface.refine(&mut look, &all, &Motion::STILL, 2.0));
    assert!(surface.is_sure(), "точки вернулись");
}

#[test]
fn a_look_remembered_with_a_wrong_tilt_does_not_confirm_itself() {
    let mut surface = Surface::new(home());
    surface.doubt();
    let mut look = surface.flat();
    let points = pairs(&Projection::STILL, noise);
    surface.begin_frame();
    assert!(surface.refine(&mut look, &points, &Motion::STILL, 2.0));
    assert!(!surface.is_sure(), "углы едут, но верить им рано");
    assert!(surface.refine(&mut Flat::first(), &points, &Motion::STILL, 2.0));
    assert!(surface.is_sure(), "первый кадр узнан");
}

#[test]
fn a_curved_object_is_held_by_its_first_look_without_jumps() {
    let plane = Projection::between(&home(), &tilted()).unwrap();
    // Бока подушки ближе к камере, чем края: точки расходятся с плоскостью до семи пикселей.
    let bulge = |index: usize| [0.0, 7.0 * ((index % 12) as f64 / 11.0 * 9.0).sin()];
    let pairs = pairs(&plane, bulge);
    let mut first = Flat::first();
    let mut surface = Surface::new(home());
    // Углы уже уплыли: стоят на десять пикселей в стороне.
    let drifted = tilted().map(|[x, y]| [x + 10.0, y - 4.0]);
    surface.plane = Projection::between(&home(), &drifted).unwrap();
    assert!(
        !surface.refine(&mut first, &pairs, &Motion::STILL, 1.5),
        "на плоскость не ложатся"
    );
    let mut misses = Vec::new();
    for _ in 0..200 {
        let before = surface.corners();
        assert!(surface.hold(&mut first, &pairs, &Motion::STILL, 1.5));
        let now = surface.corners();
        assert!(worst_corner(&now, &before) < 1.3, "за кадр углы не прыгают");
        misses.push(worst_corner(&now, &tilted()));
    }
    // Средняя плоскость не точнее самих точек, зато ошибка меньше их разброса и больше не растёт.
    assert!(misses[40] < 7.0, "{}", misses[40]);
    assert!(
        (misses[199] - misses[40]).abs() < 0.1,
        "{} {}",
        misses[40],
        misses[199]
    );
}

#[test]
fn a_long_chain_of_looks_is_not_trusted_until_the_first_one_is_met_again() {
    let mut surface = Surface::new(home());
    let points = pairs(&Projection::STILL, noise);
    // Вид раз за разом запоминают заново, а первый кадр больше не узнаётся.
    for link in 1..=LONGEST_CHAIN + 3 {
        let mut look = surface.flat();
        surface.begin_frame();
        assert!(surface.refine(&mut look, &points, &Motion::STILL, 2.0));
        assert_eq!(surface.is_sure(), link <= LONGEST_CHAIN, "вид {link}");
    }
    assert!(surface.hold(&mut Flat::first(), &points, &Motion::STILL, 2.0));
    assert!(surface.is_sure(), "сверились с первым кадром");
}
