//! Разбитая картинка: целая рисуется как обычная, осколки стоят там, где их тела, а швов между сросшимися не видно.
use super::*;
use crate::timeline::{Breakable, SHARD_RECORDS};

/// Левая и правая половина прямоугольника восемьдесят на сорок точек. Единица расчёта — десять точек.
fn halves() -> Vec<[f32; 4]> {
    let mut cells = Vec::new();
    for side in [-1.0_f32, 1.0] {
        // Середина половины, её четыре стороны: наружу смотрят три, четвёртая — шов.
        let corners = [[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]];
        let normals = [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]];
        let seam = if side < 0.0 { 1 } else { 3 };
        let outer = (0..4).filter(|number| *number != seam);
        let outer: u32 = outer.map(|number| 1 << number).sum();
        let mut own = vec![[2.0 * side, 0.0, (4 | outer << 4) as f32, 1.0]];
        own.extend((0..4).map(|number| {
            let ([x, y], [right, down]) = (corners[number], normals[number]);
            [right, down, x, y]
        }));
        own.resize(SHARD_RECORDS, [0.0; 4]);
        cells.extend(own);
    }
    cells
}

const HELD_ON: f32 = 1.0;
const FREE: f32 = 2.0;

/// Прямоугольник, у которого тело целого стоит в `whole`, а половины — где сказано: место, поворот и что с ними стало.
fn broken(whole: [f32; 4], shards: [[f32; 4]; 2], edges: f32) -> VisualClip {
    let gpu = gpu();
    let plan = SkeletonPlan::Breakable(vec![Some(Breakable {
        whole: Bearer {
            body: 0,
            rest: [0.0, 0.0, 0.0],
            released: 0,
        },
        shards: 1..3,
        cells: 0,
        middle: [0.0; 2],
        pixels: [UNITS.pixels; 2],
        size: 1.0,
        bounds: [[-4.0, -2.0], [4.0, 2.0]],
    })]);
    let records = [whole, shards[0], shards[1]].map(|[x, y, turn, fate]| {
        let [x, y] = counted([x, y]);
        [x, y, turn, fate]
    });
    let mut posture = posture(&plan, &records, &records, 0.0);
    posture.after = posture.after.with_shards(&gpu, &halves()).unwrap();
    let look = FallLook::Broken { posture, edges };
    fallen(plate([80.0, 40.0]), look, 0.0)
}

fn whole_at(fate: f32) -> [f32; 4] {
    [0.0, 0.0, 0.0, fate]
}

/// Пока не ударили, картинка та же, что без физики, до последней точки.
#[test]
fn an_unbroken_object_is_the_same_picture() {
    let still = shoot_at(plate([80.0, 40.0]), 0.5);
    let laid = shoot_at(broken(whole_at(0.0), [[0.0; 4]; 2], 1.0), 0.5);
    for at in [
        [0.0, 0.0],
        [39.0, 19.0],
        [41.0, 0.0],
        [-39.0, -19.0],
        [0.0, 21.0],
    ] {
        assert_eq!(point(&still, at), point(&laid, at), "{at:?}");
    }
}

/// Половины, которые стоят на своих местах, складываются в целое без щели, а разъехавшиеся показывают каждая своё.
#[test]
fn shards_stand_where_their_bodies_are() {
    let together = [[-20.0, 0.0, 0.0, HELD_ON], [20.0, 0.0, 0.0, HELD_ON]];
    let pixels = shoot_at(broken(whole_at(HELD_ON), together, 0.0), 0.5);
    for x in [-30.0, -1.0, 0.0, 1.0, 30.0] {
        assert_eq!(point(&pixels, [x, 0.0]), SEEN_RED, "шов у {x}");
    }
    // Левая уехала вниз и встала торчком, правой больше нет.
    let turn = std::f32::consts::FRAC_PI_2;
    let apart = [[-40.0, 50.0, turn, FREE], [20.0, 0.0, 0.0, 0.0]];
    let pixels = shoot_at(broken(whole_at(FREE), apart, 0.0), 0.5);
    for (at, seen) in [
        ([-40.0, 50.0], SEEN_RED),
        ([-40.0, 68.0], SEEN_RED),
        ([-58.0, 50.0], SEEN_RED),
        ([-40.0, 72.0], BLACK),
        ([0.0, 0.0], BLACK),
        ([20.0, 0.0], BLACK),
    ] {
        assert_eq!(point(&pixels, at), seen, "{at:?}");
    }
}

/// Грань у скола светлее или темнее самой картинки, а середина осколка остаётся своего цвета.
#[test]
fn broken_edges_catch_the_light() {
    let apart = [[-30.0, 0.0, 0.0, FREE], [30.0, 0.0, 0.0, FREE]];
    let pixels = shoot_at(broken(whole_at(FREE), apart, 1.0), 0.5);
    let sum = |at| {
        point(&pixels, at)
            .iter()
            .map(|side| u32::from(*side))
            .sum::<u32>()
    };
    let plain = sum([-30.0, 0.0]);
    assert_eq!(point(&pixels, [-30.0, 0.0]), SEEN_RED);
    // Скол левой половины смотрит вправо, от света, скол правой — влево, к нему.
    assert!(sum([-11.0, 0.0]) < plain, "{} и {plain}", sum([-11.0, 0.0]));
    assert!(sum([11.0, 0.0]) > plain, "{} и {plain}", sum([11.0, 0.0]));
}

/// Рамка для окна: вокруг целого, пока оно цело, и вокруг всех осколков потом.
#[test]
fn the_outline_follows_what_is_left() {
    let gpu = gpu();
    let glance = Glance::build(&gpu).unwrap();
    let ring = |whole, shards| {
        let clip = broken(whole, shards, 0.0);
        let at = Moment::from(MediaTime::from_secs_f64(0.5));
        let Some(FallLook::Broken { posture, .. }) = clip.fall_at(at).map(|fall| fall.look) else {
            panic!("клип не бьётся");
        };
        let rings = glance.rings(&gpu, &posture).unwrap();
        assert_eq!(rings.len(), 1);
        rings[0]
            .iter()
            .map(|corner| corner.map(f32::round))
            .collect::<Vec<_>>()
    };
    let around = |[left, top, right, bottom]: [f32; 4]| {
        vec![[left, top], [right, top], [right, bottom], [left, bottom]]
    };
    let still = ring([10.0, 0.0, 0.0, 0.0], [[0.0; 4]; 2]);
    assert_eq!(still, around([-30.0, -20.0, 50.0, 20.0]));
    let apart = [[-40.0, 50.0, 0.0, FREE], [20.0, 0.0, 0.0, FREE]];
    assert_eq!(
        ring(whole_at(FREE), apart),
        around([-60.0, -20.0, 40.0, 70.0])
    );
}
