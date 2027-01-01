#![allow(clippy::unwrap_used)]
use super::{
    grid::{Bends, COLUMNS, ROWS},
    path::solve,
    watch::Pose,
    *,
};
use crate::test_support::seconds;

const ASPECT: f64 = 9.0 / 16.0;
const RATE: f64 = 30.0;
const FLAT: Bends = [[0.0; 2]; COLUMNS * ROWS];

/// Дрожь руки: несколько частот, которые не складываются в повтор.
fn tremble(frame: usize) -> [f64; 3] {
    let at = frame as f64 / RATE;
    [
        0.004 * (at * 17.0).sin() + 0.003 * (at * 41.0).sin(),
        0.005 * (at * 13.0).cos() + 0.002 * (at * 53.0).sin(),
        0.006 * (at * 11.0).sin(),
    ]
}

/// Путь камеры: она едет вправо на `pan` ширин в секунду и дрожит.
fn filmed(count: usize, pan: f64) -> Vec<Pose> {
    (0..count)
        .map(|frame| {
            let [x, y, angle] = tremble(frame);
            let at = frame as f64 / RATE;
            Pose {
                from: seconds(at),
                scene: 1,
                motion: Motion::from_parts(1.0, angle, [x - pan * at, y]),
                bends: FLAT,
                is_sure: true,
            }
        })
        .collect()
}

/// Где на выправленном кадре предмет, который стоит в мире на месте.
fn shown(poses: &[Pose], steadied: &Steadied, point: [f64; 2]) -> Vec<[f64; 2]> {
    let places = poses.iter().map(|pose| {
        let filmed = pose.motion.apply(point);
        let place = steadied.place(pose.from, filmed);
        place.map(|part| part / steadied.zoom())
    });
    places.collect()
}

/// Самый большой рывок: насколько меняется скорость от кадра к кадру.
fn jerk(path: &[[f64; 2]]) -> f64 {
    let jerks = path.windows(3).map(|near| {
        let [x, y] = [0, 1].map(|axis| near[0][axis] - 2.0 * near[1][axis] + near[2][axis]);
        x.hypot(y)
    });
    jerks.fold(0.0, f64::max)
}

fn is_covered(steadied: &Steadied) -> bool {
    let half = ASPECT / 2.0;
    steadied.frames.iter().all(|frame| {
        [[-0.5, -half], [0.5, -half], [0.5, half], [-0.5, half]]
            .into_iter()
            .all(|corner| {
                let [x, y] = steadied.origin(frame.from, corner);
                x.abs() <= 0.5 + 1e-6 && y.abs() <= half + 1e-6
            })
    })
}

const fn wish(hold: Hold, most_zoom: f64) -> SteadyWish {
    SteadyWish { hold, most_zoom }
}

#[test]
fn a_trembling_pan_becomes_smooth_and_keeps_going() {
    let poses = filmed(180, 0.2);
    let steadied = solve(&poses, ASPECT, &wish(Hold::Smooth { window: 0.5 }, 1.2));
    let raw: Vec<_> = poses
        .iter()
        .map(|it| it.motion.apply([0.1, 0.05]))
        .collect();
    let calm = shown(&poses, &steadied, [0.1, 0.05]);
    assert!(
        jerk(&calm) < jerk(&raw) / 20.0,
        "{} {}",
        jerk(&raw),
        jerk(&calm)
    );
    // Камера как ехала, так и едет, и на краях ролика не отстаёт.
    for frame in [0, 90, 179] {
        let miss = calm[frame][0] - (0.1 - 0.2 * frame as f64 / RATE);
        assert!(miss.abs() < 0.012, "{frame} {miss}");
    }
    assert!(
        steadied.zoom() > 1.0 && steadied.zoom() < 1.08,
        "{}",
        steadied.zoom()
    );
    assert!(is_covered(&steadied));
}

#[test]
fn a_tripod_stands_still_or_says_that_it_cannot() {
    let poses = filmed(150, 0.0);
    let steadied = solve(&poses, ASPECT, &wish(Hold::Tripod, 1.2));
    assert!(steadied.hold_zoom().is_none() && is_covered(&steadied));
    let calm = shown(&poses, &steadied, [0.2, -0.1]);
    for place in &calm {
        let [x, y] = [0, 1].map(|axis| place[axis] - calm[0][axis]);
        assert!(x.hypot(y) < 1e-9);
    }
    // Камера прошла целую ширину кадра: стоять ей не на чем.
    let gone = filmed(150, 0.2);
    let steadied = solve(&gone, ASPECT, &wish(Hold::Tripod, 1.2));
    assert!(is_covered(&steadied) && steadied.zoom() <= 1.2 * 1.01);
    assert!(steadied.hold_zoom().is_some_and(|zoom| zoom > 5.0));
}

#[test]
fn a_tripod_names_the_zoom_that_is_enough() {
    let poses = filmed(150, 0.0);
    let tight = solve(&poses, ASPECT, &wish(Hold::Tripod, 1.005));
    let needed = tight.hold_zoom().expect("столько мало");
    assert!(needed > 1.005 && needed < 1.2, "{needed}");
    let almost = solve(&poses, ASPECT, &wish(Hold::Tripod, needed - 0.001));
    assert!(almost.hold_zoom().is_some());
    let enough = solve(&poses, ASPECT, &wish(Hold::Tripod, needed));
    assert!(enough.hold_zoom().is_none());
}

#[test]
fn a_tight_crop_limit_is_kept_without_a_new_jolt() {
    let mut poses = filmed(240, 0.0);
    // Посреди ролика камеру за две секунды перевели на другое место.
    for (frame, pose) in poses.iter_mut().enumerate() {
        let passed = ((frame as f64 - 90.0) / 60.0).clamp(0.0, 1.0);
        let turned = Motion::shift([-0.4 * passed * passed * (3.0 - 2.0 * passed), 0.0]);
        pose.motion = pose.motion.then(&turned);
    }
    let steadied = solve(&poses, ASPECT, &wish(Hold::Smooth { window: 1.5 }, 1.05));
    assert!(steadied.zoom() <= 1.05 * 1.01, "{}", steadied.zoom());
    assert!(is_covered(&steadied));
    let raw: Vec<_> = poses.iter().map(|it| it.motion.apply([0.0, 0.0])).collect();
    let calm = shown(&poses, &steadied, [0.0, 0.0]);
    assert!(
        jerk(&calm) < jerk(&raw) / 3.0,
        "{} {}",
        jerk(&raw),
        jerk(&calm)
    );
}

#[test]
fn a_cut_inside_the_file_is_not_smoothed_over() {
    let mut poses = filmed(120, 0.1);
    for pose in &mut poses[60..] {
        pose.scene = 2;
        pose.motion = Motion::from_parts(1.0, 0.0, [0.3, 0.1]);
    }
    let steadied = solve(&poses, ASPECT, &wish(Hold::Smooth { window: 0.5 }, 1.2));
    // Вторая сцена снята со штатива, и соседство с первой её не сдвинуло.
    let zoom = steadied.zoom();
    let [x, y] = steadied.place(poses[60].from, [0.2, 0.1]);
    assert!((x / zoom - 0.2).abs() < 1e-6 && (y / zoom - 0.1).abs() < 1e-6);
}

#[test]
fn only_the_trembling_part_of_a_bend_is_taken_away() {
    let mut poses = filmed(120, 0.0);
    let bend = |frame: usize| {
        let slow = 0.004 * frame as f64 / 120.0;
        let fast = 0.003 * if frame.is_multiple_of(2) { 1.0 } else { -1.0 };
        (slow + fast, slow)
    };
    for (frame, pose) in poses.iter_mut().enumerate() {
        pose.motion = Motion::STILL;
        pose.bends = [[bend(frame).0 as f32, 0.0]; COLUMNS * ROWS];
    }
    let steadied = solve(&poses, ASPECT, &wish(Hold::Smooth { window: 0.5 }, 1.2));
    for (frame, pose) in poses.iter().enumerate().take(80).skip(40) {
        let (whole, slow) = bend(frame);
        let [x, _] = steadied.place(pose.from, [0.1 + whole, 0.0]);
        let miss = x / steadied.zoom() - 0.1 - slow;
        assert!(miss.abs() < 3e-4, "{frame} {miss}");
    }
}

fn folder_named(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("fasticreator-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn shelf_in(folder: &std::path::Path) -> SteadyShelf {
    SteadyShelf {
        folder: folder.join("motion"),
        edges: folder.join("edges"),
        limit: u64::MAX,
    }
}

/// Клип из того же файла целиком лежит внутри другого. Его замер берут из длинного, и найти его потом обязаны и другие процессы: экспорт готовит пути в одном, а читает в другом.
#[test]
fn a_piece_of_a_longer_shot_is_found_on_the_disk_too() {
    let folder = folder_named("steady-piece");
    let source = folder.join("street.mp4");
    std::fs::write(&source, "video").unwrap();
    let need = |from: f64, to: f64| SteadyNeed {
        by: SteadyBy::Camera(Filmed {
            source: source.clone(),
            profile: None,
            span: crate::time::MediaRange::new(seconds(from), seconds(to)),
        }),
        wish: wish(Hold::Smooth { window: 0.5 }, 1.2),
        fill: None,
    };
    let (long, short) = (need(0.0, 4.0), need(1.0, 2.0));
    let shelf = shelf_in(&folder);
    let SteadyBy::Camera(whole) = &long.by else {
        unreachable!()
    };
    let record = super::record::Record {
        aspect: ASPECT,
        poses: filmed(120, 0.0),
    };
    record.write(&shelf.record_of(whole).unwrap()).unwrap();
    let needs = [long, short];
    // Сам по себе он не известен: имя замера — его отрезок.
    let alone = || steady_known(&shelf, &needs[1..]).0.remove(0);
    assert_eq!(alone(), KnownPath::Missing);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let gpu = crate::test_support::gpu();
    let made = steady_now(&gpu, &shelf, &needs, &cancel, &mut |_| {}).unwrap();
    assert!(made.iter().all(Option::is_some));
    assert!(matches!(alone(), KnownPath::Ready(_)), "короткий потерялся");
    std::fs::remove_dir_all(folder).unwrap();
}

/// Папка куска на месте, а внутри не всё: описание испорчено или ролика нет. Готовым такой кусок не называют, иначе его ждали бы вечно.
#[test]
fn a_broken_part_of_edges_is_not_called_ready() {
    let folder = folder_named("steady-broken-edges");
    let source = folder.join("street.mp4");
    std::fs::write(&source, "video").unwrap();
    let part = EdgePart {
        source,
        profile: None,
        number: 0,
    };
    let shelf = folder.join("edges");
    for broken in ["film", "trust"] {
        let film = folder.join("film.mp4");
        std::fs::write(&film, "film").unwrap();
        super::edges::keep_ready(&shelf, &part, &film, &[seconds(0.0)]);
        assert!(part.is_on(&shelf));
        let own = std::fs::read_dir(&shelf).unwrap().next().unwrap().unwrap();
        match broken {
            "film" => std::fs::remove_file(own.path().join("film")).unwrap(),
            _ => std::fs::write(own.path().join("trust"), "rubbish").unwrap(),
        }
        assert!(!part.is_on(&shelf), "{broken}");
        let gpu = crate::test_support::gpu();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let style = crate::films::FilmStyle::default();
        let made = make_edges(&gpu, &shelf, &part, style, &cancel, &mut |_| {});
        // Файл здесь не настоящий, и достроить кусок не из чего. Но и готовым его не назвали.
        assert!(made.is_err(), "{broken}: {made:?}");
        let _ = std::fs::remove_dir_all(own.path());
    }
    std::fs::remove_dir_all(folder).unwrap();
}
