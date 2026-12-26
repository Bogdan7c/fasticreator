//! Сети на видеокарте против эталона.
use super::{
    DetailNetwork, Detailer, Levels, Order,
    model::{DetailModel, Layout},
};
use crate::{
    Neural, Urgency,
    picture::Grid,
    session::{Input, Session},
    weights::Weights,
};
use gpu::{Gpu, Validation};
use std::time::Duration;

static COMPACT: &[u8] = include_bytes!("../../models/detail/tiny_compact.safetensors");
static ANSWER: &[u8] = include_bytes!("../../models/detail/answer.safetensors");
/// Размер из `reference.py`. На четыре и на восемь не делится: края плиток тоже проверяются.
const GRID: Grid = Grid {
    width: 38,
    height: 26,
};
const WAIT: Duration = Duration::from_secs(60);

/// Тот же кадр, что в `reference.py`.
fn waves() -> Vec<f32> {
    let mut points = Vec::with_capacity(GRID.places() as usize * 4);
    for row in 0..GRID.height {
        for column in 0..GRID.width {
            let x = (f64::from(column) + 0.5) / f64::from(GRID.width);
            let y = (f64::from(row) + 0.5) / f64::from(GRID.height);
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

/// Ответ сети обычной картинкой: по три цвета на точку.
fn unpacked(model: &DetailModel, numbers: &[f32]) -> Vec<f32> {
    if model.layout == Layout::Large {
        let points = numbers.as_chunks::<4>().0.iter();
        return points
            .flat_map(|point| [point[0], point[1], point[2]])
            .collect();
    }
    let scale = model.scale as usize;
    let (width, height) = (GRID.width as usize, GRID.height as usize);
    let channels = numbers.len() / (width * height);
    let mut points = Vec::new();
    for (row, column) in
        (0..height * scale).flat_map(|row| (0..width * scale).map(move |x| (row, x)))
    {
        let place = row / scale * width + column / scale;
        let part = row % scale * scale + column % scale;
        points.extend((0..3).map(|color| numbers[place * channels + color * scale * scale + part]));
    }
    points
}

fn accuracy(tiny: &[u8], name: &str, scale: u32) -> f32 {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let model = DetailModel::build(&gpu, &Weights::read(tiny).unwrap(), GRID).unwrap();
    assert_eq!(model.scale, scale);
    let mut session = Session::new(&gpu, model.network.clone()).unwrap();
    let picture = waves();
    let mut computation = gpu.computation().unwrap();
    let inputs = [(model.picture, Input::Numbers(&picture))];
    session.run(&mut computation, &inputs).unwrap();
    let bytes = session.row_bytes(model.answer);
    let order = computation
        .download(session.rows(model.answer), bytes)
        .unwrap();
    let submission = computation.submit().unwrap();
    let bytes = order.read(&gpu, submission, WAIT).unwrap();
    let given = unpacked(&model, bytemuck::cast_slice(bytes));
    let (_, expected) = Weights::read(ANSWER).unwrap().floats::<1>(name).unwrap();
    assert_eq!(expected.len(), given.len());
    let power = |numbers: &mut dyn Iterator<Item = f32>| numbers.map(|x| x * x).sum::<f32>();
    let missed = power(&mut expected.iter().zip(&given).map(|(a, b)| a - b));
    let accuracy = 10.0 * (power(&mut expected.iter().copied()) / missed).log10();
    println!("{name}: {accuracy:.1} дБ");
    accuracy
}

#[test]
fn tiny_networks_answer_like_the_reference() {
    let plksr = include_bytes!("../../models/detail/tiny_plksr.safetensors");
    let gather = include_bytes!("../../models/detail/tiny_plksr_gather.safetensors");
    let accuracies = [
        accuracy(COMPACT, "compact", 2),
        accuracy(plksr, "plksr", 1),
        accuracy(gather, "plksr_gather", 4),
    ];
    assert!(
        accuracies.iter().all(|share| *share > 60.0),
        "{accuracies:?}"
    );
}

/// Сеть, которая ничего не меняет, обязана вернуть кадр, где каждая точка стала квадратом: так видно, что плитки
/// режутся и складываются верно и шва между ними нет.
#[test]
fn tiles_come_back_as_the_same_frame() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let size = gpu::Size {
        width: 410,
        height: 50,
    };
    assert!(super::tiles::Tiles::over(size).corners.len() > 1);
    let color = |x: u32, y: u32| {
        let place = y * size.width + x;
        [(place % 251) as u8, (place % 83) as u8, y as u8, 255]
    };
    let picture = uploaded(&gpu, size, &painted(size, color));
    let silent: &'static [u8] = silent_network().leak();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    // Вдвое — как у самой сети; тот же размер — ответ сети уменьшается обратно.
    for scale in [2, 1] {
        let target = gpu::Size {
            width: size.width * scale,
            height: size.height * scale,
        };
        let order = Order {
            network: DetailNetwork::Given(silent),
            size,
            target,
            levels: Levels::PLAIN,
        };
        let detailer = Detailer::open(neural.clone(), order).unwrap();
        // Второй раз сумма плиток начинается заново.
        for _ in 0..2 {
            let shown = enlarged(&gpu, &detailer, &picture);
            let expected = painted(target, |x, y| color(x / scale, y / scale));
            let furthest = shown
                .iter()
                .zip(&expected)
                .map(|(a, b)| a.abs_diff(*b))
                .max();
            // При уменьшении каждая точка чуть прихватывает соседей, а узор тут острый: сверяется только средний цвет.
            let is_same = if scale == 2 {
                furthest <= Some(1)
            } else {
                likeness(&shown, &expected) > 20.0
            };
            assert!(is_same, "{scale}: {furthest:?}");
        }
    }
}

/// Сеть, которая уводит цвет, получает его обратно от исходника.
#[test]
fn the_color_of_the_source_stays() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let size = gpu::Size {
        width: 200,
        height: 120,
    };
    let flat = painted(size, |x, _| {
        [40 + (x / 4) as u8, 120, 200 - (x / 4) as u8, 255]
    });
    let picture = uploaded(&gpu, size, &flat);
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let order = Order {
        network: DetailNetwork::Given(COMPACT),
        size,
        target: size,
        levels: Levels::PLAIN,
    };
    // Веса случайные: без сверки цвет ушёл бы куда угодно.
    let shown = enlarged(&gpu, &Detailer::open(neural, order).unwrap(), &picture);
    let alike = likeness(&shown, &flat);
    println!("цвет: {alike:.1} дБ");
    assert!(alike > 35.0, "{alike}");
}

fn painted(size: gpu::Size, color: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let places = (0..size.height).flat_map(|y| (0..size.width).map(move |x| (x, y)));
    places.flat_map(|(x, y)| color(x, y)).collect()
}

fn likeness(one: &[u8], other: &[u8]) -> f64 {
    let pairs = one.iter().zip(other);
    let missed: f64 = pairs
        .map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2))
        .sum();
    10.0 * (255.0f64.powi(2) * one.len() as f64 / missed.max(1.0)).log10()
}

/// Точки готового кадра байтами.
fn enlarged(gpu: &Gpu, detailer: &Detailer, picture: &gpu::Texture) -> Vec<u8> {
    let ticket = detailer.enlarge(Urgency::Interactive, picture).unwrap();
    let detailed = ticket.wait(WAIT).unwrap().unwrap();
    gpu.wait(detailed.ready, WAIT).unwrap();
    let halves = gpu.read_texture(&detailed.picture).unwrap().bytes;
    let halves = halves.as_chunks::<2>().0.iter();
    let level = |half: &[u8; 2]| half::f16::from_le_bytes(*half).to_f32().clamp(0.0, 1.0);
    halves
        .map(|half| (level(half) * 255.0).round() as u8)
        .collect()
}

/// Имя сети из переменной среды: проверки на настоящих весах.
fn named(name: &str) -> DetailNetwork {
    match name {
        "small" => DetailNetwork::Small,
        "fast" => DetailNetwork::Fast,
        "best" => DetailNetwork::Best,
        other => panic!("сети {other} нет"),
    }
}

/// Крошечная сеть, у которой последний слой молчит.
fn silent_network() -> Vec<u8> {
    let file = safetensors::SafeTensors::deserialize(COMPACT).unwrap();
    let arrays: Vec<_> = file
        .tensors()
        .into_iter()
        .map(|(name, view)| {
            let mut bytes = view.data().to_vec();
            if name.starts_with("body.6") {
                bytes.fill(0);
            }
            (name, view.dtype(), view.shape().to_vec(), bytes)
        })
        .collect();
    let views = arrays.iter().map(|(name, dtype, shape, bytes)| {
        let view = safetensors::tensor::TensorView::new(*dtype, shape.clone(), bytes).unwrap();
        (name.as_str(), view)
    });
    safetensors::serialize(views, None).unwrap()
}

fn uploaded(gpu: &Gpu, size: gpu::Size, pixels: &[u8]) -> gpu::Texture {
    let row = size.width as usize * 4;
    gpu.upload_texture(gpu::Purpose::Source, size, gpu::Format::Rgba8, pixels, row)
        .unwrap()
}

/// Настоящие веса: `FASTICREATOR_DETAIL` — «сеть ширина высота во_сколько_раз». Меряет время.
#[test]
#[ignore = "долго"]
fn a_real_network_enlarges_a_whole_frame() {
    let order = std::env::var("FASTICREATOR_DETAIL").unwrap();
    let (name, sides) = order.split_once(' ').unwrap();
    let sides: Vec<u32> = sides.split(' ').map(|side| side.parse().unwrap()).collect();
    let gpu = Gpu::headless(Validation::Off).unwrap();
    let size = gpu::Size {
        width: sides[0],
        height: sides[1],
    };
    let target = gpu::Size {
        width: sides[0] * sides[2],
        height: sides[1] * sides[2],
    };
    let picture = uploaded(
        &gpu,
        size,
        &painted(size, |x, y| [x as u8, y as u8, 90, 255]),
    );
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let order = Order {
        network: named(name),
        size,
        target,
        levels: Levels::PLAIN,
    };
    let detailer = Detailer::open(neural, order).unwrap();
    for _ in 0..2 {
        let start = std::time::Instant::now();
        let ticket = detailer.enlarge(Urgency::Interactive, &picture).unwrap();
        gpu.wait(ticket.wait(WAIT).unwrap().unwrap().ready, WAIT)
            .unwrap();
        println!("кадр за {:?}", start.elapsed());
    }
}

/// Кадры из папки: `FASTICREATOR_ENLARGE` — «сеть во_сколько_раз откуда куда». Читает и пишет `ppm`.
#[test]
#[ignore = "нужны кадры"]
fn frames_of_a_folder_are_enlarged() {
    let order = std::env::var("FASTICREATOR_ENLARGE").unwrap();
    let parts: Vec<&str> = order.split(' ').collect();
    let scale: u32 = parts[1].parse().unwrap();
    let gpu = Gpu::headless(Validation::Off).unwrap();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let mut detailer = None;
    std::fs::create_dir_all(parts[3]).unwrap();
    let files = std::fs::read_dir(parts[2]).unwrap();
    let mut files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
    files.sort();
    for file in files {
        let bytes = std::fs::read(&file).unwrap();
        // Заголовок: «P6», стороны и 255, потом сразу точки.
        let mut lines = bytes.splitn(4, |byte| *byte == b'\n');
        let sides = String::from_utf8(lines.nth(1).unwrap().to_vec()).unwrap();
        let (width, height) = sides.split_once(' ').unwrap();
        let size = gpu::Size {
            width: width.parse().unwrap(),
            height: height.parse().unwrap(),
        };
        let target = gpu::Size {
            width: size.width * scale,
            height: size.height * scale,
        };
        let points = lines.nth(1).unwrap().as_chunks::<3>().0.iter();
        let pixels: Vec<u8> = points.flat_map(|[r, g, b]| [*r, *g, *b, 255]).collect();
        let detailer = detailer.get_or_insert_with(|| {
            let order = Order {
                network: named(parts[0]),
                size,
                target,
                levels: Levels::PLAIN,
            };
            Detailer::open(neural.clone(), order).unwrap()
        });
        let shown = enlarged(&gpu, detailer, &uploaded(&gpu, size, &pixels));
        let mut answer = format!("P6\n{} {}\n255\n", target.width, target.height).into_bytes();
        answer.extend(
            shown
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|point| [point[0], point[1], point[2]]),
        );
        let name = file.file_name().unwrap();
        std::fs::write(std::path::Path::new(parts[3]).join(name), answer).unwrap();
    }
}
