//! Приборы на картинках с известным содержимым: след обязан стоять там, где ему положено.
use super::*;
use crate::test_support::gpu;
use std::time::{Duration, Instant};

const INKS: Inks = Inks {
    red: [1.0, 0.0, 0.0],
    green: [0.0, 1.0, 0.0],
    blue: [0.0, 0.0, 1.0],
    before: [1.0, 1.0, 1.0],
};
const HATCH: HatchInks = HatchInks {
    light: [1.0, 0.5, 0.0],
    dark: [0.0, 0.5, 1.0],
    stripe: 1.0,
};
const SCOPE: PixelSize = PixelSize {
    width: 300,
    height: 256,
};

/// Картинка, цвет которой задан для каждой точки.
fn picture(width: u32, height: u32, color: impl Fn(u32, u32) -> [u8; 3]) -> Texture {
    let mut points = Vec::new();
    for y in 0..height {
        for x in 0..width {
            points.extend(color(x, y));
            points.push(255);
        }
    }
    let size = PixelSize { width, height };
    let stride = width as usize * 4;
    gpu()
        .upload_texture(Purpose::Source, size.into(), Format::Rgba8, &points, stride)
        .unwrap()
}

/// Точки картинки, прочитанные из видеопамяти.
struct Seen(gpu::PixelRows);

impl Seen {
    fn of(texture: &Texture) -> Self {
        let rows = gpu().read_texture(texture).unwrap();
        assert_eq!(gpu().complaints(), Vec::<String>::new());
        Self(rows)
    }

    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let start = (y * self.0.size.width + x) as usize * 4;
        [0, 1, 2].map(|channel| self.0.bytes[start + channel])
    }
}

fn drawn(picture: &Texture, kind: ScopeKind) -> (Seen, Extremes) {
    let order = ScopeOrder {
        kind,
        size: SCOPE,
        zoom: 1.0,
    };
    let scopes = ScopePainter::new(gpu())
        .draw(picture, &[order], &INKS)
        .unwrap();
    (Seen::of(&scopes.pictures[0]), arrived(&scopes.extremes))
}

fn arrived<T>(pending: &Pending<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = pending.poll().unwrap() {
            return value;
        }
        assert!(Instant::now() < deadline, "числа не пришли");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Строка прибора, на которой стоит уровень от 0 до 255.
fn row(level: u32) -> u32 {
    SCOPE.height - 1 - level * SCOPE.height / 256
}

/// Слева тёмный красный, справа яркий: волна поднимается справа, а синий лежит на дне.
#[test]
fn waveform_stands_where_the_picture_is() {
    let picture = picture(1024, 64, |x, _| [if x < 512 { 64 } else { 192 }, 0, 0]);
    let (scope, _) = drawn(&picture, ScopeKind::Waveform);
    assert!(
        scope.at(75, row(64))[0] > 200,
        "{:?}",
        scope.at(75, row(64))
    );
    assert!(scope.at(225, row(192))[0] > 200);
    assert_eq!(scope.at(75, row(192)), [0, 0, 0]);
    assert_eq!(scope.at(225, row(64)), [0, 0, 0]);
    let bottom = scope.at(75, row(0));
    assert!(bottom[2] > 200 && bottom[0] == 0, "{bottom:?}");
}

/// Узкий кадр не оставляет в волне пустых столбцов.
#[test]
fn a_small_picture_fills_the_whole_width() {
    let picture = picture(100, 100, |_, _| [128; 3]);
    let (scope, _) = drawn(&picture, ScopeKind::Waveform);
    for x in 0..SCOPE.width {
        assert!(scope.at(x, row(128))[1] > 200, "столбец {x}");
    }
}

#[test]
fn parade_puts_colors_side_by_side() {
    let picture = picture(640, 64, |_, _| [200, 120, 40]);
    let (scope, _) = drawn(&picture, ScopeKind::Parade);
    assert!(scope.at(50, row(200))[0] > 200);
    assert!(scope.at(150, row(120))[1] > 200);
    assert!(scope.at(250, row(40))[2] > 200);
    assert_eq!(scope.at(50, row(120)), [0, 0, 0]);
}

/// Серое стоит в середине, красный — выше неё и левее, синий — ниже и правее.
#[test]
fn vectorscope_shows_hue_as_direction() {
    let center = (SCOPE.width / 2, SCOPE.height / 2);
    let (gray, _) = drawn(&picture(64, 64, |_, _| [90; 3]), ScopeKind::Vectorscope);
    assert!(gray.at(center.0, center.1).iter().max() > Some(&100));
    let place = |color: [u8; 3]| {
        let (scope, _) = drawn(&picture(64, 64, |_, _| color), ScopeKind::Vectorscope);
        let mut sum = (0.0, 0.0, 0.0);
        for y in 0..SCOPE.height {
            for x in 0..SCOPE.width {
                let weight = scope.at(x, y).iter().map(|it| f64::from(*it)).sum::<f64>();
                sum = (
                    sum.0 + weight,
                    sum.1 + weight * (f64::from(x) - f64::from(center.0)),
                    sum.2 + weight * (f64::from(center.1) - f64::from(y)),
                );
            }
        }
        (sum.1 / sum.0 / 256.0, sum.2 / sum.0 / 256.0)
    };
    // Чистый красный BT.709: Cb −0,115, Cr 0,5. Чистый синий: Cb 0,5, Cr −0,046.
    let near = |place: (f64, f64), blue: f64, red: f64| {
        assert!(
            (place.0 - blue).abs() < 0.01 && (place.1 - red).abs() < 0.01,
            "{place:?}"
        );
    };
    near(
        place([200, 0, 0]),
        -0.115 * 200.0 / 255.0,
        0.5 * 200.0 / 255.0,
    );
    near(
        place([0, 0, 200]),
        0.5 * 200.0 / 255.0,
        -0.046 * 200.0 / 255.0,
    );
}

#[test]
fn histogram_grows_where_there_are_more_points() {
    // Три четверти кадра темнее, четверть светлее.
    let picture = picture(512, 64, |x, _| [if x < 384 { 60 } else { 180 }; 3]);
    let (scope, _) = drawn(&picture, ScopeKind::Histogram);
    let height = |level: u32| {
        let x = level * SCOPE.width / 256;
        (0..SCOPE.height)
            .filter(|y| scope.at(x, *y)[1] > 60)
            .count()
    };
    assert!(height(60) >= height(180) && height(180) > 100);
    assert_eq!(height(120), 0);
}

/// Доли считаются по всему кадру, даже когда большой кадр читается через точку.
#[test]
fn lost_details_are_counted() {
    let color = |x: u32, _| match x * 10 / 4000 {
        0 => [255; 3],
        1 | 2 => [0; 3],
        // Насыщенный красный упёрся одним цветом: деталь ещё есть.
        3 => [255, 40, 40],
        _ => [120; 3],
    };
    let (_, extremes) = drawn(&picture(4000, 2000, color), ScopeKind::Waveform);
    assert!((extremes.burnt - 0.1).abs() < 0.002, "{extremes:?}");
    assert!((extremes.crushed - 0.2).abs() < 0.002, "{extremes:?}");
}

#[test]
fn probe_answers_with_the_color_under_the_pointer() {
    let picture = picture(
        200,
        100,
        |x, _| if x < 100 { [255, 0, 51] } else { [0, 102, 0] },
    );
    let mut painter = ScopePainter::new(gpu());
    let left = arrived(&painter.probe(&picture, [0.25, 0.5]).unwrap());
    let corner = arrived(&painter.probe(&picture, [1.0, 1.0]).unwrap());
    for (seen, expected) in [(left, [1.0, 0.0, 0.2]), (corner, [0.0, 0.4, 0.0])] {
        for (seen, expected) in seen.iter().zip(expected) {
            assert!((seen - expected).abs() < 0.005, "{seen} вместо {expected}");
        }
    }
}

#[test]
fn readings_mark_only_their_own_places() {
    // Чёрное, среднее серое, светлое и белое.
    let gray = [0u8, 105, 170, 255];
    let picture = picture(400, 100, |x, _| [gray[(x / 100) as usize]; 3]);
    let mut painter = ScopePainter::new(gpu());
    let size = PixelSize {
        width: 200,
        height: 50,
    };
    let mut shown = |reading| {
        let seen = Seen::of(&painter.read(&picture, reading, size, &HATCH).unwrap());
        // Две соседние точки: полоса штриховки и просвет.
        [25, 75, 125, 175].map(|x| [seen.at(x, 25), seen.at(x + 1, 25)])
    };
    let empty = [[0u8; 3]; 2];
    let extremes = shown(Reading::Extremes);
    assert!(extremes[0].contains(&[0, 128, 255]) && extremes[0].contains(&[0; 3]));
    assert_eq!((extremes[1], extremes[2]), (empty, empty));
    assert!(extremes[3].contains(&[255, 128, 0]));
    let range = shown(Reading::Range(ColorRange {
        brightness: [0.6, 0.7],
        ..ColorRange::ANY
    }));
    assert!(range[2].contains(&[255, 128, 0]));
    assert_eq!((range[0], range[1], range[3]), (empty, empty, empty));
    let colored = shown(Reading::FalseColor);
    // Средний серый зелёный, а обычная яркость остаётся серой.
    assert!(colored[1][0][1] > colored[1][0][0] + 60, "{:?}", colored[1]);
    assert_eq!(colored[2][0], [170; 3]);
    assert!(colored[3][0][0] > 200 && colored[3][0][2] < 60);
}

fn drawn_subject(subject: Subject<'_>, kind: ScopeKind) -> (Seen, Extremes) {
    let order = ScopeOrder {
        kind,
        size: SCOPE,
        zoom: 1.0,
    };
    let scopes = ScopePainter::new(gpu())
        .draw(subject, &[order], &INKS)
        .unwrap();
    (Seen::of(&scopes.pictures[0]), arrived(&scopes.extremes))
}

/// Маска оставляет только левую половину: ни следа, ни пересвета правой на приборе нет.
#[test]
fn only_the_masked_place_is_measured() {
    let subject = picture(800, 100, |x, _| if x < 400 { [100; 3] } else { [255; 3] });
    let mask = picture(400, 50, |x, _| [if x < 200 { 255 } else { 0 }; 3]);
    let limited = Subject {
        within: Some(&mask),
        ..Subject::from(&subject)
    };
    let (scope, extremes) = drawn_subject(limited, ScopeKind::Waveform);
    assert!(scope.at(75, row(100))[0] > 200);
    assert_eq!(scope.at(225, row(255)), [0, 0, 0]);
    assert_eq!(extremes, Extremes::default());
    let (_, whole) = drawn_subject((&subject).into(), ScopeKind::Waveform);
    assert!((whole.burnt - 0.5).abs() < 0.001, "{whole:?}");
    // Половина от увиденного — это половина и под маской.
    let mask = picture(400, 50, |x, _| {
        [if (100..300).contains(&x) { 255 } else { 0 }; 3]
    });
    let limited = Subject {
        within: Some(&mask),
        ..Subject::from(&subject)
    };
    let (_, half) = drawn_subject(limited, ScopeKind::Histogram);
    assert!((half.burnt - 0.5).abs() < 0.001, "{half:?}");
    // Пустая маска — пустой прибор, а не ошибка.
    let nothing = picture(8, 8, |_, _| [0; 3]);
    let limited = Subject {
        within: Some(&nothing),
        ..Subject::from(&subject)
    };
    let (scope, extremes) = drawn_subject(limited, ScopeKind::Waveform);
    assert_eq!(scope.at(75, row(100)), [0, 0, 0]);
    assert_eq!(extremes, Extremes::default());
}

/// Пунктир стоит там, где след был до правки, и ничего не добавляет к пересвету.
#[test]
fn dashes_mark_the_trace_before_the_change() {
    let now = picture(640, 64, |_, _| [150; 3]);
    let before = picture(640, 64, |_, y| [if y < 32 { 40 } else { 90 }; 3]);
    let subject = Subject {
        before: Some(&before),
        ..Subject::from(&now)
    };
    for (kind, width) in [(ScopeKind::Waveform, 300), (ScopeKind::Parade, 100)] {
        let (scope, extremes) = drawn_subject(subject, kind);
        assert_eq!(extremes, Extremes::default());
        for level in [40, 90] {
            // Линия может лечь между двумя строками.
            let is_marked = |x: u32| {
                let rows = row(level) - 1..=row(level) + 1;
                rows.into_iter()
                    .any(|y| scope.at(x, y).iter().min() > Some(&90))
            };
            let marked = (4..width - 4).filter(|x| is_marked(*x)).count() as f32;
            let share = marked / (width - 8) as f32;
            assert!((0.4..0.75).contains(&share), "{kind:?} {level}: {share}");
        }
        // Между краями и вокруг линий чисто.
        assert_eq!(scope.at(50, row(65)), [0, 0, 0]);
        assert_eq!(scope.at(50, row(200)), [0, 0, 0]);
    }
    let (plain, _) = drawn(&now, ScopeKind::Vectorscope);
    let (dashed, _) = drawn_subject(subject, ScopeKind::Vectorscope);
    assert_eq!(plain.0.bytes, dashed.0.bytes, "на векторскопе пунктира нет");
}

fn tones(picture: &Texture) -> Tones {
    let pending = ScopePainter::new(gpu()).tones(picture).unwrap();
    arrived(&pending)
}

/// Слева тёмный красноватый, справа светлый: каждая часть точек помнит свой цвет, а поля вокруг
/// картинки не считаются.
#[test]
fn tones_keep_the_colour_of_every_brightness() {
    let (dark, light) = ([60, 40, 30], [200, 210, 220]);
    let picture = picture(300, 200, |x, y| match (x, y) {
        (_, 0..50) => [0; 3],
        (0..150, _) => dark,
        _ => light,
    });
    let tones = tones(&picture);
    let band = |from, to| tones.band(from, to).unwrap();
    for (band, color) in [(band(0.0, 0.5), dark), (band(0.5, 1.0), light)] {
        for (found, exact) in band.color.iter().zip(color) {
            assert!((found - f32::from(exact) / 255.0).abs() < 1e-3, "{band:?}");
        }
        assert!(band.spread < 0.01, "цвет один: {band:?}");
    }
    // Вместе цвета расходятся.
    assert!(band(0.0, 1.0).spread > 0.02);
}

#[test]
fn a_black_picture_has_no_tones() {
    assert_eq!(tones(&picture(64, 64, |_, _| [0; 3])).band(0.0, 1.0), None);
}

/// След образца виден на векторскопе и там, где у самого кадра цветов нет.
#[test]
fn the_sample_is_outlined_on_the_vectorscope() {
    let gray = picture(320, 180, |_, _| [128; 3]);
    let red = picture(200, 200, |x, y| {
        [150 + (x % 30) as u8, 60 + (y % 30) as u8, 60]
    });
    let shown = |sample| {
        let subject = Subject {
            sample,
            ..Subject::from(&gray)
        };
        let order = ScopeOrder {
            kind: ScopeKind::Vectorscope,
            size: SCOPE,
            zoom: 1.0,
        };
        let drawn = ScopePainter::new(gpu()).draw(subject, &[order], &INKS);
        Seen::of(&drawn.unwrap().pictures[0])
    };
    let [blue, up] = chroma([164.0, 74.0, 60.0].map(|part| part / 255.0));
    let side = SCOPE.height as f32;
    let center = [
        SCOPE.width as f32 / 2.0 + blue * side,
        side / 2.0 - up * side,
    ];
    let white_near = |seen: &Seen| {
        let near = |middle: f32| (middle - 30.0) as u32..(middle + 30.0) as u32;
        let points = near(center[1]).flat_map(|y| near(center[0]).map(move |x| (x, y)));
        points
            .filter(|(x, y)| seen.at(*x, *y).iter().all(|part| *part > 150))
            .count()
    };
    assert_eq!(white_near(&shown(None)), 0);
    assert!(white_near(&shown(Some(&red))) > 20);
}

fn measured<'a>(subject: impl Into<Subject<'a>>) -> ScopeNumbers {
    arrived(&ScopePainter::new(gpu()).measure(subject).unwrap())
}

/// Направление, в которое смотрит этот цвет, градусы от «вправо» против часовой стрелки.
fn direction_of(color: [u8; 3]) -> usize {
    let [across, up] = chroma(color.map(|channel| f32::from(channel) / 255.0));
    let turn = up.atan2(across).to_degrees().rem_euclid(360.0);
    (turn / 5.0) as usize
}

/// Приборы и числа считают одни и те же счётчики: след стоит там, где говорят числа.
#[test]
fn numbers_say_what_the_scopes_draw() {
    let picture = picture(1024, 64, |x, _| match x {
        0..256 => [255; 3],
        256..512 => [0; 3],
        _ => [200, 40, 40],
    });
    let numbers = measured(&picture);
    assert_eq!(numbers.points, 1024 * 64);
    let (_, extremes) = drawn(&picture, ScopeKind::Histogram);
    assert_eq!(numbers.extremes, extremes, "доли те же, что у прибора");
    assert_eq!((extremes.burnt, extremes.crushed), (0.25, 0.25));
    let [red, green, _, luma] = &numbers.histogram;
    assert_eq!((red[255], red[0], red[200]), (16384, 16384, 32768));
    assert_eq!(green[40], 32768);
    assert_eq!(luma.iter().sum::<u32>(), numbers.points);

    let wave = &numbers.wave[0];
    assert_eq!(wave.len(), 512, "по две точки на столбец");
    let at = |column: usize| wave[column].unwrap();
    assert_eq!((at(10).low, at(10).high), (1.0, 1.0));
    assert_eq!((at(200).low, at(200).high), (0.0, 0.0));
    assert!((at(400).high - 200.0 / 255.0).abs() < 1e-6);

    assert_eq!(numbers.neutral, 32768, "белое и чёрное цвета не имеют");
    let red_way = direction_of([200, 40, 40]);
    for (place, direction) in numbers.directions.iter().enumerate() {
        let expected = if place == red_way { 32768 } else { 0 };
        assert_eq!(direction.points, expected, "{place}");
    }
    let [across, up] = chroma([200, 40, 40].map(|channel| f32::from(channel as u8) / 255.0));
    let expected = across.hypot(up);
    let saturation = numbers.directions[red_way];
    assert!((saturation.mean - expected).abs() < 0.01, "{saturation:?}");
    assert!((saturation.most - expected).abs() < 0.01);
}

/// Место ограничивает числа так же, как прибор, а пустое место не делит на ноль.
#[test]
fn numbers_of_a_place_are_only_about_it() {
    let shown = picture(200, 100, |x, _| if x < 100 { [255; 3] } else { [90; 3] });
    let right = picture(200, 100, |x, _| [if x < 100 { 0 } else { 255 }; 3]);
    let nowhere = picture(200, 100, |_, _| [0; 3]);
    let within = |place| Subject {
        within: Some(place),
        ..Subject::from(&shown)
    };
    let numbers = measured(within(&right));
    assert_eq!((numbers.points, numbers.extremes.burnt), (100 * 100, 0.0));
    assert_eq!(numbers.wave[3][10], None, "слева ничего не считали");
    assert!(numbers.wave[3][150].is_some());
    let empty = measured(within(&nowhere));
    assert_eq!((empty.points, empty.extremes), (0, Extremes::default()));
}
