#![allow(clippy::unwrap_used)]
//! Края из соседних кадров на роликах, где настоящий цвет за краем известен точно.
use super::{
    CameraPath, EdgePart, Filmed, HeldFrame, Hold, Steadied, SteadyBy, SteadyNeed, SteadyShelf,
    SteadyWish,
    edges::keep_ready,
    make_edges,
    rim::{Donor, MARGIN, RimPainter, Seen},
    steady_now,
    studying::measure,
    video_tests::{FRAMES, NOBODY, camera, film, filmed, moment},
};
use crate::{
    films::FilmStyle,
    render::{
        FrameRenderer, RenderPace,
        study::{StudyDirection, StudyFit, StudyReader},
    },
    test_support::{
        CANVAS, Pixels, assert_color, clip, gpu, media, range, read_pixels, seconds, segment,
        timeline,
    },
    time::MediaTime,
    timeline::{VisualContent, VisualStyle},
    tracking::motion::Motion,
};
use gpu::{Format, Texture};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

const ASPECT: f64 = 9.0 / 16.0;

/// Каждый `step`-й кадр ролика вместе с картинкой.
fn shots(source: PathBuf, step: usize) -> (RimPainter, Vec<(Seen, Texture)>) {
    let filmed = filmed(source);
    let record = measure(&gpu(), &filmed, &mut |_| true).unwrap();
    let mut reader = StudyReader::open(
        gpu(),
        filmed.source,
        None,
        StudyDirection::Later,
        MediaTime::ZERO,
        StudyFit::Longest(640),
    )
    .unwrap()
    .unwrap();
    let size = reader.size();
    let painter = RimPainter::new(gpu(), gpu::Size::new(size.width, size.height)).unwrap();
    let shots = (0..FRAMES).step_by(step).map(|frame| {
        let picture = reader.frame(moment(frame)).unwrap().unwrap().picture;
        let pose = record.poses[frame].clone();
        (painter.see(&picture, pose).unwrap(), picture)
    });
    let shots = shots.collect();
    (painter, shots)
}

/// Яркость красного канала по всей картинке. `None` — место пусто.
struct Grays {
    values: Vec<Option<f64>>,
    size: gpu::Size,
}

impl Grays {
    fn of(texture: &Texture) -> Self {
        let rows = gpu().read_texture(texture).unwrap();
        assert_eq!(gpu().complaints(), Vec::<String>::new());
        let values = match texture.format() {
            Format::Rgba16Float => {
                let pixels = rows.bytes.as_chunks::<8>().0.iter();
                let half = |pixel: &[u8; 8], at: usize| from_half([pixel[at], pixel[at + 1]]);
                pixels
                    .map(|pixel| (half(pixel, 6) > 0.5).then(|| half(pixel, 0) * 255.0))
                    .collect()
            }
            _ => {
                let pixels = rows.bytes.as_chunks::<4>().0.iter();
                pixels.map(|pixel| Some(f64::from(pixel[0]))).collect()
            }
        };
        Self {
            values,
            size: rows.size,
        }
    }

    /// Плавно между четырьмя пикселями: места кадров друг на друга не попадают точно.
    fn between(&self, part: [f64; 2]) -> Option<f64> {
        let size = [self.size.width, self.size.height].map(f64::from);
        let at = [0, 1].map(|axis| part[axis] * size[axis] - 0.5);
        let mut sum = 0.0;
        for corner in [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]] {
            let weigh = |axis: usize| 1.0 - (corner[axis] - at[axis].fract()).abs();
            let near = [0, 1].map(|axis| (at[axis].floor() + corner[axis] + 0.5) / size[axis]);
            sum += weigh(0) * weigh(1) * self.at(near)?;
        }
        Some(sum)
    }

    /// Точка задана долями сторон.
    fn at(&self, [x, y]: [f64; 2]) -> Option<f64> {
        let column = (x * f64::from(self.size.width)) as usize;
        let row = (y * f64::from(self.size.height)) as usize;
        self.values[row * self.size.width as usize + column]
    }
}

/// Число половинной точности. Мелочь меньше одной шестнадцатитысячной здесь не важна.
fn from_half(bytes: [u8; 2]) -> f64 {
    let bits = u16::from_le_bytes(bytes);
    let power = i32::from(bits >> 10 & 31) - 15;
    let value = if power == -15 {
        0.0
    } else {
        (1.0 + f64::from(bits & 1023) / 1024.0) * f64::from(power).exp2()
    };
    if bits >> 15 == 1 { -value } else { value }
}

/// Место кадра в ширинах от середины → доли сторон картинки.
fn share([x, y]: [f64; 2]) -> [f64; 2] {
    [x + 0.5, y / ASPECT + 0.5]
}

fn is_seen(point: [f64; 2]) -> bool {
    share(point).iter().all(|part| (0.01..0.99).contains(part))
}

#[test]
fn places_beyond_the_edge_are_taken_from_neighbours() {
    const STEP: usize = 5;
    let pan = 1.5;
    let (painter, shots) = shots(film("steady-pan.mkv", pan, NOBODY), STEP);
    let now = shots.len() / 2;
    let numbered = shots.iter().enumerate();
    let donors: Vec<Donor<'_>> = numbered
        .filter(|(number, _)| *number != now)
        .map(|(number, (seen, picture))| Donor {
            seen,
            picture,
            weight: (-(number.abs_diff(now) as f64)).exp(),
        })
        .collect();
    let rim = painter.paint(&shots[now].0, &donors).unwrap();
    // Камера едет вправо и к середине успела показать обе стороны.
    let aside = |by| {
        rim.reach
            .needed_zoom(&Motion::shift([by, 0.0]), 0.0, ASPECT)
    };
    println!(
        "края: сдвиг на 3% просит {:.3} и {:.3}",
        aside(0.03),
        aside(-0.03)
    );
    assert!(aside(0.03) < 1.03 && aside(-0.03) < 1.03);
    let rim = Grays::of(&rim.canvas);
    let pictures: Vec<Grays> = shots.iter().map(|(_, it)| Grays::of(it)).collect();
    let home = camera(now * STEP, pan).back().unwrap();
    let (mut checked, mut missed, mut errors, mut own) = (0, 0, Vec::new(), Vec::new());
    for row in 0..60 {
        for column in 0..100 {
            let whole = 1.0 + 2.0 * MARGIN;
            let part = [(column as f64 + 0.5) / 100.0, (row as f64 + 0.5) / 60.0];
            let place = [(part[0] - 0.5) * whole, (part[1] - 0.5) * whole * ASPECT];
            if is_seen(place) {
                continue;
            }
            let world = home.apply(place).unwrap();
            // Настоящий цвет — у первого же кадра, который это место снял.
            let mut truths = (0..shots.len()).filter_map(|donor| {
                let there = camera(donor * STEP, pan).apply(world)?;
                let seen = is_seen(there).then(|| pictures[donor].between(share(there)));
                seen.flatten()
            });
            let Some(truth) = truths.next() else { continue };
            if let Some(other) = truths.next_back() {
                own.push((other - truth).abs());
            }
            checked += 1;
            match rim.between(part) {
                Some(found) => errors.push((found - truth).abs()),
                None => missed += 1,
            }
        }
    }
    let mean = |errors: &[f64]| errors.iter().sum::<f64>() / errors.len() as f64;
    let (mean, own) = (mean(&errors), mean(&own));
    println!(
        "края: мест {checked}, пустых {missed}, ошибка {mean:.1}, у самих кадров {own:.1} из 255"
    );
    assert!(checked > 200, "{checked}");
    assert!(missed * 50 < checked, "{missed} из {checked}");
    assert!(mean < 8.0, "{mean}");
}

/// Клип с готовым путём, показанный новым сборщиком кадра.
fn alone(source: &Path, steadied: &Arc<Steadied>) -> Pixels {
    let content = VisualContent::Media(segment(source.to_owned(), 0.0));
    let mut only = clip(1, content, VisualStyle::default());
    only.steady = CameraPath::Ready(steadied.clone());
    let montage = timeline(vec![vec![only]]);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer.render(&montage, seconds(0.1), CANVAS).unwrap();
    assert!(frame.issues.is_empty(), "{:?}", frame.issues);
    read_pixels(&frame)
}

/// Готовые края видны вокруг сдвинутого кадра, а пропавший ролик с ними кадра не отнимает.
#[test]
fn edges_are_shown_around_the_frame_and_may_disappear() {
    let source = media(
        "rim-source.mkv",
        "-f lavfi -i color=blue:s=640x360:r=30:d=1 -c:v ffv1 -g 1 -pix_fmt yuv444p",
    );
    let film = media(
        "rim-film.mov",
        "-f lavfi -i color=red:s=896x504:r=30:d=1 -c:v libx265 \
         -x265-params log-level=none:keyint=1 -pix_fmt yuv420p10le -tag:v hvc1 \
         -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv",
    );
    let home = std::env::temp_dir().join(format!("fasticreator-rim-{}", std::process::id()));
    let shelf = SteadyShelf {
        folder: home.join("motion"),
        edges: home.join("edges"),
        limit: 1 << 30,
    };
    let filmed = Filmed {
        source: source.clone(),
        profile: None,
        span: range(0.0, 1.0),
    };
    // Предмет уходит вправо на десятую часть кадра, и кадр едет за ним по пять сотых туда и обратно.
    let frames: Vec<HeldFrame> = [0.0, 0.5]
        .map(|at| HeldFrame {
            from: seconds(at),
            place: [at * 0.2, 0.0],
        })
        .into();
    let need = SteadyNeed {
        by: SteadyBy::Object {
            aspect: ASPECT,
            frames: frames.into(),
        },
        wish: SteadyWish {
            hold: Hold::Tripod,
            most_zoom: 1.3,
        },
        fill: Some(filmed.clone()),
    };
    let never = AtomicBool::new(false);
    let ready = || {
        let needs = std::slice::from_ref(&need);
        let ready = steady_now(&gpu(), &shelf, needs, &never, &mut |_| {}).unwrap();
        ready[0].clone().unwrap()
    };
    assert!(ready().zoom() > 1.1, "краёв ещё нет");
    let part = EdgePart::covering(&filmed).remove(0);
    keep_ready(&shelf.edges, &part, &film, &[seconds(0.0), seconds(0.5)]);
    let steadied = ready();
    assert!((steadied.zoom() - 1.0).abs() < 1e-9, "{}", steadied.zoom());

    let picture = alone(&source, &steadied);
    assert_color(picture.at(0.5, 0.5), [0, 0, 255]);
    assert_color(picture.at(0.99, 0.5), [0, 0, 255]);
    assert_color(picture.at(0.02, 0.5), [255, 0, 0]);
    // Кеш очистили при открытом проекте: новому показу взять края негде.
    std::fs::remove_dir_all(&home).unwrap();
    let picture = alone(&source, &steadied);
    assert_color(picture.at(0.5, 0.5), [0, 0, 255]);
    assert_color(picture.at(0.02, 0.5), [0, 0, 0]);
}

/// Стабилизация по краям из соседних кадров: от файла до готовой картинки.
#[test]
#[ignore = "кодирует на видеокарте: только отдельным процессом"]
fn a_tripod_needs_less_zoom_when_edges_come_from_neighbours() {
    hold_with_edges("plain", film("steady-shake.mkv", 0.0, NOBODY));
}

/// То же с HDR: света ярче белого листа проходят через ролик с краями и не гаснут.
#[test]
#[ignore = "кодирует на видеокарте: только отдельным процессом"]
fn edges_of_a_bright_clip_are_as_bright_as_the_clip() {
    let plain = film("steady-shake.mkv", 0.0, NOBODY);
    let bright = media(
        "steady-shake-pq.mkv",
        &format!(
            "-i {} -vf setparams=range=tv:colorspace=bt2020nc:color_primaries=bt2020:\
color_trc=smpte2084 -c:v ffv1 -g 1 -pix_fmt yuv420p10le -colorspace bt2020nc \
             -color_primaries bt2020 -color_trc smpte2084 -color_range tv",
            plain.display()
        ),
    );
    let mut reader = StudyReader::open(
        gpu(),
        bright.clone(),
        None,
        StudyDirection::Later,
        MediaTime::ZERO,
        StudyFit::Longest(640),
    );
    let size = reader.as_ref().unwrap().as_ref().unwrap().size();
    let coded = reader.as_mut().unwrap().as_mut().unwrap();
    let (_, ladder) = coded.coded(MediaTime::ZERO, size).unwrap().unwrap();
    assert!(ladder.white > 1.0, "ролик и правда ярче белого листа");
    // До кодера ни один декодер закрывать нельзя.
    hold_with_edges("bright", bright);
    drop(reader);
}

/// Ставит на штатив ролик с известной дрожью. Достроенные края стоят так же, как сам кадр.
fn hold_with_edges(name: &str, source: PathBuf) {
    let filmed = filmed(source);
    let home =
        std::env::temp_dir().join(format!("fasticreator-edges-{name}-{}", std::process::id()));
    let shelf = SteadyShelf {
        folder: home.join("motion"),
        edges: home.join("edges"),
        limit: 1 << 30,
    };
    let need = |fill| SteadyNeed {
        by: SteadyBy::Camera(filmed.clone()),
        wish: SteadyWish {
            hold: Hold::Tripod,
            most_zoom: 1.3,
        },
        fill,
    };
    let never = AtomicBool::new(false);
    // Ролик короче куска, и кусок у него один.
    let part = EdgePart::covering(&filmed).remove(0);
    let mut shares = Vec::new();
    make_edges(
        &gpu(),
        &shelf.edges,
        &part,
        FilmStyle::default(),
        &never,
        &mut |share| shares.push(share),
    )
    .unwrap();
    assert!(shares.is_sorted() && shares.len() > FRAMES);
    let needs = [need(None), need(Some(filmed.clone()))];
    let ready = steady_now(&gpu(), &shelf, &needs, &never, &mut |_| {}).unwrap();
    let [plain, filled] = [0, 1].map(|number| ready[number].clone().unwrap());
    println!("приближение {:.3} → {:.3}", plain.zoom(), filled.zoom());
    assert!(filled.hold_zoom().is_none());
    assert!((filled.zoom() - 1.0) < 0.6 * (plain.zoom() - 1.0));

    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut shown = |steady: &Arc<Steadied>, frame: usize| {
        let content = VisualContent::Media(segment(filmed.source.clone(), 0.0));
        let mut only = clip(1, content, VisualStyle::default());
        only.steady = CameraPath::Ready(steady.clone());
        let montage = timeline(vec![vec![only]]);
        let frame = renderer.render(&montage, moment(frame), CANVAS).unwrap();
        assert!(frame.issues.is_empty(), "{:?}", frame.issues);
        read_pixels(&frame)
    };
    // Кадр стоит, и достроенные края стоят вместе с ним: сравниваем полоску у самого края экрана.
    let pictures: Vec<_> = [5, 18, 31, 47].map(|frame| shown(&filled, frame)).into();
    // Дрожь и перекос яркости в точках, которые `place` находит по доле пути.
    let restless = |place: &dyn Fn(f64) -> [[f64; 2]; 4]| {
        let (mut shake, mut shift, mut count) = (0.0, 0.0, 0.0);
        for [x, y] in (0..200).flat_map(|number| place((f64::from(number) + 0.5) / 200.0)) {
            let colors: Vec<f64> = pictures
                .iter()
                .map(|it| f64::from(it.at(x, y)[0]))
                .collect();
            for pair in colors.windows(2) {
                shake += (pair[0] - pair[1]).abs();
                shift += pair[0] - pair[1];
                count += 1.0;
            }
        }
        (shake / count, (shift / count).abs())
    };
    let (edge, shift) = restless(&|along| {
        [
            [along, 0.012],
            [along, 0.988],
            [0.008, along],
            [0.992, along],
        ]
    });
    // Середину экрана всегда закрывает сам кадр.
    let (middle, _) = restless(&|along| {
        let along = 0.3 + along * 0.4;
        [[along, 0.4], [along, 0.6], [0.4, along], [0.6, along]]
    });
    println!("дрожь: край {edge:.1}, середина {middle:.1}, яркость уходит на {shift:.1} из 255");
    assert!(
        edge < 4.0 * middle && shift < 3.0,
        "{edge} {middle} {shift}"
    );
    std::fs::remove_dir_all(home).unwrap();
}
