//! Копии и частицы на предметах, которые ведёт физика. Образец каждый раз один: та же фигура, которую на то же место
//! поставил процессор.
use super::{super::meeting, *};
use meeting::{Meeting, lit, montage_of, rain};

const STILL: FlatRows = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

fn carrier(look: FallLook) -> Carrier {
    let FallLook::Rigid { posture, part } = look else {
        panic!("тело твёрдое");
    };
    Carrier { posture, part }
}

/// Тело отпустили в точке `from`, а теперь оно в точке `to` и повернулось на четверть.
fn turned(from: [f32; 2], to: [f32; 2]) -> (Carrier, [f64; 6]) {
    let now = record(to, 1.0);
    let [from_x, from_y] = from.map(f64::from);
    let [x, y] = to.map(f64::from);
    // Четверть оборота: вправо становится вниз.
    let way = [0.0, -1.0, 1.0, 0.0, x + from_y, y - from_x];
    (carrier(rigid(from, now, now, 0.0)), way)
}

fn lead(source: Option<Carrier>) -> GuideLead {
    GuideLead {
        line: None,
        source,
        own: None,
        to_frame: STILL,
        pace: 0.0,
    }
}

fn along(guide: Guide, count: u32) -> CopiesLook {
    CopiesLook {
        count,
        arrangement: Arrangement::Along {
            guide: Arc::new(guide),
            slide: 0.0,
            turns_along: true,
        },
        each: CopyLook::PLAIN,
        next: CopyLook::PLAIN,
        scatter: CopyScatter::default(),
        formulas: CopyFormulas::default(),
        waves: Vec::new(),
        zones: Vec::new(),
    }
}

/// Стена и тот, кто везёт фигуру под ней.
#[derive(Debug)]
struct Wall(CopiesLook, Option<GuideLead>);

impl CopiesSource for Wall {
    fn copies_at(&self, _: Moment<'_>) -> CopiesLook {
        self.0.clone()
    }

    fn lead_at(&self, _: Moment<'_>) -> Option<GuideLead> {
        self.1.clone()
    }
}

/// Чёрточки: по ним видно и место, и поворот.
fn dashes(look: CopiesLook) -> VisualClip {
    led_dashes(look, None)
}

fn led_dashes(look: CopiesLook, lead: impl Into<Option<GuideLead>>) -> VisualClip {
    let mut clip = plate([14.0, 4.0]);
    clip.copies = Some(Arc::new(Wall(look, lead.into())));
    clip
}

/// Точек кадра, которые светятся только на одной из картинок, и сколько их светится на первой.
fn differing(one: &Pixels, other: &Pixels) -> (usize, usize) {
    let (mut apart, mut whole) = (0, 0);
    for y in 0..CANVAS.height {
        for x in 0..CANVAS.width {
            let at = [
                (f64::from(x) + 0.5) / f64::from(CANVAS.width),
                (f64::from(y) + 0.5) / f64::from(CANVAS.height),
            ];
            let [first, second] = [one, other].map(|own| own.at(at[0], at[1])[0] > 100);
            apart += usize::from(first != second);
            whole += usize::from(first);
        }
    }
    (apart, whole)
}

fn assert_same(one: &Pixels, other: &Pixels) {
    let (apart, whole) = differing(one, other);
    assert!(whole > 100, "что-то видно: {whole}");
    // Край копии может лечь ровно между точками кадра.
    assert!(apart * 50 < whole, "{apart} из {whole}");
}

fn corner() -> Guide {
    Guide::new(vec![[-50.3, -20.2, 20.4, -20.2], [20.4, -20.2, 20.4, 30.6]]).unwrap()
}

/// Копии вдоль фигуры, которая упала, стоят на ней и повёрнуты вместе с ней, в чьих бы точках её ни описали.
#[test]
fn copies_stay_on_a_fallen_shape() {
    let (body, way) = turned([-10.0, 5.0], [15.0, 10.0]);
    let still = shoot_at(dashes(along(corner(), 6)), 0.5);
    let wanted = shoot_at(dashes(along(corner().placed(way).unwrap(), 6)), 0.5);
    let led = lead(Some(body.clone()));
    let seen = shoot_at(led_dashes(along(corner(), 6), led.clone()), 0.5);
    assert_same(&wanted, &seen);
    assert!(differing(&still, &seen).0 > 100, "фигура правда уехала");

    // Стена сама вдвое меньше и сдвинута, а копии всё равно на фигуре.
    let onto = [0.5, 0.0, 0.0, 0.5, -10.0, 4.0];
    let style = VisualStyle {
        scale_x: 2.0,
        scale_y: 2.0,
        offset_x: 20.0,
        offset_y: -8.0,
        ..VisualStyle::default()
    };
    let half = VisualClip {
        copies: led_dashes(along(corner().placed(onto).unwrap(), 6), led.placed(onto)).copies,
        ..clip(1, plate([7.0, 2.0]).content, style)
    };
    assert_same(&wanted, &shoot_at(half, 0.5));
}

/// Фигура и стена едут за одним телом: вместе они сдвигаются один раз, а не два.
#[test]
fn a_wall_and_its_shape_ride_the_same_body() {
    let (body, way) = turned([-10.0, 5.0], [15.0, 10.0]);
    let led = GuideLead {
        own: Some(body.clone()),
        ..lead(Some(body.clone()))
    };
    let look = FallLook::Rigid {
        posture: body.posture,
        part: body.part,
    };
    let seen = shoot_at(fallen(led_dashes(along(corner(), 6), led), look, 0.0), 0.5);
    let wanted = shoot_at(dashes(along(corner().placed(way).unwrap(), 6)), 0.5);
    assert_same(&wanted, &seen);
}

/// Копии, которые заполняют упавшую фигуру, приклеены к ней.
#[test]
fn a_filled_shape_carries_its_copies() {
    let square = [[-30.0, -30.0], [30.0, -30.0], [30.0, 30.0], [-30.0, 30.0]];
    let next = square.iter().cycle().skip(1);
    let segments = square
        .iter()
        .zip(next)
        .map(|([a, b], [c, d])| [*a, *b, *c, *d]);
    let guide = Guide::new(segments.collect()).unwrap();
    let filled = |guide: Guide| {
        let arrangement = Arrangement::inside(Arc::new(guide), [20.0, 12.0]);
        CopiesLook {
            count: arrangement.usual_count(),
            arrangement,
            ..along(corner(), 1)
        }
    };
    let (body, _) = turned([0.0, 0.0], [60.0, 0.0]);
    let seen = shoot_at(led_dashes(filled(guide.clone()), lead(Some(body))), 0.5);
    // Строки сетки стали столбцами, и каждая чёрточка стоит стоймя.
    let still = shoot_at(dashes(filled(guide)), 0.5);
    let lit = |pixels: &Pixels, [x, y]: [f64; 2]| point(pixels, [x, y]) == SEEN_RED;
    let mut checked = 0;
    for y in (-30..30).step_by(3) {
        for x in (-30..30).step_by(3) {
            let at = [f64::from(x) + 0.25, f64::from(y) + 0.25];
            let ridden = [60.0 - at[1], at[0]];
            checked += usize::from(lit(&still, at));
            // У самого края чёрточки поворот меняет, какая из соседних точек закрашена.
            let edge = |own: [f64; 2]| {
                let sides = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];
                sides
                    .iter()
                    .any(|[dx, dy]| lit(&still, [own[0] + dx, own[1] + dy]) != lit(&still, own))
            };
            if !edge(at) {
                assert_eq!(lit(&still, at), lit(&seen, ridden), "{at:?}");
            }
        }
    }
    assert!(checked > 20, "{checked}");
}

/// Верёвка по точкам кадра, за `torn` порванная.
fn cord(points: &[[f32; 2]], torn: &[usize]) -> GuideLead {
    let knots = Knots {
        columns: points.len(),
        window: [[0.0; 2]; 2],
        places: points.iter().map(|[x, y]| [*x, *y, 0.0]).collect(),
        torn: torn.to_vec(),
    };
    GuideLead {
        line: Some(BentLine {
            posture: standing(&[Some(knots)]),
            to_clip: STILL,
            coils: None,
        }),
        ..lead(None)
    }
}

/// Копии стоят на верёвке там, где она висит, а не там, где её провели. В разрыве не стоит никто.
#[test]
fn copies_hang_on_a_live_rope() {
    let drawn = || Guide::new(vec![[-80.0, -60.0, 80.0, -60.0]]).unwrap();
    let knots: Vec<_> = (0..6)
        .map(|knot| [-75.3 + 30.0 * knot as f32, 20.4])
        .collect();
    let seen = shoot_at(led_dashes(along(drawn(), 5), cord(&knots, &[])), 0.5);
    let straight = Guide::new(vec![[-75.3, 20.4, 74.7, 20.4]]).unwrap();
    let wanted = shoot_at(dashes(along(straight, 5)), 0.5);
    assert_same(&wanted, &seen);

    let torn = shoot_at(led_dashes(along(drawn(), 60), cord(&knots, &[2])), 0.5);
    let row = |pixels: &Pixels, x: f64| point(pixels, [x, 20.0]) == SEEN_RED;
    assert!(row(&torn, -40.0) && row(&torn, 40.0));
    assert!(!row(&torn, 0.0), "между третьим узелком и четвёртым пусто");
}

fn sparks(step: impl FnOnce(DustStep) -> DustStep) -> Meeting {
    let mut meeting = rain(LandingKind::Stays);
    meeting.snow.step = step(meeting.snow.step);
    meeting.snow.look.size = 3.0;
    meeting
}

/// Одни частицы, без встреч.
fn flying(step: impl FnOnce(DustStep) -> DustStep) -> Pixels {
    let snow = sparks(step).snow;
    let content = VisualContent::Dust(DustContent::new(snow, DustNeighbours::default()));
    shoot_at(clip(1, content, VisualStyle::default()), 0.7)
}

/// С упавшей фигуры и с висящей верёвки частицы летят оттуда, где те сейчас.
#[test]
fn particles_leave_the_place_where_physics_put_their_source() {
    let slow = |guide: Guide, lead: Option<GuideLead>| {
        flying(|step| DustStep {
            origin: DustOrigin::Edge(Arc::new(guide)),
            lead,
            speed: 10.0,
            ..step
        })
    };
    let (body, way) = turned([-10.0, 5.0], [15.0, 10.0]);
    let wanted = slow(corner().placed(way).unwrap(), None);
    assert_same(&wanted, &slow(corner(), Some(lead(Some(body)))));

    let knots: Vec<_> = (0..6)
        .map(|knot| [-75.3 + 30.0 * knot as f32, 20.4])
        .collect();
    let rope = slow(corner(), Some(cord(&knots, &[])));
    let near = lit(&rope, [0.0, 24.0], [160.0, 12.0]);
    let whole = lit(&rope, [0.0, 0.0], [320.0, 180.0]);
    assert!(near > 100 && near == whole, "{near} из {whole}");
}

/// Источник и силы уезжают вместе с телом, а вылетевшие остаются в кадре.
#[test]
fn a_ridden_source_turns_its_stream_and_its_forces() {
    let (body, [a, b, c, d, x, y]) = turned([-10.0, 5.0], [15.0, 10.0]);
    let place = [-20.0, 6.0];
    let fan = |place: [f64; 2], turn: f64| DustForce {
        push: DustPush::Blow,
        place,
        radius: 60.0,
        strength: 80.0,
        direction_degrees: turn,
    };
    let moved = |[px, py]: [f64; 2]| [a * px + b * py + x, c * px + d * py + y];
    let stream = |place, turn: f64, ride| {
        flying(|step| DustStep {
            origin: DustOrigin::Line,
            place,
            sides: [30.0, 0.0],
            turn_degrees: turn,
            direction_degrees: 20.0 + turn,
            forces: vec![fan(place, 100.0 + turn)],
            ride,
            ..step
        })
    };
    let ride = DustRide {
        carrier: body,
        scope: RideScope::Source,
    };
    let wanted = stream(moved(place), 90.0, None);
    assert_same(&wanted, &stream(place, 0.0, Some(ride)));
}

/// Облако уезжает целиком, а полка стоит: дождь ложится на неё там, где она видна.
#[test]
fn a_ridden_cloud_still_lands_on_what_is_seen() {
    let (from, to) = ([0.0, 0.0], [0.0, 40.0]);
    let away = record(to, 0.0);
    let body = carrier(rigid(from, away, away, 0.0));
    let shelf = plate([100.0, 20.0]);
    let neighbours = || DustNeighbours {
        lands_on: vec![VisualTrack {
            clips: vec![shelf.clone()],
            transitions: Vec::new(),
        }],
        ..DustNeighbours::default()
    };
    let shoot = |ride: Option<DustRide>| {
        let look = ride.as_ref().map(|ride| FallLook::Rigid {
            posture: ride.carrier.posture.clone(),
            part: ride.carrier.part,
        });
        let mut montage = montage_of(&sparks(|step| DustStep { ride, ..step }), neighbours());
        let clip = &mut montage.visual_tracks[0].clips[0];
        clip.fall = look.map(|look| Arc::new(Fallen(look, 0.0)) as Arc<dyn FallSource>);
        let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
        let frame = renderer.render(&montage, seconds(1.9), CANVAS).unwrap();
        assert_eq!(frame.issues, vec![]);
        read_pixels(&frame)
    };
    let ridden = shoot(Some(DustRide {
        carrier: body,
        scope: RideScope::Cloud,
    }));
    for pixels in [shoot(None), ridden] {
        let on_top = lit(&pixels, [0.0, -11.0], [90.0, 6.0]);
        let under = lit(&pixels, [0.0, 40.0], [90.0, 40.0]);
        assert!(on_top > 100 && under == 0, "{on_top} {under}");
    }
}
