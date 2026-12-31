#![allow(clippy::unwrap_used)]
//! Вырезанный предмет в готовом кадре: от плёнки на диске до пикселей.
use super::{
    Films, LONGEST_MOVE,
    drift::Pair,
    film::{Cover, FilmWriter},
    moves::Moves,
    tests::Shelf,
    walk::Walk,
};
use crate::{
    render::{
        FrameRenderer, RenderPace,
        study::{StudyDirection, StudyFit},
    },
    stacks::{FramePrint, Printer},
    steady::{
        CameraPath, Hold, Steadied, SteadyBy, SteadyNeed, SteadyShelf, SteadyWish, steady_now,
        video_tests::{NOBODY, film, filmed, moment},
    },
    test_support::*,
    time::{MediaRange, MediaTime},
    timeline::*,
};
use neural::{
    follow::Hint,
    matte::{Band, Inside},
};
use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

const BLACK: [u8; 3] = [0, 0, 0];
const RED: [u8; 3] = [255, 0, 0];
const LIME: [u8; 3] = [0, 255, 0];

fn cutout(shelf: &Shelf, source: PathBuf) -> Arc<Cutout> {
    Arc::new(Cutout {
        source,
        profile: None,
        at: MediaTime::ZERO,
        start: Start::Hint(Hint::point([0.5, 0.5])),
        follower: "трекер".into(),
        edge: Some(EdgeCare {
            model: "край".into(),
            band: Band {
                reach: 0.02,
                inside: Inside::Solid,
            },
            detail: 1080,
        }),
        shelf: CutoutShelf::new(shelf.0.clone()),
    })
}

/// Маска 64 × 36: предмет там, где верно `rule`; точка — в долях сторон.
fn cover(rule: impl Fn(f64, f64) -> bool) -> Cover {
    cover_of([64, 36], rule)
}

fn cover_of([width, height]: [u32; 2], rule: impl Fn(f64, f64) -> bool) -> Cover {
    let points = (0..width * height).map(|place| {
        let x = (f64::from(place % width) + 0.5) / f64::from(width);
        let y = (f64::from(place / width) + 0.5) / f64::from(height);
        if rule(x, y) { 255 } else { 0 }
    });
    Cover {
        width,
        height,
        points: points.collect(),
    }
}

fn left_half() -> Cover {
    cover(|x, _| x < 0.5)
}

fn fine(cutout: &Cutout) -> FilmWriter {
    FilmWriter::open(&Films::of(cutout).unwrap().fine.unwrap(), &|| true).unwrap()
}

/// Один и тот же предмет во весь ролик.
fn still(cutout: &Cutout, cover: &Cover) {
    fine(cutout).add(range(0.0, 100.0), cover).unwrap();
}

fn object(cutout: &Arc<Cutout>) -> Mask {
    Mask {
        shape: MaskShape::Object(ObjectMask {
            takes: Takes::new(vec![cutout.clone()]).unwrap(),
            crispness: 0.0,
            quiet: 0.0,
            clean: 0.0,
        }),
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Clip,
        center: [0.0; 2],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    }
}

fn shown(cutout: &Arc<Cutout>, masks: Vec<Mask>, style: VisualStyle) -> VisualClip {
    let content = VisualContent::Media(segment(cutout.source.clone(), 0.0));
    let mut clip = clip(1, content, style);
    clip.masks = masks.into();
    clip
}

fn renderer() -> FrameRenderer {
    FrameRenderer::new(gpu(), RenderPace::Offline)
}

fn shoot(renderer: &mut FrameRenderer, montage: &Timeline, at: MediaTime) -> Pixels {
    let frame = renderer.render(montage, at, CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    assert_eq!(frame.lacking, FramePrint::of(montage, at).lacking);
    read_pixels(&frame)
}

fn draw(clip: VisualClip) -> Pixels {
    shoot(&mut renderer(), &timeline(vec![vec![clip]]), seconds(0.5))
}

#[test]
fn only_the_object_is_visible_and_it_moves_with_the_clip() {
    let shelf = Shelf::new("shown");
    let cutout = cutout(&shelf, quadrants());
    // Ещё не вырезан: клип виден целиком.
    let waiting = draw(shown(
        &cutout,
        vec![object(&cutout)],
        VisualStyle::default(),
    ));
    assert_color(waiting.at(0.75, 0.25), LIME);

    still(&cutout, &left_half());
    let still = draw(shown(
        &cutout,
        vec![object(&cutout)],
        VisualStyle::default(),
    ));
    assert_color(still.at(0.25, 0.25), RED);
    assert_color(still.at(0.75, 0.25), BLACK);
    let inverted = Mask {
        inverted: true,
        ..object(&cutout)
    };
    let rest = draw(shown(&cutout, vec![inverted], VisualStyle::default()));
    assert_color(rest.at(0.25, 0.25), BLACK);
    assert_color(rest.at(0.75, 0.25), LIME);

    // Клип вдвое меньше и сдвинут вправо: предмет остаётся на своей картинке.
    let style = VisualStyle {
        scale_x: 0.5,
        scale_y: 0.5,
        offset_x: f64::from(CANVAS.width) / 4.0,
        ..VisualStyle::default()
    };
    let moved = draw(shown(&cutout, vec![object(&cutout)], style));
    assert_color(moved.at(0.6, 0.4), RED);
    assert_color(moved.at(0.9, 0.4), BLACK);
    assert_color(moved.at(0.4, 0.4), BLACK);
}

#[test]
fn an_effect_waits_for_the_object_and_changes_only_it() {
    let shelf = Shelf::new("effect");
    let cutout = cutout(&shelf, quadrants());
    let clip = || {
        let mut clip = shown(&cutout, Vec::new(), VisualStyle::default());
        clip.effects = Effects::Constant(vec![MaskedEffect {
            effect: effect("monochrome", &[]),
            masks: vec![object(&cutout)],
            origin: None,
        }]);
        clip
    };
    let is_gray = |[red, green, blue]: [u8; 3]| red.abs_diff(green).max(green.abs_diff(blue)) < 8;
    let waiting = draw(clip());
    assert_color(waiting.at(0.25, 0.25), RED);
    assert_color(waiting.at(0.75, 0.25), LIME);
    still(&cutout, &left_half());
    let ready = draw(clip());
    assert!(is_gray(ready.at(0.25, 0.25)));
    assert_color(ready.at(0.75, 0.25), LIME);
}

#[test]
fn the_edge_moves_softens_and_joins_other_masks() {
    let shelf = Shelf::new("edge");
    let cutout = cutout(&shelf, solid("FFFFFF"));
    still(&cutout, &left_half());
    let level = |mask: Mask, x: f64| {
        let pixels = draw(shown(&cutout, vec![mask], VisualStyle::default()));
        pixels.at(x, 0.5)[0]
    };
    let reach = f64::from(CANVAS.width) / 10.0;
    let wider = |expansion| Mask {
        expansion,
        ..object(&cutout)
    };
    assert!(level(wider(reach), 0.57) > 250 && level(wider(reach), 0.63) < 5);
    assert!(level(wider(-reach), 0.37) > 250 && level(wider(-reach), 0.43) < 5);
    let soft = Mask {
        feather: reach,
        ..object(&cutout)
    };
    let slope = [0.42, 0.5, 0.58].map(|x| level(soft.clone(), x));
    assert!(slope.is_sorted_by(|a, b| a > b), "{slope:?}");
    assert!((20..235).contains(&slope[1]), "{slope:?}");

    // Из предмета вырезан круг.
    let hole = Mask {
        shape: MaskShape::Ellipse { size: [reach; 2] },
        operation: MaskOperation::Subtract,
        center: [-f64::from(CANVAS.width) / 4.0, 0.0],
        ..object(&cutout)
    };
    let masks = vec![object(&cutout), hole];
    let both = draw(shown(&cutout, masks, VisualStyle::default()));
    assert_eq!(both.at(0.25, 0.5), BLACK);
    assert!(both.at(0.1, 0.5)[0] > 250);
}

#[test]
fn every_frame_takes_its_own_mask_at_any_speed() {
    let shelf = Shelf::new("speed");
    let cutout = cutout(&shelf, counter());
    let mut writer = fine(&cutout);
    let frame = |index: u32| range(f64::from(index) / 30.0, f64::from(index + 1) / 30.0);
    // Предмет есть только на каждом третьем кадре.
    for index in 0..60 {
        let whole = cover(|_, _| index % 3 == 0);
        writer.add(frame(index), &whole).unwrap();
    }
    let mut renderer = renderer();
    for (speed, start) in [(1, 0.0), (2, 0.0), (-1, 1.5)] {
        let mut clip = shown(&cutout, vec![object(&cutout)], VisualStyle::default());
        let VisualContent::Media(media) = &mut clip.content else {
            unreachable!()
        };
        media.pace = steady(speed);
        // Середина кадра: начало и конец соседних кадров не спутать.
        media.source_start = seconds(start + 0.5 / 30.0);
        let montage = timeline(vec![vec![clip]]);
        for step in 1..12 {
            let at = seconds(f64::from(step) / 30.0);
            let index = (start * 30.0) as i64 + speed * i64::from(step);
            let pixels = shoot(&mut renderer, &montage, at);
            let expected = if index % 3 == 0 {
                counter_gray(index as u32)
            } else {
                0.0
            };
            let given = f64::from(pixels.at(0.5, 0.5)[0]);
            assert!(
                (given - expected).abs() < 6.0,
                "скорость {speed}, кадр {index}: {given} вместо {expected}"
            );
        }
    }
}

#[test]
fn a_rough_shape_is_shown_until_the_edge_is_ready() {
    let shelf = Shelf::new("rough-shown");
    let cutout = cutout(&shelf, solid("FFFFFF"));
    let montage = timeline(vec![vec![shown(
        &cutout,
        vec![object(&cutout)],
        VisualStyle::default(),
    )]]);
    let mut renderer = renderer();
    let mut level = |x: f64| shoot(&mut renderer, &montage, seconds(0.5)).at(x, 0.5)[0];
    let print = || {
        let mut printer = Printer::default();
        (printer.part(&montage, 0), printer.takes_wait())
    };
    let empty = print();
    assert!(empty.1, "запас кадров ждёт маску");
    let mut rough = FilmWriter::open(&Films::of(&cutout).unwrap().rough, &|| true).unwrap();
    rough.add(range(0.0, 100.0), &left_half()).unwrap();
    assert!(level(0.25) > 250 && level(0.75) < 5);
    // Форма — ещё не готовая маска.
    assert!(print().1);
    // Край готов, и тот же рендер замечает его сам.
    still(&cutout, &cover(|x, _| x > 0.5));
    assert!(level(0.25) < 5 && level(0.75) > 250);
    let ready = print();
    assert!(!ready.1 && ready.0 != empty.0);
}

/// Маска, которая повторяет яркость самой картинки: съехала она — и кадр заметно темнее ожидаемого.
fn brightness_of_every_frame(cutout: &Cutout) {
    let fit = StudyFit::Shortest(360);
    let mut walk = Walk::open(&gpu(), cutout, cutout.at, StudyDirection::Later, fit).unwrap();
    let mut writer = fine(cutout);
    let size = walk.size();
    while let Some(frame) = walk.next().unwrap() {
        let pixels = read_texture(&frame.picture).tight();
        let cover = Cover {
            width: size.width,
            height: size.height,
            points: pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| pixel[0])
                .collect(),
        };
        let until = frame.until.unwrap_or(super::film::AFTER_ALL);
        let seen = MediaRange::new(frame.from, until);
        writer.add(seen, &cover).unwrap();
    }
}

fn steadied(source: PathBuf, shelf: &Shelf) -> Arc<Steadied> {
    let need = SteadyNeed {
        by: SteadyBy::Camera(filmed(source)),
        wish: SteadyWish {
            hold: Hold::Tripod,
            most_zoom: 1.3,
        },
        fill: None,
    };
    let shelf = SteadyShelf {
        folder: shelf.0.join("steady"),
        edges: shelf.0.join("edges"),
        limit: 1 << 30,
    };
    let never = AtomicBool::new(false);
    let ready = steady_now(&gpu(), &shelf, &[need], &never, &mut |_| {});
    ready.unwrap().remove(0).unwrap()
}

#[test]
fn the_mask_stays_on_the_object_when_the_camera_is_steadied() {
    let shelf = Shelf::new("steadied");
    let cutout = cutout(&shelf, film("steady-shake.mkv", 0.0, NOBODY));
    brightness_of_every_frame(&cutout);
    let steadied = steadied(cutout.source.clone(), &shelf);
    let mut renderer = renderer();
    let mut shoot = |masks: Vec<Mask>, steady: bool, frame: usize| {
        let mut clip = shown(&cutout, masks, VisualStyle::default());
        if steady {
            clip.steady = CameraPath::Ready(steadied.clone());
        }
        shoot(&mut renderer, &timeline(vec![vec![clip]]), moment(frame)).tight()
    };
    // Насколько кадр с маской отличается от того, что должно выйти, если маска стоит верно.
    let miss = |plain: &[u8], masked: &[u8]| {
        let pairs = plain.iter().zip(masked).step_by(4);
        let missed: f64 = pairs
            .map(|(plain, masked)| {
                let plain = f64::from(*plain);
                (plain * plain / 255.0 - f64::from(*masked)).abs()
            })
            .sum();
        missed / (plain.len() / 4) as f64
    };
    for frame in [5, 14, 23] {
        let raw = shoot(Vec::new(), false, frame);
        let calm = shoot(Vec::new(), true, frame);
        let raw_masked = shoot(vec![object(&cutout)], false, frame);
        let calm_masked = shoot(vec![object(&cutout)], true, frame);
        let [own, held] = [miss(&raw, &raw_masked), miss(&calm, &calm_masked)];
        let shifted = miss(&calm, &raw_masked);
        println!(
            "кадр {frame}: снято {own:.2}, выправлено {held:.2}, без выправления {shifted:.2}"
        );
        assert!(own < 2.0 && held < 2.0, "кадр {frame}: {own} {held}");
        assert!(shifted > held * 4.0, "проверка различает съехавшую маску");
    }
}

#[test]
fn the_montage_names_every_object_once_and_with_its_part_of_the_file() {
    let shelf = Shelf::new("needs");
    let cutout = cutout(&shelf, counter());
    let mut clip = shown(&cutout, vec![object(&cutout)], VisualStyle::default());
    clip.effects = Effects::Constant(vec![MaskedEffect {
        effect: effect("monochrome", &[]),
        masks: vec![object(&cutout)],
        origin: None,
    }]);
    clip.content = VisualContent::Media(MediaSegment {
        pace: steady(-1),
        ..segment(counter(), 5.0)
    });
    let inner = timeline(vec![vec![clip]]);
    let outer = |id| {
        let content = VisualContent::Media(MediaSegment::new(
            Material::Montage(Arc::new(inner.clone())),
            MediaTime::ZERO,
        ));
        super::super::test_support::clip(id, content, VisualStyle::default())
    };
    let needs = timeline(vec![vec![outer(10)], vec![outer(11)]]).cutouts_to_make();
    assert_eq!(needs.len(), 1);
    // Две секунды назад от пятой и по четыре кадра запаса.
    let MediaRange { start, end } = needs[0].span;
    let near = |given: MediaTime, wanted: f64| (given.as_secs_f64() - wanted).abs() < 1e-3;
    assert!(
        near(start, 3.0 - 4.0 / 30.0) && near(end, 5.0 + 4.0 / 30.0),
        "{start:?} {end:?}"
    );
}

/// Настоящие сети на настоящем ролике: сколько времени уходит и что выходит. Ролик — `FASTICREATOR_CUTOUT_FILE`,
/// точка предмета в долях кадра — `FASTICREATOR_CUTOUT_POINT` («0.5,0.4»), её момент и длина отрезка в секундах —
/// `FASTICREATOR_CUTOUT_AT` и `FASTICREATOR_CUTOUT_LENGTH`, прочтение (1–3, иначе решает сеть) —
/// `FASTICREATOR_CUTOUT_READING`, ширина полосы — `FASTICREATOR_CUTOUT_BAND`, просветы внутри — `FASTICREATOR_CUTOUT_GAPS`, сколько кадров сохранить — `FASTICREATOR_CUTOUT_FRAMES`, папки моделей —
/// `FASTICREATOR_FOLLOW_MODEL` и `FASTICREATOR_MATTE`. Мазки «убрать» на кадре предмета — `FASTICREATOR_CUTOUT_FIX`: полуширина и
/// точки, мазки через точку с запятой («0.03 0.2,0.5 0.3,0.6; …»). Кадры на белом (как есть и с чистым спокойным краем) и сами маски ложатся в `FASTICREATOR_CUTOUT_OUT`.
#[test]
#[ignore = "нужны скачанные модели и ролик"]
fn a_real_object_is_cut_out_of_real_footage() {
    let word = |name: &str| std::env::var(format!("FASTICREATOR_{name}")).unwrap();
    let number = |name: &str| word(name).parse::<f64>().unwrap();
    let point: Vec<f32> = word("CUTOUT_POINT")
        .split(',')
        .map(|side| side.parse().unwrap())
        .collect();
    let mut hint = Hint::point([point[0], point[1]]);
    if let Ok(reading) = std::env::var("FASTICREATOR_CUTOUT_READING") {
        let reading = reading.parse().unwrap();
        hint = hint.read_as(neural::follow::Reading::from_number(reading).unwrap());
    }
    let out = PathBuf::from(word("CUTOUT_OUT"));
    let shelf = Shelf::new("real");
    let (at, length) = (number("CUTOUT_AT"), number("CUTOUT_LENGTH"));
    let mut cutout = Arc::new(Cutout {
        source: word("CUTOUT_FILE").into(),
        profile: None,
        at: seconds(at),
        start: Start::Hint(hint),
        follower: word("FOLLOW_MODEL").into(),
        edge: Some(EdgeCare {
            model: word("MATTE").into(),
            band: Band {
                reach: number("CUTOUT_BAND") as f32,
                inside: if std::env::var_os("FASTICREATOR_CUTOUT_GAPS").is_some() {
                    Inside::Gaps
                } else {
                    Inside::Solid
                },
            },
            detail: 1080,
        }),
        shelf: CutoutShelf::new(shelf.0.clone()),
    });
    let span = range((at - length / 2.0).max(0.0), at + length / 2.0);
    let neural = neural::Neural::start(gpu(), || {}).unwrap();
    let need = CutoutNeed {
        cutout: cutout.clone(),
        span,
    };
    let clock = std::time::Instant::now();
    let never = AtomicBool::new(false);
    super::make_now(&gpu(), &neural, &[need], &never, &|_| {}).unwrap();
    if let Ok(strokes) = std::env::var("FASTICREATOR_CUTOUT_FIX") {
        let film = super::OpenFilm::open(&Films::of(&cutout).unwrap().rough).unwrap();
        let seen = film.cover_at(cutout.at).unwrap().unwrap();
        let mark = |stroke: &str| {
            let mut words = stroke.split_whitespace();
            let reach = words.next().unwrap().parse().unwrap();
            let point = |word: &str| {
                let (x, y) = word.split_once(',').unwrap();
                [x.parse().unwrap(), y.parse().unwrap()]
            };
            Mark {
                does: Does::Remove,
                figure: Figure::Stroke { reach },
                points: words.map(point).collect(),
            }
        };
        let fixed = FixedShape {
            side: seen.width,
            shares: seen.points,
            marks: strokes.split(';').map(mark).collect(),
        };
        cutout = Arc::new(Cutout {
            start: Start::Fixed(Arc::new(fixed)),
            ..Cutout::clone(&cutout)
        });
        let cutout = cutout.clone();
        let need = CutoutNeed { cutout, span };
        super::make_now(&gpu(), &neural, &[need], &never, &|_| {}).unwrap();
    }
    let films = Films::of(&cutout).unwrap();
    let open = super::OpenFilm::open(films.fine.as_deref().unwrap()).unwrap();
    println!(
        "{:.1} с на {length} с ролика, плёнки {} и {} КБ",
        clock.elapsed().as_secs_f32(),
        std::fs::metadata(&films.rough).unwrap().len() >> 10,
        std::fs::metadata(films.fine.as_deref().unwrap())
            .unwrap()
            .len()
            >> 10
    );
    std::fs::create_dir_all(&out).unwrap();
    let montage = |quiet: f64, clean: f64| {
        let mut mask = object(&cutout);
        if let MaskShape::Object(object) = &mut mask.shape {
            (object.quiet, object.clean) = (quiet, clean);
        }
        let mut clip = shown(&cutout, vec![mask], VisualStyle::default());
        clip.range = range(0.0, 1000.0);
        let mut white = segment(solid("FFFFFF"), 0.0);
        white.pace = steady(0);
        let mut ground = super::super::test_support::clip(
            2,
            VisualContent::Media(white),
            VisualStyle::default(),
        );
        ground.range = clip.range;
        [
            timeline(vec![vec![ground], vec![clip.clone()]]),
            timeline(vec![vec![clip]]),
        ]
    };
    let kinds = [
        ("frame", "seen", montage(0.0, 0.0)),
        ("best", "quiet", montage(1.0, 1.0)),
    ];
    let mut renderer = renderer();
    let size = PixelSize {
        width: 1920,
        height: 1080,
    };
    let steps =
        std::env::var("FASTICREATOR_CUTOUT_FRAMES").map_or(5, |count| count.parse().unwrap());
    for step in 0..steps {
        let share = (f64::from(step) + 0.5) / f64::from(steps);
        let moment = seconds(span.start.as_secs_f64() + span.duration().as_secs_f64() * share);
        let save = |name: &str, kind: &str, size: [u32; 2], bytes: &[u8]| {
            let mut file = format!("{kind}\n{} {}\n255\n", size[0], size[1]).into_bytes();
            file.extend(bytes);
            std::fs::write(out.join(format!("{name}{step}.pnm")), file).unwrap();
        };
        for (picture, share, montages) in &kinds {
            let [on_white, on_black] = montages.each_ref().map(|montage| {
                let frame = renderer.render(montage, moment, size).unwrap();
                read_pixels(&frame).tight()
            });
            let (light, dark) = (on_white.as_chunks::<4>().0, on_black.as_chunks::<4>().0);
            let colour: Vec<u8> = light.iter().flat_map(|pixel| pixel[..3].to_vec()).collect();
            save(picture, "P6", [size.width, size.height], &colour);
            // Сквозь предмет не видно ни белого, ни чёрного: разница кадров — это прозрачность.
            let shares: Vec<u8> = light
                .iter()
                .zip(dark)
                .map(|(light, dark)| 255 - light[1].saturating_sub(dark[1]))
                .collect();
            save(share, "P5", [size.width, size.height], &shares);
        }
        let cover = open.cover_at(moment).unwrap().unwrap();
        save("mask", "P5", [cover.width, cover.height], &cover.points);
        let rough = super::OpenFilm::open(&films.rough).unwrap();
        let rough = rough.cover_at(moment).unwrap().unwrap();
        save("rough", "P5", [rough.width, rough.height], &rough.points);
    }
}

/// Плёнка из шести кадров по десятой доле секунды и сдвиги к ним.
struct Short {
    cutout: Arc<Cutout>,
    renderer: FrameRenderer,
}

impl Short {
    /// `cover` рисует маску кадра, `shift` — на сколько ширин кадра она уезжает за один кадр.
    fn new(shelf: &Shelf, shift: f64, cover: impl Fn(u32) -> Cover) -> Self {
        let white = media(
            "white-10.mp4",
            "-f lavfi -i color=white:s=640x360:r=10:d=1 -c:v libx264 -pix_fmt yuv420p",
        );
        let cutout = cutout(shelf, white);
        let mut film = fine(&cutout);
        let films = Films::of(&cutout).unwrap();
        let mut moves = FilmWriter::open(&films.moves, &|| true).unwrap();
        let seen = |number: u32| range(f64::from(number) / 10.0, f64::from(number + 1) / 10.0);
        for number in 0..6 {
            let own = cover(number);
            let nodes = gpu::Size::new(own.width.div_ceil(8), own.height.div_ceil(8));
            let points = shift as f32 * own.width as f32;
            let next = cover(number + 1);
            let along = |points: f32| {
                let shifts = vec![[points, 0.0]; (nodes.width * nodes.height) as usize];
                Moves::near_edge(nodes, &shifts, own.width, [&own, &next])
            };
            let pair = Pair {
                forth: along(points),
                back: along(-points),
            };
            film.add(seen(number), &own).unwrap();
            moves.add(seen(number), &pair.cover()).unwrap();
        }
        Self {
            cutout,
            renderer: renderer(),
        }
    }

    /// Кадр с этим номером; `quiet` — сила успокоения.
    fn frame(&mut self, number: u32, quiet: f64) -> Pixels {
        let mut mask = object(&self.cutout);
        if let MaskShape::Object(object) = &mut mask.shape {
            object.quiet = quiet;
        }
        let clip = shown(&self.cutout, vec![mask], VisualStyle::default());
        let at = seconds((f64::from(number) + 0.5) / 10.0);
        shoot(&mut self.renderer, &timeline(vec![vec![clip]]), at)
    }
}

#[test]
fn a_flash_on_one_frame_is_gone_and_can_be_brought_back() {
    let shelf = Shelf::new("flash");
    let mut short = Short::new(&shelf, 0.0, |number| {
        cover(|x, y| x < 0.5 || number == 3 && x < 0.6 && y < 0.5)
    });
    let level = |pixels: &Pixels, x: f64| pixels.at(x, 0.25)[0];
    let raw = short.frame(3, 0.0);
    assert!(level(&raw, 0.55) > 250);
    let quiet = short.frame(3, 1.0);
    assert!(level(&quiet, 0.55) < 5 && level(&quiet, 0.45) > 250);
    let half = level(&short.frame(3, 0.5), 0.55);
    assert!((100..156).contains(&half), "{half}");
    // Соседние кадры вспышку не подхватывают, а у первого кадра прошлого нет: он как был.
    for number in [0, 2, 4] {
        let pixels = short.frame(number, 1.0);
        assert!(level(&pixels, 0.55) < 5 && level(&pixels, 0.45) > 250);
    }
}

/// Тонкая полоса за кадр проезжает больше своей ширины. Без сдвигов её стёрло бы как вспышку.
#[test]
fn a_thin_moving_strand_survives() {
    let shelf = Shelf::new("strand");
    let step = 20.0 / 640.0;
    let place = |number: u32| 0.2 + step * f64::from(number);
    let strand = |number| {
        cover_of([640, 360], move |x, _| {
            (x - place(number)).abs() < 4.0 / 640.0
        })
    };
    let mut moving = Short::new(&shelf, step, strand);
    for number in 1..5 {
        let pixels = moving.frame(number, 1.0);
        let own = pixels.at(place(number), 0.5)[0];
        assert!(own > 240, "кадр {number}: {own}");
        assert!(pixels.at(place(number + 1), 0.5)[0] < 10);
    }
    let shelf = Shelf::new("lost-strand");
    let mut still = Short::new(&shelf, 0.0, strand);
    assert!(
        still.frame(2, 1.0).at(place(2), 0.5)[0] < 10,
        "сдвиги нужны"
    );
}

/// Рывок длиннее, чем хранит плёнка. Соседей тогда не с чем сравнить, и маска остаётся своей.
#[test]
fn a_jump_too_long_to_keep_leaves_the_mask_alone() {
    let shelf = Shelf::new("jump");
    let step = 0.1;
    assert!(step > f64::from(LONGEST_MOVE));
    let place = |number: u32| 0.2 + step * f64::from(number);
    let mut jumping = Short::new(&shelf, step, |number| {
        cover_of([640, 360], move |x, _| {
            (x - place(number)).abs() < 4.0 / 640.0
        })
    });
    for number in 1..5 {
        let pixels = jumping.frame(number, 1.0);
        assert!(pixels.at(place(number), 0.5)[0] > 240, "кадр {number}");
    }
}

/// Большое пятно на один кадр: успокоение не должно обрываться по клеткам сетки сдвигов.
#[test]
fn a_large_flash_leaves_no_squares() {
    let shelf = Shelf::new("squares");
    let mut short = Short::new(&shelf, 0.0, |number| {
        cover_of([640, 360], move |x, y| {
            let far = (x - 0.6).hypot((y - 0.5) * 9.0 / 16.0);
            x < 0.3 || number == 3 && far < 0.15
        })
    });
    let pixels = short.frame(3, 1.0);
    for place in 0..100 {
        let x = 0.35 + 0.6 * f64::from(place) / 100.0;
        assert!(pixels.at(x, 0.5)[0] < 5, "{x}");
    }
}

#[test]
fn the_color_of_the_ground_leaves_the_clip_before_its_effects() {
    let shelf = Shelf::new("clean");
    let cutout = cutout(&shelf, quadrants());
    // Маска ошиблась на десятую часть кадра: справа от середины уже видна чужая, зелёная четверть.
    let soft = Cover {
        points: cover(|_, _| true)
            .points
            .iter()
            .enumerate()
            .map(|(place, _)| match place % 64 {
                0..32 => 255,
                32..38 => 128,
                _ => 0,
            })
            .collect(),
        ..left_half()
    };
    still(&cutout, &soft);
    let draw = |clean: f64| {
        let mut mask = object(&cutout);
        if let MaskShape::Object(object) = &mut mask.shape {
            object.clean = clean;
        }
        draw(shown(&cutout, vec![mask], VisualStyle::default()))
    };
    let [dirty, clean] = [0.0, 1.0].map(|strength| draw(strength).at(0.54, 0.25));
    assert!(dirty[1] > 90 && dirty[0] < 20, "{dirty:?}");
    assert!(clean[1] < dirty[1] && clean[0] > dirty[0] + 40, "{clean:?}");
}

/// Пока правка считается, видно то же, что и до неё, а не весь клип.
#[test]
fn the_mask_before_the_last_stroke_stays_until_the_new_one_is_ready() {
    let shelf = Shelf::new("stand-in");
    let picked = cutout(&shelf, solid("FFFFFF"));
    let mark = Mark {
        does: Does::Add,
        figure: Figure::Stroke { reach: 0.1 },
        points: vec![[0.5; 2]],
    };
    let fixed = |count: usize| {
        let shape = FixedShape {
            side: 4,
            shares: vec![0; 16],
            marks: vec![mark.clone(); count],
        };
        Arc::new(Cutout {
            start: Start::Fixed(Arc::new(shape)),
            ..Cutout::clone(&picked)
        })
    };
    let mut renderer = renderer();
    let mut sides = |takes: &Takes| {
        let mut mask = object(&picked);
        if let MaskShape::Object(object) = &mut mask.shape {
            object.takes = takes.clone();
        }
        let clip = shown(&picked, vec![mask], VisualStyle::default());
        let pixels = shoot(&mut renderer, &timeline(vec![vec![clip]]), seconds(0.5));
        [0.25, 0.75].map(|x| pixels.at(x, 0.5)[0] > 128)
    };
    let takes = |count| {
        let takes = Takes::new(vec![fixed(count)]).unwrap();
        takes.picked_as(picked.clone())
    };
    assert_eq!(sides(&takes(1)), [true, true], "ещё не готово ничего");
    still(&picked, &left_half());
    assert_eq!(sides(&takes(1)), [true, false], "видно выбранный предмет");
    let seen = super::edge_at(&takes(1), seconds(0.5)).unwrap();
    let last = seen.shares[seen.shares.len() - 1];
    assert_eq!((seen.shares[0], last), (255, 0));
    still(&fixed(1), &cover(|x, _| x > 0.5));
    assert_eq!(sides(&takes(2)), [false, true], "видно первый мазок");
    still(&fixed(2), &cover(|_, _| false));
    assert_eq!(sides(&takes(2)), [false, false]);
}

/// Правка видна в полную силу до середины пути к соседней, а там одна форма быстро перетекает в другую.
#[test]
fn the_shape_flows_from_one_fix_to_the_next() {
    let shelf = Shelf::new("takes");
    let white = media(
        "white-10.mp4",
        "-f lavfi -i color=white:s=640x360:r=10:d=1 -c:v libx264 -pix_fmt yuv420p",
    );
    let first = Cutout {
        at: seconds(0.2),
        ..Cutout::clone(&cutout(&shelf, white))
    };
    let second = Cutout {
        at: seconds(0.6),
        ..first.clone()
    };
    let [first, second] = [first, second].map(Arc::new);
    let takes = Takes::new(vec![second.clone(), first.clone()]).unwrap();
    let takes = takes.blended(seconds(0.1));
    let mut mask = object(&first);
    if let MaskShape::Object(object) = &mut mask.shape {
        object.takes = takes;
    }
    let clip = shown(&first, vec![mask], VisualStyle::default());
    let montage = timeline(vec![vec![clip]]);
    // Каждому показу хватает отрезка до перехода и маленького запаса.
    let needs = montage.cutouts_to_make();
    assert_eq!(needs.len(), 2);
    assert!(Arc::ptr_eq(&needs[0].cutout, &first) && Arc::ptr_eq(&needs[1].cutout, &second));
    let near = |time: MediaTime, wanted: f64| (time.as_secs_f64() - wanted).abs() < 1e-6;
    assert!(
        near(needs[0].span.end, 0.45 + 4.0 / 30.0),
        "{:?}",
        needs[0].span
    );
    assert!(
        near(needs[1].span.start, 0.35 - 4.0 / 30.0),
        "{:?}",
        needs[1].span
    );

    let mut renderer = renderer();
    let mut level = |at: f64, x: f64| shoot(&mut renderer, &montage, seconds(at)).at(x, 0.5)[0];
    let print = || {
        let mut printer = Printer::default();
        printer.part(&montage, 0);
        printer.takes_wait()
    };
    still(&first, &left_half());
    // Вторая правка ещё считается: видна первая, но запоминать такой кадр рано.
    assert!(level(0.45, 0.25) > 250 && level(0.45, 0.75) < 5);
    assert!(print());
    still(&second, &cover(|x, _| x > 0.5));
    assert!(!print());
    assert!(level(0.1, 0.25) > 250 && level(0.1, 0.75) < 5);
    assert!(level(0.9, 0.25) < 5 && level(0.9, 0.75) > 250);
    // Рядом с переходом призраков нет: каждая форма сплошная.
    assert!(level(0.35, 0.25) > 250 && level(0.35, 0.75) < 5);
    assert!(level(0.55, 0.25) < 5 && level(0.55, 0.75) > 250);
    // Кадр с 0,4 с стоит ровно посередине между правками.
    let half = [0.25, 0.75].map(|x| level(0.45, x));
    assert!(half.iter().all(|half| (90..200).contains(half)), "{half:?}");
}

#[path = "shown_dust_tests.rs"]
mod dust;
