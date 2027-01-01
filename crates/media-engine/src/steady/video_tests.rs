#![allow(clippy::unwrap_used)]
//! Вся стабилизация на роликах, где движение камеры известно точно: от файла до готового кадра.
use super::{studying::measure, *};
use crate::{
    error::EngineError,
    render::{FrameRenderer, RenderPace},
    test_support::{
        CANVAS, clip, gpu, media, range, read_pixels, replace_file, seconds, segment, timeline,
    },
    timeline::{VisualContent, VisualStyle},
};
use projection::{Projection, Quad};
use std::{path::Path, sync::atomic::AtomicBool};

pub(crate) const FRAMES: usize = 90;
pub(crate) const RATE: f64 = 30.0;
/// Узор крупнее кадра, и камера смотрит на его середину.
const PATTERN: [f64; 2] = [1280.0, 720.0];
const SEEN: Quad = Quad([
    [160.0, 90.0],
    [1120.0, 90.0],
    [1120.0, 630.0],
    [160.0, 630.0],
]);
/// `(скорость, размах)` дрожи каждой координаты каждого угла: вместе едут сдвиг, поворот и наклон.
const SWAYS: [[(f64, f64); 2]; 4] = [
    [(0.61, 14.0), (0.47, 12.0)],
    [(0.61, 15.0), (0.47, 6.0)],
    [(0.61, 8.0), (0.47, 7.0)],
    [(0.61, 9.0), (0.47, 13.0)],
];

/// Камера заодно едет вправо: на столько точек узора за кадр.
fn corner(index: usize, axis: usize, frame: f64, pan: f64) -> f64 {
    let (speed, sway) = SWAYS[index][axis];
    let along = if axis == 0 { pan * frame } else { 0.0 };
    SEEN.0[index][axis] + along + sway * (speed * frame).sin()
}

/// Точка узора → точка кадра в ширинах картинки от её середины.
pub(super) fn camera(frame: usize, pan: f64) -> Projection {
    let seen =
        std::array::from_fn(|index| [0, 1].map(|axis| corner(index, axis, frame as f64, pan)));
    let half = PATTERN[1] / PATTERN[0] / 2.0;
    let frame = Quad([[-0.5, -half], [0.5, -half], [0.5, half], [-0.5, half]]);
    Projection::between(&Quad(seen), &frame).unwrap()
}

/// Что снято и как испорчено.
#[derive(Clone, Default)]
pub(super) struct World {
    /// Кто проходит перед камерой: места в кадре, как их пишут для `overlay`.
    pub(super) walkers: Vec<String>,
    /// Ширина и рост прохожего. `None` — человек у самой камеры.
    pub(super) stature: Option<&'static str>,
    /// Где на стене есть узор, условием `geq`. `None` — везде.
    pub(super) bare: Option<String>,
    /// Затвор открыт половину кадра.
    pub(super) blurred: bool,
    /// Что происходит с готовым кадром: темнота, шум, вспышки.
    pub(super) finish: String,
    /// Чем сжат ролик, словами FFmpeg. Пусто — без потерь.
    pub(super) coder: &'static str,
}

/// Во сколько раз чаще снято то, что потом смажется.
const SHUTTER: usize = 8;

/// `over` — кто проходит перед камерой.
pub(crate) fn film(name: &str, pan: f64, over: &str) -> PathBuf {
    let world = World {
        walkers: vec![over.to_owned()],
        ..World::default()
    };
    film_of(name, pan, &world)
}

pub(super) fn film_of(name: &str, pan: f64, world: &World) -> PathBuf {
    let [width, height] = PATTERN;
    let pace = if world.blurred { SHUTTER } else { 1 };
    // Смаз складывают из кадров вокруг середины выдержки, чтобы место кадра осталось тем же.
    let late = if world.blurred { SHUTTER / 4 } else { 0 };
    let now = format!("((on-1-{late})/{pace})");
    // Фильтр называет углы строками: сначала верхние, потом нижние.
    let places = [0, 1, 3, 2].into_iter().enumerate();
    let places: Vec<String> = places
        .flat_map(|(place, index)| {
            let now = now.clone();
            [0, 1].map(|axis| {
                let (speed, sway) = SWAYS[index][axis];
                let along = if axis == 0 { pan } else { 0.0 };
                format!(
                    "{}{place}={}+{along}*{now}+{sway}*sin({speed}*{now})",
                    ["x", "y"][axis],
                    SEEN.0[index][axis]
                )
            })
        })
        .collect();
    let noise = |size: &str, seed: usize| {
        format!(
            "color=gray:s={size}:r={}:d=3,format=gray,noise=c0s=100:c0_seed={seed},\
gblur=sigma=3,eq=contrast=5",
            30 * pace
        )
    };
    let bare = world.bare.as_ref().map_or(String::new(), |bare| {
        format!(",geq=lum='if({bare},lum(X,Y),128)'")
    });
    let shutter = if world.blurred {
        let half = SHUTTER / 2;
        format!(
            ",tmix=frames={half},select='eq(mod(n,{SHUTTER}),{})',setpts=N/(30*TB)",
            half - 1
        )
    } else {
        String::new()
    };
    let mut graph = format!(
        "{}{bare},perspective={}:sense=source:eval=frame:interpolation=cubic,\
scale=640:360:flags=area,format=gbrp{shutter}[world0]",
        noise(&format!("{width}x{height}"), 3),
        places.join(":"),
    );
    for (number, over) in world.walkers.iter().enumerate() {
        graph += &format!(
            ";{}{},format=gbrp[walker{number}];[world{number}][walker{number}]overlay={over}:\
format=gbrp[world{}]",
            noise(world.stature.unwrap_or("220x330"), 8 + number),
            if world.blurred { ",fps=30" } else { "" },
            number + 1
        );
    }
    let finish = match world.finish.as_str() {
        "" => String::new(),
        finish => format!("{finish},"),
    };
    graph += &format!(
        ";[world{}]{finish}scale=out_color_matrix=bt709,format=yuv420p",
        world.walkers.len()
    );
    let coder = match world.coder {
        "" => "-c:v ffv1",
        coder => coder,
    };
    media(
        name,
        &format!(
            "-filter_complex {graph} -t 3 {coder} -g 1 -r 30 \
-colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv"
        ),
    )
}

pub(crate) const NOBODY: &str = "x=-400:y=0";

pub(crate) fn filmed(source: PathBuf) -> Filmed {
    Filmed {
        source,
        profile: None,
        span: range(0.0, FRAMES as f64 / RATE),
    }
}

/// Середина кадра: ближе к краю отметку файла не спутать с соседней.
pub(crate) fn moment(frame: usize) -> MediaTime {
    seconds((frame as f64 + 0.5) / RATE)
}

/// Где на выправленном кадре стоят несколько точек узора, в пикселях картинки шириной 640.
pub(super) fn shown(steadied: &Steadied, pan: f64, frame: usize) -> Vec<[f64; 2]> {
    let camera = camera(frame, pan);
    let points = [
        [400.0, 220.0],
        [880.0, 200.0],
        [640.0, 360.0],
        [860.0, 520.0],
    ];
    let points = points.iter().map(|point| {
        let filmed = camera.apply(*point).unwrap();
        steadied
            .place(moment(frame), filmed)
            .map(|part| part * 640.0)
    });
    points.collect()
}

fn steady(source: PathBuf, hold: Hold) -> Steadied {
    let record = measure(&gpu(), &filmed(source), &mut |_| true).unwrap();
    assert_eq!(record.poses.len(), FRAMES);
    let sure = record.poses.iter().filter(|pose| pose.is_sure).count();
    assert_eq!(sure, FRAMES, "камера узнана в каждом кадре");
    let wish = SteadyWish {
        hold,
        most_zoom: 1.3,
    };
    path::solve(&record.poses, record.aspect, &wish)
}

/// Самое большое расстояние точек от их места в первом кадре.
fn wander(steadied: &Steadied) -> f64 {
    let first = shown(steadied, 0.0, 0);
    let places = (0..FRAMES).flat_map(|frame| {
        let now = shown(steadied, 0.0, frame);
        now.into_iter().zip(first.clone())
    });
    places
        .map(|(now, first)| (now[0] - first[0]).hypot(now[1] - first[1]))
        .fold(0.0, f64::max)
}

#[test]
fn a_shaking_camera_is_put_on_a_tripod() {
    let steadied = steady(film("steady-shake.mkv", 0.0, NOBODY), Hold::Tripod);
    assert!(steadied.hold_zoom().is_none());
    let wander = wander(&steadied);
    println!(
        "штатив: уход {wander:.2} пикселя, приближение {:.3}",
        steadied.zoom()
    );
    // Сама камера уводит эти точки больше чем на пять пикселей.
    assert!(wander < 1.0, "{wander}");
}

#[test]
fn a_person_who_walks_by_does_not_carry_the_camera_away() {
    let walker = "x=-220+6*n:y=20";
    let steadied = steady(film("steady-walker.mkv", 0.0, walker), Hold::Tripod);
    let wander = wander(&steadied);
    println!("прохожий: уход {wander:.2} пикселя");
    assert!(steadied.hold_zoom().is_none() && wander < 1.6, "{wander}");
}

#[test]
fn a_trembling_pan_is_smooth_on_the_screen() {
    let pan = 1.5;
    let steadied = steady(
        film("steady-pan.mkv", pan, NOBODY),
        Hold::Smooth { window: 0.5 },
    );
    let paths: Vec<_> = (0..FRAMES)
        .map(|frame| shown(&steadied, pan, frame))
        .collect();
    let jerks = paths.windows(3).flat_map(|near| {
        (0..near[0].len()).map(|point| {
            let [x, y] = [0, 1].map(|axis| {
                near[0][point][axis] - 2.0 * near[1][point][axis] + near[2][point][axis]
            });
            x.hypot(y)
        })
    });
    let jerk = jerks.fold(0.0, f64::max);
    println!(
        "проезд: рывок {jerk:.2} пикселя, приближение {:.3}",
        steadied.zoom()
    );
    assert!(jerk < 0.8, "{jerk}");
    let passed = paths[0][2][0] - paths[FRAMES - 1][2][0];
    assert!(passed > 40.0, "камера всё ещё едет: {passed}");
}

/// Насколько отличаются два кадра, если край не считать.
fn difference(a: &[u8], b: &[u8]) -> f64 {
    let (width, height) = (CANVAS.width as usize, CANVAS.height as usize);
    let rows = height / 8..height * 7 / 8;
    let mut sum = 0.0;
    let mut count = 0.0;
    for row in rows {
        for column in width / 8..width * 7 / 8 {
            let place = (row * width + column) * 4;
            sum += f64::from(a[place].abs_diff(b[place]));
            count += 1.0;
        }
    }
    sum / count
}

#[test]
fn the_picture_itself_stands_still_and_has_no_empty_edges() {
    let source = film("steady-shake.mkv", 0.0, NOBODY);
    let folder = std::env::temp_dir().join(format!("fasticreator-steady-{}", std::process::id()));
    let shelf = SteadyShelf {
        folder: folder.clone(),
        edges: folder.join("edges"),
        limit: 1 << 30,
    };
    let need = SteadyNeed {
        by: SteadyBy::Camera(filmed(source.clone())),
        wish: SteadyWish {
            hold: Hold::Tripod,
            most_zoom: 1.3,
        },
        fill: None,
    };
    let ready = |needs: &[SteadyNeed]| {
        let never = AtomicBool::new(false);
        steady_now(&gpu(), &shelf, needs, &never, &mut |_| {}).unwrap()
    };
    let steadied = ready(std::slice::from_ref(&need)).remove(0).unwrap();
    // Второй раз замер берётся с диска и даёт то же самое.
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    assert_eq!(ready(std::slice::from_ref(&need)), [Some(steadied.clone())]);
    std::fs::remove_dir_all(&folder).unwrap();

    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut frames = |steady: CameraPath| -> Vec<Vec<u8>> {
        let content = VisualContent::Media(segment(source.clone(), 0.0));
        let mut only = clip(1, content, VisualStyle::default());
        only.steady = steady;
        let montage = timeline(vec![vec![only]]);
        let shown = [5, 14, 23].map(|frame| {
            let frame = renderer.render(&montage, moment(frame), CANVAS).unwrap();
            assert!(frame.issues.is_empty(), "{:?}", frame.issues);
            read_pixels(&frame).tight()
        });
        shown.into()
    };
    let raw = frames(CameraPath::AsFilmed);
    let calm = frames(CameraPath::Ready(steadied));
    let shake = difference(&raw[0], &raw[1]).max(difference(&raw[1], &raw[2]));
    let rest = difference(&calm[0], &calm[1]).max(difference(&calm[1], &calm[2]));
    println!("кадры различаются на {shake:.1}, выправленные — на {rest:.1}");
    assert!(rest < shake / 6.0, "{shake} {rest}");
    // Чёрного края не видно: узор серый, и ни один угол не пуст.
    for frame in &calm {
        let last = frame.len() - 4;
        let width = CANVAS.width as usize * 4;
        for corner in [0, width - 4, last + 4 - width, last] {
            assert!(frame[corner + 3] == 255, "угол пуст");
        }
    }
}

#[test]
fn an_object_can_be_held_instead_of_the_camera() {
    // Предмет идёт по кадру и слегка дрожит.
    let place = |frame: usize| {
        let at = frame as f64;
        [0.0004 * at + 0.003 * (at * 0.9).sin(), 0.002 * at.cos()]
    };
    let frames: Vec<HeldFrame> = (0..FRAMES)
        .map(|frame| HeldFrame {
            from: seconds(frame as f64 / RATE),
            place: place(frame),
        })
        .collect();
    let need = |most_zoom| SteadyNeed {
        by: SteadyBy::Object {
            aspect: 9.0 / 16.0,
            frames: frames.clone().into(),
        },
        wish: SteadyWish {
            hold: Hold::Tripod,
            most_zoom,
        },
        fill: None,
    };
    let shelf = SteadyShelf {
        folder: "/nonexistent".into(),
        edges: "/nonexistent".into(),
        limit: 0,
    };
    let never = AtomicBool::new(false);
    let needs = [need(1.3), need(1.01)];
    let ready = steady_now(&gpu(), &shelf, &needs, &never, &mut |_| {}).unwrap();
    let [held, loose] = [0, 1].map(|number| ready[number].clone().unwrap());
    assert!(held.hold_zoom().is_none());
    let home = held.place(moment(0), place(0));
    for frame in 0..FRAMES {
        let now = held.place(moment(frame), place(frame));
        assert!((now[0] - home[0]).hypot(now[1] - home[1]) < 1e-9, "{frame}");
    }
    // Предмет уходит дальше, чем разрешено обрезать: держать его намертво нельзя.
    assert!(loose.hold_zoom().is_some() && loose.zoom() <= 1.01 * 1.0021);
}

/// Полка в своей папке: уходит вместе с проверкой.
pub(super) struct OwnShelf(pub(super) SteadyShelf);

impl OwnShelf {
    pub(super) fn new(name: &str) -> Self {
        let name = format!("fasticreator-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        Self(SteadyShelf {
            edges: folder.join("edges"),
            folder,
            limit: 1 << 30,
        })
    }

    /// Сколько замеров лежит на диске.
    fn measured(&self) -> usize {
        std::fs::read_dir(&self.0.folder).map_or(0, Iterator::count)
    }
}

impl Drop for OwnShelf {
    fn drop(&mut self) {
        // Ни одного замера могло и не быть: тогда и папки нет.
        let _ = std::fs::remove_dir_all(&self.0.folder);
    }
}

/// Штатив на отрезке файла, в секундах.
fn on_tripod(source: &Path, most_zoom: f64, [start, end]: [f64; 2]) -> SteadyNeed {
    SteadyNeed {
        by: SteadyBy::Camera(Filmed {
            span: range(start, end),
            ..filmed(source.to_owned())
        }),
        wish: SteadyWish {
            hold: Hold::Tripod,
            most_zoom,
        },
        fill: None,
    }
}

/// Файл смотрят один раз: ползунок, укороченный клип и следующий запуск программы берут готовый замер.
#[test]
fn a_file_once_studied_is_not_looked_at_again() {
    let source = film("steady-shake.mkv", 0.0, NOBODY);
    let shelf = OwnShelf::new("steady-once");
    let mut records = Records::default();
    let study = |records: &mut Records, need: &SteadyNeed| {
        let mut looked = Vec::new();
        let studied = records.study(&gpu(), &shelf.0, need, &mut |share| {
            looked.push(share);
            true
        });
        // Замер рассказывает о каждом кадре, а решение — только спрашивает, не пора ли бросить.
        let is_looked = looked.iter().any(|share| *share > 0.0);
        (studied.unwrap().steadied, is_looked)
    };
    let (first, is_looked) = study(&mut records, &on_tripod(&source, 1.3, [0.0, 2.0]));
    assert!(is_looked && shelf.measured() == 1);
    let (tighter, is_looked) = study(&mut records, &on_tripod(&source, 1.01, [0.0, 2.0]));
    assert!(!is_looked && tighter.zoom() < first.zoom());
    let (_, is_looked) = study(&mut records, &on_tripod(&source, 1.3, [0.5, 1.5]));
    assert!(!is_looked, "короткий отрезок внутри известного");
    let (again, is_looked) = study(
        &mut Records::default(),
        &on_tripod(&source, 1.3, [0.0, 2.0]),
    );
    assert!(!is_looked && again == first, "замер лежит на диске");
    // Кусок лежит рядом с длинным: другому процессу взять его больше неоткуда.
    assert_eq!(shelf.measured(), 2);
}

/// Файл подменили на том же месте: прежний замер к нему не относится, даже пока он в памяти.
#[test]
fn another_file_at_the_same_place_is_studied_anew() {
    let shelf = OwnShelf::new("steady-replaced");
    std::fs::create_dir_all(&shelf.0.folder).unwrap();
    let place = shelf.0.folder.with_extension("mkv");
    std::fs::copy(film("steady-shake.mkv", 0.0, NOBODY), &place).unwrap();
    let records = Records::default();
    let study = |span| {
        let need = on_tripod(&place, 1.5, span);
        let studied = records.study(&gpu(), &shelf.0, &need, &mut |_| true);
        studied.unwrap().steadied
    };
    let first = study([0.0, 1.0]);
    std::fs::copy(film("steady-pan.mkv", 4.0, NOBODY), &place).unwrap();
    let whole = study([0.0, 1.0]);
    let part = study([0.0, 0.5]);
    std::fs::remove_file(&place).unwrap();
    assert_ne!(whole, first);
    assert!(part.hold_zoom().is_some() || part.zoom() != first.zoom());
    assert_eq!(shelf.measured(), 3, "два целых и кусок второго");
}

/// Замер идёт минуты, а на чужом диске и вовсе виснет. Готовое в это время берут и кладут без него: иначе зависший остановил бы и того, кто пришёл ему на смену.
#[test]
fn a_long_measurement_holds_nobody() {
    let source = film("steady-shake.mkv", 0.0, NOBODY);
    let shelf = OwnShelf::new("steady-aside");
    let records = Records::default();
    let mut has_asked = false;
    let need = on_tripod(&source, 1.3, [0.0, 1.0]);
    let studied = records.study(&gpu(), &shelf.0, &need, &mut |_| {
        if !std::mem::replace(&mut has_asked, true) {
            let (records, shelf, filmed) =
                (records.clone(), shelf.0.clone(), filmed(source.clone()));
            let (tells, heard) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let seen = SeenFilmed::of(&filmed);
                let found = seen.map(|seen| records.find(&shelf, &seen).is_some());
                // Проверка могла уже упасть: слушать тогда некому.
                let _ = tells.send(found);
            });
            let answer = heard.recv_timeout(std::time::Duration::from_secs(20));
            assert_eq!(answer, Ok(Ok(false)), "замок держат, пока смотрят ролик");
        }
        true
    });
    assert!(studied.is_ok() && has_asked);
}

/// Бросить можно и замер, и решение: ползунок двигают, клип убирают, программу закрывают.
#[test]
fn both_halves_of_the_work_can_be_dropped() {
    let source = film("steady-shake.mkv", 0.0, NOBODY);
    let shelf = OwnShelf::new("steady-dropped");
    let records = Records::default();
    // Плавный путь считают много кругов: за это время спросить успеют.
    let need = SteadyNeed {
        wish: SteadyWish {
            hold: Hold::Smooth { window: 0.5 },
            most_zoom: 1.3,
        },
        ..on_tripod(&source, 1.3, [0.0, 2.0])
    };
    let dropped = records.study(&gpu(), &shelf.0, &need, &mut |share| share < 0.5);
    assert_eq!(dropped.err(), Some(EngineError::Cancelled));
    assert_eq!(shelf.measured(), 0, "половину замера за целый не выдают");
    let SteadyBy::Camera(filmed) = &need.by else {
        unreachable!("просьба о камере");
    };
    let watch = &mut |_| true;
    records.measured(&gpu(), &shelf.0, filmed, watch).unwrap();
    let dropped = records.study(&gpu(), &shelf.0, &need, &mut |_| false);
    assert_eq!(dropped.err(), Some(EngineError::Cancelled));
}

/// Что под рукой, решают по приметам, которые сняли заранее: под замком памяти диска нет вовсе. Поэтому кусок находится, даже когда файла уже не достать.
#[test]
fn what_is_at_hand_is_found_without_the_disk() {
    let shelf = OwnShelf::new("steady-hand");
    std::fs::create_dir_all(&shelf.0.folder).unwrap();
    let source = shelf.0.folder.with_extension("mkv");
    std::fs::copy(film("steady-shake.mkv", 0.0, NOBODY), &source).unwrap();
    let records = Records::default();
    let need = on_tripod(&source, 1.3, [0.0, 1.0]);
    records
        .study(&gpu(), &shelf.0, &need, &mut |_| true)
        .unwrap();
    let SteadyBy::Camera(part) = on_tripod(&source, 1.3, [0.2, 0.8]).by else {
        unreachable!("просьба о камере");
    };
    let seen = SeenFilmed::of(&part).unwrap();
    std::fs::remove_file(&source).unwrap();
    assert!(records.find(&shelf.0, &seen).is_some());
}

/// Ролик заменили, пока мерили тряску. Замер прежнего не достаётся новому: ни с диска, ни из памяти. Попросят снова — смерят новый.
#[test]
fn a_file_replaced_while_it_was_measured_gets_no_former_answer() {
    let shelf = OwnShelf::new("steady-meanwhile");
    std::fs::create_dir_all(&shelf.0.folder).unwrap();
    let source = shelf.0.folder.with_extension("mkv");
    std::fs::copy(film("steady-shake.mkv", 0.0, NOBODY), &source).unwrap();
    let still = film("steady-pan.mkv", 4.0, NOBODY);
    let need = on_tripod(&source, 1.5, [0.0, 1.0]);
    let records = Records::default();
    let mut is_replaced = false;
    let told = records.study(&gpu(), &shelf.0, &need, &mut |share| {
        if share > 0.5 && !std::mem::replace(&mut is_replaced, true) {
            replace_file(&source, &still);
        }
        true
    });
    assert!(is_replaced);
    assert_eq!(
        told.unwrap_err(),
        EngineError::SourceChanged(source.clone())
    );
    assert_eq!(shelf.measured(), 0, "полупрежний замер положили на диск");
    let anew = records.study(&gpu(), &shelf.0, &need, &mut |_| true);
    std::fs::remove_file(&source).unwrap();
    assert!(anew.is_ok() && shelf.measured() == 1);
}
