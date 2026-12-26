//! Частицы встречают соседей: садятся на них, уходят за них и летят с них.
use super::*;

/// Частицы из [`Snow`], которые встречают соседей.
#[derive(Clone, Debug)]
pub(crate) struct Meeting {
    pub(crate) snow: Snow,
    pub(crate) landing: DustLanding,
    /// Чужая картинка вместо линии сверху.
    pub(crate) origin: Option<DustOrigin>,
}

impl DustSource for Meeting {
    fn plan(&self, at: Moment<'_>) -> DustPlan {
        self.snow.plan(at)
    }

    fn clock(&self, at: Moment<'_>) -> i64 {
        self.snow.clock(at)
    }

    fn step(&self, number: u32, shown: Moment<'_>) -> DustStep {
        let sample = |number: u32| seconds(f64::from(number) / 60.0);
        let first = number & !1;
        let step = self.snow.step(number, shown);
        DustStep {
            origin: self.origin.clone().unwrap_or(step.origin.clone()),
            meeting: Some(DustMeeting {
                from: sample(first),
                to: sample(first + 2),
                laid: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                landing: self.landing,
            }),
            ..step
        }
    }

    fn look_at(&self, at: Moment<'_>) -> DustLook {
        self.snow.look_at(at)
    }

    fn picture_place(&self, _: Moment<'_>) -> Option<[f64; 4]> {
        None
    }

    fn listens_outside(&self) -> bool {
        false
    }
}

/// Прямой дождь: летит ровно вниз, и видно, кого он задел.
pub(crate) fn rain(kind: LandingKind) -> Meeting {
    let mut snow = snow();
    snow.step = DustStep {
        rate: 200.0,
        spread_degrees: 0.0,
        speed: 120.0,
        speed_random: 0.0,
        life: 2.0,
        life_random: 0.0,
        depth: 0.0,
        drag: 0.0,
        gravity: [0.0, 0.0],
        swirl: 0.0,
        ..snow.step
    };
    snow.look = DustLook {
        size: 4.0,
        size_random: 0.0,
        fade_out: 0.0,
        depth: 0.0,
        ..snow.look
    };
    snow.plan = DustPlan {
        crowd: 2000,
        longest_life: 6.0,
        seed: 7,
    };
    Meeting {
        snow,
        landing: DustLanding {
            kind,
            stands_at: 0.0,
            reach: 10.0,
            bounce: 0.5,
            grip: 0.5,
            push: 1.0,
            melts: 0.05,
            stays: 4.0,
            heap: 0.0,
        },
        origin: None,
    }
}

/// Едет с постоянной скоростью, точек в секунду.
#[derive(Debug)]
struct Riding([f64; 2]);

impl StyleSource for Riding {
    fn visual_at(&self, at: Moment<'_>) -> VisualStyle {
        let passed = at.at.as_secs_f64();
        VisualStyle {
            offset_x: self.0[0] * passed,
            offset_y: self.0[1] * passed,
            ..VisualStyle::default()
        }
    }

    fn gain_at(&self, _: MediaTime) -> f32 {
        1.0
    }
}

/// Полка посреди кадра.
fn shelf(size: [f64; 2], middle: [f64; 2]) -> VisualClip {
    let look = ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size,
        shift: middle,
        fill: Some(ShapeInk::Flat([1.0, 0.0, 0.0, 1.0])),
        line: None,
    };
    let content = VisualContent::Shape(ShapeContent::Constant(Box::new(look)));
    let mut clip = clip(9, content, VisualStyle::default());
    clip.range.end = seconds(20.0);
    clip
}

fn on_track(clip: VisualClip) -> Vec<VisualTrack> {
    vec![VisualTrack {
        clips: vec![clip],
        transitions: Vec::new(),
    }]
}

/// Монтаж из одних частиц: сами соседи не нарисованы, и свет в кадре — только от частиц.
pub(crate) fn montage_of(meeting: &Meeting, neighbours: DustNeighbours) -> Timeline {
    let content = VisualContent::Dust(DustContent::new(meeting.clone(), neighbours));
    let mut clip = clip(1, content, VisualStyle::default());
    clip.range.end = seconds(20.0);
    let mut timeline = timeline(vec![vec![clip]]);
    timeline.duration = seconds(20.0);
    timeline
}

fn landing_on(clip: VisualClip) -> DustNeighbours {
    DustNeighbours {
        lands_on: on_track(clip),
        ..DustNeighbours::default()
    }
}

/// Сколько светится в прямоугольнике кадра; место и стороны — в точках от середины.
pub(crate) fn lit(pixels: &Pixels, [x, y]: [f64; 2], [width, height]: [f64; 2]) -> usize {
    let sides = [f64::from(CANVAS.width), f64::from(CANVAS.height)];
    let mut count = 0;
    for row in 0..height as u32 {
        for column in 0..width as u32 {
            let at = [
                (x - width / 2.0 + f64::from(column) + 0.5) / sides[0] + 0.5,
                (y - height / 2.0 + f64::from(row) + 0.5) / sides[1] + 0.5,
            ];
            count += usize::from(pixels.at(at[0], at[1])[0] > 100);
        }
    }
    count
}

const SHELF: [f64; 2] = [100.0, 40.0];

/// Под полкой сухо, на ней лежит, а мимо неё льёт как прежде.
#[test]
fn particles_land_on_a_shelf_and_the_place_under_it_stays_dry() {
    let meeting = rain(LandingKind::Stays);
    let timeline = montage_of(&meeting, landing_on(shelf(SHELF, [0.0, 0.0])));
    let pixels = shoot(&mut renderer(), &timeline, 4.0);
    assert_eq!(lit(&pixels, [0.0, 50.0], [80.0, 40.0]), 0, "под полкой");
    assert_eq!(lit(&pixels, [0.0, 0.0], [80.0, 30.0]), 0, "внутри полки");
    let top = lit(&pixels, [0.0, -20.0], [90.0, 6.0]);
    assert!(top > 250, "на полке: {top}");
    assert!(lit(&pixels, [-110.0, 50.0], [60.0, 40.0]) > 20, "мимо");
    // Без полки льёт и там.
    let open = montage_of(&meeting, DustNeighbours::default());
    let open = shoot(&mut renderer(), &open, 4.0);
    assert!(lit(&open, [0.0, 50.0], [80.0, 40.0]) > 20);
}

/// Растаявшие исчезают сразу, отскочившие летят вверх, а быстрые капли полку не пробивают.
#[test]
fn melting_and_bouncing_differ_and_nothing_flies_through() {
    let on_top = |kind, speed| {
        let mut meeting = rain(kind);
        meeting.snow.step.speed = speed;
        let timeline = montage_of(&meeting, landing_on(shelf(SHELF, [0.0, 0.0])));
        let pixels = shoot(&mut renderer(), &timeline, 4.0);
        assert_eq!(
            lit(&pixels, [0.0, 50.0], [80.0, 40.0]),
            0,
            "{kind:?} {speed}"
        );
        lit(&pixels, [0.0, -20.0], [90.0, 6.0])
    };
    let [melted, stayed] = [LandingKind::Melts, LandingKind::Stays].map(|kind| on_top(kind, 120.0));
    assert!(melted * 4 < stayed, "{melted} и {stayed}");
    // За один шаг такая капля пролетает половину полки.
    on_top(LandingKind::Stays, 1200.0);
    on_top(LandingKind::Bounces, 1200.0);

    // Отскочившие встречают падающих: над полкой света больше, чем рядом с ней.
    let meeting = rain(LandingKind::Bounces);
    let timeline = montage_of(&meeting, landing_on(shelf(SHELF, [0.0, 0.0])));
    let pixels = shoot(&mut renderer(), &timeline, 4.0);
    let above = lit(&pixels, [0.0, -45.0], [90.0, 40.0]);
    let beside = lit(&pixels, [-110.0, -45.0], [90.0, 40.0]);
    assert!(above as f64 > beside as f64 * 1.5, "{above} и {beside}");
}

/// Севшие едут вместе с предметом, а не остаются висеть там, где сели.
#[test]
fn landed_particles_ride_with_the_shelf() {
    let meeting = rain(LandingKind::Stays);
    let mut moving = shelf(SHELF, [-60.0, 0.0]);
    moving.style = Arc::new(Riding([25.0, 6.0]));
    let timeline = montage_of(&meeting, landing_on(moving));
    let pixels = shoot(&mut renderer(), &timeline, 4.0);
    // Полка уехала из (−60, 0) в (40, 24).
    let on_it = lit(&pixels, [40.0, 4.0], [90.0, 6.0]);
    assert!(on_it > 200, "{on_it}");
    assert_eq!(lit(&pixels, [40.0, 26.0], [80.0, 30.0]), 0, "внутри полки");
}

/// Висящая пыль разлетается от руки: она уносит частицы перед собой, и за ней чисто.
#[test]
fn a_moving_hand_pushes_the_dust() {
    let dust = |speed: f64| {
        let mut meeting = rain(LandingKind::Bounces);
        let step = &mut meeting.snow.step;
        // Висит на месте по всему кадру.
        (step.speed, step.rate, step.life) = (0.0, 1500.0, 6.0);
        step.origin = DustOrigin::Box;
        (step.place, step.sides) = ([0.0, 0.0], [300.0, 160.0]);
        meeting.snow.plan.crowd = 4000;
        let mut hand = shelf([24.0, 220.0], [-150.0, 0.0]);
        hand.style = Arc::new(Riding([speed, 0.0]));
        montage_of(&meeting, landing_on(hand))
    };
    let passed = shoot(&mut renderer(), &dust(60.0), 3.0);
    // Рука прошла от −150 до 30.
    let swept = lit(&passed, [-20.0, 0.0], [40.0, 120.0]);
    let ahead = lit(&passed, [70.0, 0.0], [40.0, 120.0]);
    assert!(ahead > swept * 2, "позади {swept}, впереди {ahead}");
}

/// Дальние частицы уходят за спину, а ближние видны поверх.
#[test]
fn far_particles_go_behind_and_near_ones_stay_in_front() {
    let seen = |depth: f64, stands_at: f64| {
        let mut meeting = rain(LandingKind::Melts);
        meeting.snow.step.depth = depth;
        (meeting.snow.look.depth, meeting.snow.look.stands_at) = (depth, stands_at);
        let neighbours = DustNeighbours {
            hides: on_track(shelf(SHELF, [0.0, 0.0])),
            ..DustNeighbours::default()
        };
        let timeline = montage_of(&meeting, neighbours);
        let pixels = shoot(&mut renderer(), &timeline, 4.0);
        assert!(lit(&pixels, [0.0, 50.0], [80.0, 40.0]) > 10, "под полкой");
        lit(&pixels, [0.0, 0.0], [90.0, 30.0])
    };
    let [all, behind, half] = [seen(400.0, 200.0), seen(400.0, -201.0), seen(400.0, 0.0)];
    assert_eq!(behind, 0);
    assert!(half * 4 > all && half * 4 < all * 3, "{half} из {all}");
    // Плоское облако уходит за спину целиком.
    assert_eq!(seen(0.0, 0.0), 0);
}

/// Частицы рождаются на картинке соседа: на всей или только на её краю.
#[test]
fn particles_are_born_on_a_picture() {
    let born = |origin| {
        let mut meeting = rain(LandingKind::Melts);
        meeting.snow.step.speed = 0.0;
        meeting.snow.step.rate = 900.0;
        meeting.origin = Some(origin);
        let neighbours = DustNeighbours {
            born_on: on_track(shelf([100.0, 60.0], [40.0, 20.0])),
            ..DustNeighbours::default()
        };
        shoot(&mut renderer(), &montage_of(&meeting, neighbours), 2.0)
    };
    let [inside, edge] = [DustOrigin::PictureInside, DustOrigin::PictureEdge].map(born);
    assert!(lit(&inside, [40.0, 20.0], [60.0, 30.0]) > 500);
    assert_eq!(lit(&edge, [40.0, 20.0], [80.0, 40.0]), 0, "середина");
    assert!(lit(&edge, [40.0, -10.0], [100.0, 8.0]) > 200, "край");
    for pixels in [&inside, &edge] {
        assert_eq!(lit(pixels, [-80.0, 0.0], [120.0, 170.0]), 0, "мимо");
    }
}

/// Прыжок, проигрывание и ход назад дают один и тот же кадр и рядом с движущимся предметом.
#[test]
fn a_meeting_looks_the_same_whichever_way_it_was_reached() {
    let meeting = rain(LandingKind::Stays);
    let mut moving = shelf(SHELF, [-60.0, 0.0]);
    moving.style = Arc::new(Riding([25.0, 6.0]));
    let timeline = montage_of(&meeting, landing_on(moving));
    let jumped = shoot(&mut renderer(), &timeline, 3.0);
    let mut played = renderer();
    let mut last = None;
    for frame in 0..=90 {
        last = Some(shoot(&mut played, &timeline, f64::from(frame) / 30.0));
    }
    assert!(last.unwrap() == jumped, "проигрывание");
    let drawn = played.dust.sights;
    shoot(&mut played, &timeline, 4.0);
    assert!(shoot(&mut played, &timeline, 3.0) == jumped, "назад");
    // Готовые силуэты второй раз не рисуют: за секунду их прибавилось тридцать.
    assert!(played.dust.sights - drawn <= 32, "{drawn}");
}

/// Неподвижному предмету хватает одного силуэта на всё время.
#[test]
fn a_still_neighbour_is_drawn_once() {
    let meeting = rain(LandingKind::Stays);
    let timeline = montage_of(&meeting, landing_on(shelf(SHELF, [0.0, 0.0])));
    let mut renderer = renderer();
    shoot(&mut renderer, &timeline, 4.0);
    assert_eq!(renderer.dust.sights, 1);
}
