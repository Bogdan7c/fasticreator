#![allow(clippy::unwrap_used)]
//! Трудные съёмки с точно известной тряской: ночь, голая стена, толпа, смаз.
use super::{
    studying::measure,
    video_tests::{FRAMES, OwnShelf, World, film_of, filmed, shown},
    *,
};
use crate::{
    error::EngineError,
    test_support::{gpu, media},
};

/// Что увидит зритель, когда камеру ставят на штатив: в пикселях картинки шириной 640.
#[derive(Debug)]
struct Seen {
    /// Насколько стена уходит от своего места: медиана и худшие 5 %.
    away: [f64; 2],
    /// Насколько она сдвигается за один кадр: то же.
    shaky: [f64; 2],
    scenes: u32,
    unsure: usize,
}

fn spread(mut numbers: Vec<f64>) -> [f64; 2] {
    numbers.sort_by(f64::total_cmp);
    let at = |share: usize| numbers.get(numbers.len() * share / 100).copied();
    [at(50), at(95)].map(Option::unwrap_or_default)
}

fn look(name: &str, world: &World) -> Seen {
    let record = measure(&gpu(), &filmed(film_of(name, 0.0, world)), &mut |_| true).unwrap();
    assert_eq!(record.poses.len(), FRAMES);
    let wish = SteadyWish {
        hold: Hold::Tripod,
        most_zoom: 3.0,
    };
    let steadied = path::solve(&record.poses, record.aspect, &wish);
    let paths: Vec<Vec<[f64; 2]>> = (0..FRAMES)
        .map(|frame| {
            let places = shown(&steadied, 0.0, frame).into_iter();
            // Приближение увеличило бы и промах.
            places
                .map(|place| place.map(|part| part / steadied.zoom()))
                .collect()
        })
        .collect();
    // На кадрах, где не видно ничего, зритель и сравнить не может.
    let is_seen = |frame: &usize| record.poses[*frame].is_sure;
    let paths: Vec<_> = (0..FRAMES)
        .filter(is_seen)
        .map(|frame| paths[frame].clone())
        .collect();
    if paths.is_empty() {
        return Seen {
            away: [0.0; 2],
            shaky: [0.0; 2],
            scenes: record.poses.last().unwrap().scene,
            unsure: FRAMES,
        };
    }
    let count = paths[0].len();
    let middle: Vec<[f64; 2]> = (0..count)
        .map(|point| {
            [0, 1].map(|axis| {
                let sum: f64 = paths.iter().map(|places| places[point][axis]).sum();
                sum / paths.len() as f64
            })
        })
        .collect();
    let apart = |a: &[f64; 2], b: &[f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let away = paths.iter().flat_map(|places| places.iter().zip(&middle));
    let near = paths.windows(2);
    let near = near.flat_map(|near| near[0].iter().zip(&near[1]));
    Seen {
        away: spread(away.map(|(a, b)| apart(a, b)).collect()),
        shaky: spread(near.map(|(a, b)| apart(a, b)).collect()),
        scenes: record.poses.last().unwrap().scene,
        unsure: record.poses.iter().filter(|pose| !pose.is_sure).count(),
    }
}

/// Прохожие по пояс и в рост: над головами и между людьми виден фон.
const PERSON: &str = "96x250";

/// Каждый идёт своей дорогой: `(начало, скорость)` по горизонтали и место по вертикали.
fn crowd(count: usize) -> World {
    let people = [
        (-60, 4, 120),
        (560, -5, 140),
        (120, 3, 110),
        (420, -3, 150),
        (-200, 6, 130),
        (300, 2, 115),
        (640, -4, 125),
        (40, 5, 145),
        (700, -6, 110),
        (-300, 5, 135),
        (220, -2, 120),
        (480, 3, 140),
    ];
    let people = people.iter().take(count);
    World {
        walkers: people
            .map(|(start, speed, top)| format!("x={start}+{speed}*n:y={top}"))
            .collect(),
        stature: Some(PERSON),
        ..World::default()
    }
}

fn worlds() -> Vec<(&'static str, World)> {
    let usual = World::default;
    let finish = |finish: &str| World {
        finish: finish.into(),
        ..usual()
    };
    let one = |over: &str| World {
        walkers: vec![over.into()],
        ..usual()
    };
    let dim = |light: f64, noise: u32| {
        finish(&format!(
            "lutrgb=r=val*{light}:g=val*{light}:b=val*{light},noise=alls={noise}:allf=t"
        ))
    };
    vec![
        ("обычный", usual()),
        ("зерно", dim(0.6, 25)),
        ("сумерки", dim(0.25, 25)),
        ("ночь", dim(0.12, 25)),
        ("тёмная ночь", dim(0.08, 35)),
        ("бледный узор", finish("eq=contrast=0.12")),
        (
            "голая стена",
            finish("eq=contrast=0.04,noise=alls=4:allf=t"),
        ),
        (
            "стена с картиной",
            World {
                bare: Some("between(X,700,900)*between(Y,250,400)".into()),
                ..finish("noise=alls=6:allf=t")
            },
        ),
        (
            "человек на полкадра",
            one("x=170+25*sin(0.15*n):y=0:eval=frame"),
        ),
        ("толпа", crowd(6)),
        ("плотная толпа", crowd(12)),
        (
            "смаз",
            World {
                blurred: true,
                ..usual()
            },
        ),
        (
            "вспышки",
            finish("eq=brightness='if(lt(mod(n,18),2),0.5,0)':eval=frame"),
        ),
        (
            "погас свет",
            finish("lutrgb=r=16:g=16:b=16:enable='between(n,30,49)',noise=alls=6:allf=t"),
        ),
        (
            "ничего не видно",
            finish("lutrgb=r=90:g=90:b=90,noise=alls=6:allf=t"),
        ),
        (
            "ночь, толпа и смаз",
            World {
                blurred: true,
                finish: dim(0.2, 20).finish,
                ..crowd(6)
            },
        ),
    ]
}

fn world(name: &str) -> World {
    let mut worlds = worlds().into_iter();
    worlds.find(|(known, _)| *known == name).unwrap().1
}

/// Стена стоит на месте: `away` и `shaky` — худшее, что ещё можно в самых плохих 5 % случаев.
fn stands(name: &str, away: f64, shaky: f64) -> Seen {
    let seen = look(&file_name(name), &world(name));
    println!("{name}: {seen:?}");
    assert_eq!(seen.scenes, 1, "{name}: клип рассыпался на обрывки");
    assert!(
        seen.away[1] < away && seen.shaky[1] < shaky,
        "{name}: {seen:?}"
    );
    seen
}

fn file_name(name: &str) -> String {
    format!("hard-{}.mkv", name.replace([' ', ','], "-"))
}

#[test]
fn darkness_and_grain_do_not_break_the_tripod() {
    for name in ["зерно", "сумерки", "ночь"] {
        assert_eq!(stands(name, 0.7, 0.5).unsure, 0);
    }
}

#[test]
fn a_nearly_bare_wall_still_stands() {
    stands("голая стена", 0.7, 0.4);
    // Весь узор — небольшая картина: места вокруг неё держатся только на ней.
    stands("стена с картиной", 2.2, 1.3);
}

#[test]
fn people_who_fill_the_frame_do_not_carry_it_away() {
    stands("человек на полкадра", 1.0, 0.6);
    stands("толпа", 2.0, 1.6);
}

#[test]
fn blur_and_flashes_do_not_shake_the_picture() {
    stands("смаз", 0.8, 0.5);
    stands("вспышки", 0.6, 0.3);
}

#[test]
fn lights_going_out_do_not_cut_the_scene() {
    let seen = stands("погас свет", 0.8, 0.4);
    assert_eq!(seen.unsure, 20, "камеру в темноте не выдумывают");
}

#[test]
fn a_clip_where_nothing_is_visible_says_so() {
    let name = "ничего не видно";
    let film = filmed(film_of(&file_name(name), 0.0, &world(name)));
    let shelf = OwnShelf::new("steady-nothing");
    let need = SteadyNeed {
        by: SteadyBy::Camera(film),
        wish: SteadyWish {
            hold: Hold::Tripod,
            most_zoom: 1.2,
        },
        fill: None,
    };
    let study = || {
        let mut looked = 0;
        let answer = Records::default().study(&gpu(), &shelf.0, &need, &mut |_| {
            looked += 1;
            true
        });
        assert_eq!(answer.err(), Some(EngineError::NothingToTrack));
        looked
    };
    assert!(study() > 1);
    // И это итог: второй раз тот же файл не смотрят, а экспорт не принимает его за несделанное.
    assert_eq!(study(), 0);
    let (known, _) = steady_known(&shelf.0, std::slice::from_ref(&need));
    assert_eq!(known, [KnownPath::Hopeless]);
}

/// Склейка: до неё одна стена, после неё другая (зеркальная), и это две сцены без единой догадки.
#[test]
fn a_real_cut_still_starts_another_scene() {
    let first = film_of(&file_name("обычный"), 0.0, &world("обычный"));
    let second = film_of(
        &file_name("человек на полкадра"),
        0.0,
        &world("человек на полкадра"),
    );
    let joined = media(
        "hard-cut.mkv",
        &format!(
            "-i {} -i {} -filter_complex [0]trim=end_frame=40,setpts=N/(30*TB)[a];\
[1]trim=start_frame=45,setpts=N/(30*TB),hflip[b];[a][b]concat=n=2:v=1,format=yuv420p -c:v ffv1 -g 1 -r 30",
            first.display(),
            second.display()
        ),
    );
    let record = measure(&gpu(), &filmed(joined), &mut |_| true).unwrap();
    let scenes: Vec<u32> = record.poses.iter().map(|pose| pose.scene).collect();
    assert_eq!(scenes[..40], [scenes[0]; 40], "до склейки");
    assert_eq!(scenes[40..], vec![scenes[0] + 1; scenes.len() - 40]);
    assert!(record.poses.iter().all(|pose| pose.is_sure));
}

/// Сжатие размазывает зерно, и на одном кадре его не отличить от узора.
#[test]
fn compressed_grain_in_the_dark_is_not_taken_for_a_picture() {
    let world = World {
        coder: "-c:v libx264 -preset veryfast -crf 20",
        ..world("погас свет")
    };
    let film = filmed(film_of("hard-dark-h264.mp4", 0.0, &world));
    let record = measure(&gpu(), &film, &mut |_| true).unwrap();
    let unsure = record.poses.iter().filter(|pose| !pose.is_sure).count();
    assert_eq!(record.poses.last().unwrap().scene, 1);
    assert!((18..=22).contains(&unsure), "{unsure}");
}

/// Стенд: печатает таблицу по всем съёмкам. Пороги стоят в проверках выше.
#[test]
#[ignore = "стенд для замеров, не проверка"]
fn table_of_hard_footage() {
    let only = std::env::var("ONLY").unwrap_or_default();
    for (name, world) in worlds() {
        // На нём и смотреть нечего: ответ — отказ, и он проверен отдельно.
        if !name.contains(&only) || name == "ничего не видно" {
            continue;
        }
        let seen = look(&file_name(name), &world);
        println!(
            "СТЕНД {name:22} уход {:6.2} / {:6.2}   дрожь {:5.2} / {:5.2}   сцен {:2}, угадано {:2} из {FRAMES}",
            seen.away[0], seen.away[1], seen.shaky[0], seen.shaky[1], seen.scenes, seen.unsure
        );
    }
}
