use super::*;

/// Квадрат со стороной 200 вокруг начала отсчёта, по часовой стрелке от левого верхнего угла.
fn square() -> Guide {
    let corners = [
        [-100.0, -100.0],
        [100.0, -100.0],
        [100.0, 100.0],
        [-100.0, 100.0],
    ];
    let next = corners.iter().cycle().skip(1);
    let sides = corners
        .iter()
        .zip(next)
        .map(|([a, b], [c, d])| [*a, *b, *c, *d]);
    Guide::new(sides.collect()).unwrap()
}

fn wall(count: u32, arrangement: Arrangement) -> CopiesLook {
    CopiesLook {
        count,
        arrangement,
        each: CopyLook::PLAIN,
        next: CopyLook::PLAIN,
        scatter: CopyScatter::default(),
        formulas: CopyFormulas::default(),
        waves: Vec::new(),
        zones: Vec::new(),
    }
}

fn along(guide: Guide, count: u32) -> CopiesLook {
    let arrangement = Arrangement::Along {
        guide: Arc::new(guide),
        slide: 0.0,
        turns_along: false,
    };
    wall(count, arrangement)
}

fn places(wall: &CopiesLook) -> Vec<[f64; 2]> {
    let copies = (0..wall.count()).map(|index| wall.copy(index).offset);
    copies
        .map(|place| place.map(|side| side.round() + 0.0))
        .collect()
}

/// Середина сетки стоит в середине клипа, а дуга идёт от первой копии до последней.
#[test]
fn a_grid_and_an_arc_stand_around_the_middle() {
    let grid = Arrangement::Grid {
        columns: 2,
        spacing: [100.0, 60.0],
    };
    let wanted = [[-50.0, -30.0], [50.0, -30.0], [-50.0, 30.0], [50.0, 30.0]];
    assert_eq!(places(&wall(4, grid)), wanted);

    let arc = Arrangement::Circle {
        radius: 50.0,
        start_degrees: 0.0,
        arc_degrees: 180.0,
        turns_along: false,
    };
    assert_eq!(
        places(&wall(3, arc)),
        [[0.0, -50.0], [50.0, 0.0], [0.0, 50.0]]
    );
}

/// По замкнутому краю последняя копия не ложится на первую. Верёвка с концами в одной точке — линия: её занимают от конца
/// до конца.
#[test]
fn only_a_closed_edge_has_no_ends() {
    let corners = [
        [-100.0, -100.0],
        [100.0, -100.0],
        [100.0, 100.0],
        [-100.0, 100.0],
    ];
    assert!(square().is_closed());
    assert_eq!(places(&along(square(), 4)), corners);

    let rope = square().opened();
    assert!(!rope.is_closed());
    let hung = places(&along(rope.clone(), 5));
    assert_eq!(hung[..4], corners);
    assert_eq!(hung[0], hung[4]);
    let moved = rope.placed([1.0, 0.0, 0.0, 1.0, 10.0, 0.0]).unwrap();
    assert!(!moved.is_closed(), "сдвиг концы не связывает");
}

/// Сетка закрывает фигуру целиком. Копию за её краем не видно, а по крайним номерам узнаётся, где стена кончается.
#[test]
fn a_filled_shape_hides_what_is_outside() {
    let turned = square()
        .placed([0.7, -0.7, 0.7, 0.7, 30.0, 0.0])
        .expect("поворот ничего не сжимает");
    let arrangement = Arrangement::inside(Arc::new(turned), [20.0, 20.0]);
    let wall = wall(arrangement.usual_count(), arrangement);
    let seen = |index: &u32| wall.copy(*index).opacity > 0.0;
    let inside = (0..wall.count()).filter(seen).count();
    // Повёрнутый на 45° квадрат занимает половину прямоугольника вокруг себя.
    let share = inside as f64 / f64::from(wall.count());
    assert!((share - 0.5).abs() < 0.1, "{share}");

    let farthest = |indexes: &[u32]| {
        let places = indexes.iter().map(|index| wall.copy(*index).offset[0]);
        places.fold(f64::MIN, f64::max)
    };
    let all: Vec<u32> = (0..wall.count()).filter(seen).collect();
    let outposts = wall.outposts();
    assert!(outposts.iter().all(seen));
    assert!(outposts.len() < all.len(), "крайних меньше, чем всех");
    assert_eq!(farthest(&outposts), farthest(&all));
}

#[test]
fn a_shape_without_a_line_is_not_a_guide() {
    assert_eq!(Guide::new(Vec::new()), None);
    assert_eq!(Guide::new(vec![[5.0, 5.0, 5.0, 5.0]]), None);
    assert_eq!(Guide::new(vec![[0.0, 0.0, f32::INFINITY, 0.0]]), None);
    assert_eq!(square().placed([0.0; 6]), None, "сжата в точку");
}
