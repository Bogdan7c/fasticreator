//! Сеть на видеокарте против эталона и настоящая сеть на движущейся картинке.
use super::{Drawn, Inbetweener, model::BetweenModel};
use crate::{
    engine::{Neural, Urgency},
    network::TensorId,
    picture::Grid,
    session::{Input, Session},
    weights::Weights,
};
use gpu::{Format, Gpu, Purpose, Size, Validation};
use std::time::{Duration, Instant};

static TINY: &[u8] = include_bytes!("../../models/between/tiny.safetensors");
static ANSWER: &[u8] = include_bytes!("../../models/between/answer.safetensors");
/// Размер и момент из `reference.py`.
const GRID: Grid = Grid {
    width: 128,
    height: 64,
};
const MOMENT: f32 = 0.3;
const WAIT: Duration = Duration::from_secs(60);
/// Сеть смотрит на кадр как есть.
const LONGEST: u32 = 1920;

fn device() -> Gpu {
    Gpu::headless(Validation::Strict).unwrap()
}

/// Тот же кадр, что в `reference.py`: `shift` — на сколько точек он уехал вправо.
fn waves(shift: f64) -> Vec<f32> {
    let mut points = Vec::with_capacity(GRID.places() as usize * 4);
    for row in 0..GRID.height {
        for column in 0..GRID.width {
            let x = (f64::from(column) + 0.5 - shift) / f64::from(GRID.width);
            let y = (f64::from(row) + 0.5 + shift / 2.0) / f64::from(GRID.height);
            let waves = [
                (9.0 * x + 5.0 * y).sin(),
                (7.0 * y - 3.0 * x).cos(),
                (11.0 * x * y + 1.0).sin(),
            ];
            points.extend(waves.map(|wave| (wave * 0.4 + 0.5) as f32));
            points.push(0.0);
        }
    }
    points
}

fn known(name: &str) -> Vec<f32> {
    let weights = Weights::read(ANSWER).unwrap();
    weights.floats::<1>(name).unwrap().1
}

/// Насколько ошибка тише ответа, в децибелах.
fn accuracy(expected: &[f32], given: &[f32]) -> f32 {
    assert_eq!(expected.len(), given.len());
    let power = |numbers: &mut dyn Iterator<Item = f32>| numbers.map(|x| x * x).sum::<f32>();
    let missed = power(&mut expected.iter().zip(given).map(|(a, b)| a - b));
    10.0 * (power(&mut expected.iter().copied()) / missed).log10()
}

#[test]
fn a_tiny_network_answers_like_the_reference() {
    let gpu = device();
    let model = BetweenModel::build(&gpu, TINY, GRID).unwrap();
    let mut session = Session::new(&gpu, model.network.clone()).unwrap();
    let pictures = [waves(0.0), waves(3.0)];
    let moment = [MOMENT; 4];
    let inputs: [(TensorId, _); 3] = [
        (model.pictures[0], Input::Numbers(&pictures[0])),
        (model.pictures[1], Input::Numbers(&pictures[1])),
        (model.moment, Input::Numbers(&moment)),
    ];
    let mut computation = gpu.computation().unwrap();
    session.run(&mut computation, &inputs).unwrap();
    let orders = [model.flow, model.trust].map(|answer| {
        let bytes = session.row_bytes(answer);
        computation.download(session.rows(answer), bytes).unwrap()
    });
    let submission = computation.submit().unwrap();
    let [flow, trust] = orders.map(|order| {
        let bytes = order.read(&gpu, submission, WAIT).unwrap();
        bytemuck::cast_slice::<u8, f32>(bytes).to_vec()
    });
    let trust: Vec<f32> = trust
        .as_chunks::<8>()
        .0
        .iter()
        .map(|numbers| 1.0 / (1.0 + (-numbers[4]).exp()))
        .collect();
    let accuracies = [
        accuracy(&known("flow"), &flow),
        accuracy(&known("share"), &trust),
    ];
    println!("сдвиг и доверие: {accuracies:.1?} дБ");
    assert!(
        accuracies.iter().all(|share| *share > 60.0),
        "{accuracies:?}"
    );
}

/// Пёстрый квадрат на пёстром фоне; `left` — где его левый край.
fn scene(size: Size, left: f32) -> Vec<u8> {
    let mut pixels = Vec::new();
    let spot = |x: f32, y: f32| ((x * 0.35).sin() * (y * 0.3).cos() * 45.0) as i32;
    for y in 0..size.height {
        for x in 0..size.width {
            let (x, y) = (x as f32, y as f32);
            let is_inside = (left..left + 56.0).contains(&x) && (36.0..92.0).contains(&y);
            let color = if is_inside {
                let grain = spot((x - left) * 1.7, y * 1.3);
                [210 + grain, 90 + grain, 60]
            } else {
                let grain = spot(x * 0.6, y * 0.7) / 2;
                [70 + grain, 110 + grain, 130 + grain]
            };
            pixels.extend(color.map(|level| level.clamp(0, 255) as u8));
            pixels.push(255);
        }
    }
    pixels
}

fn uploaded(gpu: &Gpu, size: Size, pixels: &[u8]) -> gpu::Texture {
    let row = size.width as usize * 4;
    gpu.upload_texture(Purpose::Source, size, Format::Rgba8, pixels, row)
        .unwrap()
}

/// Точки нарисованного кадра байтами.
fn shown(gpu: &Gpu, drawn: &Drawn) -> Vec<u8> {
    gpu.wait(drawn.ready, WAIT).unwrap();
    let halves = gpu.read_texture(&drawn.picture).unwrap().bytes;
    let halves = halves.as_chunks::<2>().0.iter();
    let level = |half: &[u8; 2]| half::f16::from_le_bytes(*half).to_f32().clamp(0.0, 1.0);
    halves
        .map(|half| (level(half) * 255.0).round() as u8)
        .collect()
}

/// Насколько кадр похож на настоящий, в децибелах.
fn likeness(expected: &[u8], given: &[u8]) -> f64 {
    assert_eq!(expected.len(), given.len());
    let missed = expected.iter().zip(given);
    let missed: f64 = missed
        .map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2))
        .sum();
    10.0 * (255.0f64.powi(2) * expected.len() as f64 / missed.max(1.0)).log10()
}

fn mixed(first: &[u8], second: &[u8], moment: f32) -> Vec<u8> {
    let pairs = first.iter().zip(second);
    pairs
        .map(|(a, b)| (f32::from(*a) * (1.0 - moment) + f32::from(*b) * moment) as u8)
        .collect()
}

/// Настоящая сеть: предмет едет, а не растворяется в одном месте и проявляется в другом.
#[test]
fn a_moving_thing_is_drawn_on_its_way() {
    let gpu = device();
    let size = Size {
        width: 250,
        height: 130,
    };
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let between = Inbetweener::open(neural, size, LONGEST).unwrap();
    let (from, way) = (40.0, 24.0);
    let ends = [scene(size, from), scene(size, from + way)];
    let [first, second] = [&ends[0], &ends[1]].map(|pixels| uploaded(&gpu, size, pixels));
    for moment in [0.25, 0.5, 0.75] {
        let ticket = between
            .draw(Urgency::Interactive, [&first, &second], moment)
            .unwrap();
        let drawn = ticket.wait(WAIT).unwrap().unwrap();
        let truth = scene(size, from + way * moment);
        let own = likeness(&truth, &shown(&gpu, &drawn));
        let plain = likeness(&truth, &mixed(&ends[0], &ends[1], moment));
        println!("момент {moment}: сеть {own:.1} дБ, смешение {plain:.1} дБ");
        // Резкая граница квадрата между точками у сети чуть мягче настоящей, поэтому запас небольшой.
        assert!(own > plain + 3.0, "сеть {own:.1}, смешение {plain:.1}");
    }
    // Стоящая картинка остаётся собой.
    let ticket = between
        .draw(Urgency::Interactive, [&first, &first], 0.5)
        .unwrap();
    let drawn = ticket.wait(WAIT).unwrap().unwrap();
    let still = likeness(&ends[0], &shown(&gpu, &drawn));
    println!("неподвижный кадр: {still:.1} дБ");
    assert!(still > 38.0, "{still:.1}");
}

/// Где в кадре стоит квадрат: место, на котором его узор совпадает с нарисованным лучше всего.
fn found(size: Size, picture: &[u8], places: std::ops::Range<f32>) -> f32 {
    const STEP: f32 = 0.125;
    let count = ((places.end - places.start) / STEP) as u32;
    let missed = |left: f32| -> f64 {
        let truth = scene(size, left);
        // Края квадрата пропускаются: резкая граница между точками у сети мягче.
        let columns = left as u32 + 6..left as u32 + 50;
        let places = (42..86).flat_map(|y| columns.clone().map(move |x| (y * size.width + x) * 4));
        let missed = places.map(|at| {
            let at = at as usize;
            (f64::from(truth[at]) - f64::from(picture[at])).powi(2)
        });
        missed.sum()
    };
    let tries = (0..=count).map(|number| places.start + number as f32 * STEP);
    tries
        .min_by(|a, b| missed(*a).total_cmp(&missed(*b)))
        .unwrap()
}

/// Предмет едет ровно: рядом с настоящим кадром он не встаёт на место раньше времени. Иначе замедление дёргается
/// на каждом настоящем кадре.
#[test]
fn a_thing_does_not_rush_to_the_nearest_real_frame() {
    let gpu = device();
    let size = Size {
        width: 250,
        height: 130,
    };
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let between = Inbetweener::open(neural, size, LONGEST).unwrap();
    let (from, way) = (40.0, 24.0);
    let ends = [from, from + way].map(|left| uploaded(&gpu, size, &scene(size, left)));
    for moment in [0.08, 0.16, 0.41, 0.66, 0.92] {
        let ticket = between
            .draw(Urgency::Interactive, [&ends[0], &ends[1]], moment)
            .unwrap();
        let drawn = ticket.wait(WAIT).unwrap().unwrap();
        let left = found(size, &shown(&gpu, &drawn), from - 2.0..from + way + 2.0);
        let passed = (left - from) / way;
        println!("момент {moment}: пройдено {passed:.3}");
        assert!((passed - moment).abs() < 0.04, "{moment}: {passed:.3}");
    }
}

#[test]
fn frames_of_another_size_are_refused() {
    let gpu = device();
    let size = Size {
        width: 64,
        height: 64,
    };
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let between = Inbetweener::open(neural, size, LONGEST).unwrap();
    let own = uploaded(&gpu, size, &scene(size, 4.0));
    let other = Size { width: 32, ..size };
    let other = uploaded(&gpu, other, &scene(other, 4.0));
    assert!(
        between
            .draw(Urgency::Interactive, [&own, &other], 0.5)
            .is_err()
    );
}

/// Настоящее видео: `FASTICREATOR_BETWEEN` — «файл.rgba ширина высота шаг»: кадры подряд, четыре байта на точку. Из
/// каждых `шаг` кадров остаётся один, остальные рисует сеть, и их сравнивают с настоящими. Рядом ложится
/// `файл.rgba.drawn` с нарисованными и настоящими кадрами попарно.
#[test]
#[ignore = "нужно видео"]
fn missing_frames_of_a_real_video_come_back() {
    let order = std::env::var("FASTICREATOR_BETWEEN").unwrap();
    let parts: Vec<&str> = order.split(' ').collect();
    let [width, height, step] = [1, 2, 3].map(|part| parts[part].parse::<u32>().unwrap());
    let size = Size { width, height };
    let file = std::fs::read(parts[0]).unwrap();
    let frames: Vec<&[u8]> = file.chunks_exact((width * height * 4) as usize).collect();
    let gpu = Gpu::headless(Validation::Off).unwrap();
    // Самые долгие слои печатаются вместе с ответом.
    gpu.set_profiling(true);
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let start = Instant::now();
    let between = Inbetweener::open(neural, size, LONGEST).unwrap();
    println!("сборка {:?}", start.elapsed());
    let (mut own, mut plain, mut counted, mut spent) = (0.0, 0.0, 0, Duration::ZERO);
    let mut kept = Vec::new();
    let mut at_moments = vec![0.0; step as usize];
    for pair in (0..frames.len() - step as usize).step_by(step as usize) {
        let ends = [frames[pair], frames[pair + step as usize]];
        let [first, second] = ends.map(|pixels| uploaded(&gpu, size, pixels));
        for inner in 1..step {
            let moment = inner as f32 / step as f32;
            let start = Instant::now();
            let ticket = between
                .draw(Urgency::Interactive, [&first, &second], moment)
                .unwrap();
            let drawn = ticket.wait(WAIT).unwrap().unwrap();
            gpu.wait(drawn.ready, WAIT).unwrap();
            spent += start.elapsed();
            let truth = frames[pair + inner as usize];
            let picture = shown(&gpu, &drawn);
            let alike = likeness(truth, &picture);
            at_moments[inner as usize] += alike;
            own += alike;
            plain += likeness(truth, &mixed(ends[0], ends[1], moment));
            counted += 1;
            if counted <= 12 {
                kept.extend_from_slice(&picture);
                kept.extend_from_slice(truth);
            }
        }
    }
    let timings = gpu.take_timings();
    let mut sums = std::collections::BTreeMap::<String, f64>::new();
    for span in timings.iter().flat_map(|timing| &timing.spans) {
        *sums.entry(span.label.clone()).or_default() += span.milliseconds;
    }
    let mut sums: Vec<_> = sums.into_iter().collect();
    sums.sort_by(|a, b| b.1.total_cmp(&a.1));
    let whole: f64 = sums.iter().map(|(_, spent)| spent).sum();
    println!(
        "видеокарта занята {:.1} мс на кадр",
        whole / f64::from(counted)
    );
    for (label, spent) in sums.iter().take(12) {
        println!("  {label}: {:.1} мс на кадр", spent / f64::from(counted));
    }
    let count = f64::from(counted);
    // Рядом с настоящими кадрами ошибка видна как рывок, поэтому моменты считаются и порознь.
    for (inner, sum) in at_moments.iter().enumerate().skip(1) {
        let pairs = count / f64::from(step - 1);
        println!("  момент {inner}/{step}: {:.2} дБ", sum / pairs);
    }
    println!(
        "{counted} кадров: сеть {:.2} дБ, смешение {:.2} дБ, {:?} на кадр",
        own / count,
        plain / count,
        spent / counted
    );
    std::fs::write(format!("{}.drawn", parts[0]), kept).unwrap();
}
