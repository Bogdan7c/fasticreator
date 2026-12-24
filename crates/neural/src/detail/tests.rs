//! Сети на видеокарте против эталона.
use super::{
    Detailer, Levels,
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
    let folder = std::env::temp_dir().join(format!("fasticut-detail-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(super::FILES[0]), silent_network()).unwrap();
    let color = |x: u32, y: u32| {
        let place = y * size.width + x;
        [(place % 251) as u8, (place % 83) as u8, y as u8, 255]
    };
    let pixels: Vec<u8> = (0..size.height)
        .flat_map(|y| (0..size.width).flat_map(move |x| color(x, y)))
        .collect();
    let picture = uploaded(&gpu, size, &pixels);
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let detailer = Detailer::open(neural, size, Levels::PLAIN, folder.clone()).unwrap();
    let scale = detailer.scale();
    let expected: Vec<u8> = (0..size.height * scale)
        .flat_map(|y| (0..size.width * scale).flat_map(move |x| color(x / scale, y / scale)))
        .collect();
    // Второй раз сумма плиток начинается заново.
    for _ in 0..2 {
        let ticket = detailer.enlarge(Urgency::Interactive, &picture).unwrap();
        let detailed = ticket.wait(WAIT).unwrap().unwrap();
        gpu.wait(detailed.ready, WAIT).unwrap();
        let halves = gpu.read_texture(&detailed.picture).unwrap().bytes;
        let halves = halves.as_chunks::<2>().0.iter();
        let shown: Vec<u8> = halves
            .map(|half| (half::f16::from_le_bytes(*half).to_f32() * 255.0).round() as u8)
            .collect();
        assert!(shown == expected);
    }
    std::fs::remove_dir_all(folder).unwrap();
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

/// Настоящий кадр: `FASTICUT_DETAIL` — «папка_весов ширина высота». Меряет время и память.
#[test]
#[ignore = "нужны веса"]
fn a_real_network_enlarges_a_whole_frame() {
    let order = std::env::var("FASTICUT_DETAIL").unwrap();
    let parts: Vec<&str> = order.split(' ').collect();
    let [width, height] = [1, 2].map(|part| parts[part].parse::<u32>().unwrap());
    let gpu = Gpu::headless(Validation::Off).unwrap();
    gpu.set_profiling(true);
    let size = gpu::Size { width, height };
    let pixels: Vec<u8> = (0..width * height)
        .flat_map(|place| [(place % 251) as u8, (place % 83) as u8, 90, 255])
        .collect();
    let picture = uploaded(&gpu, size, &pixels);
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let detailer = Detailer::open(neural, size, Levels::PLAIN, parts[0].into()).unwrap();
    for _ in 0..2 {
        let _ = gpu.take_timings();
        let start = std::time::Instant::now();
        let ticket = detailer.enlarge(Urgency::Interactive, &picture).unwrap();
        let detailed = ticket.wait(WAIT).unwrap().unwrap();
        gpu.wait(detailed.ready, WAIT).unwrap();
        println!("кадр за {:?}", start.elapsed());
    }
    let mut sums = std::collections::BTreeMap::<String, f64>::new();
    for span in gpu.take_timings().iter().flat_map(|timing| &timing.spans) {
        let layer = span.label.rsplit('.').next().unwrap_or_default();
        *sums.entry(layer.to_owned()).or_default() += span.milliseconds;
    }
    for (label, spent) in sums {
        println!("  {label}: {spent:.1} мс");
    }
}

/// Кадры из папки: `FASTICUT_ENLARGE` — «папка_весов откуда куда». Читает и пишет `ppm`.
#[test]
#[ignore = "нужны веса и кадры"]
fn frames_of_a_folder_are_enlarged() {
    let order = std::env::var("FASTICUT_ENLARGE").unwrap();
    let parts: Vec<&str> = order.split(' ').collect();
    let gpu = Gpu::headless(Validation::Off).unwrap();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let mut detailer: Option<(gpu::Size, Detailer)> = None;
    std::fs::create_dir_all(parts[2]).unwrap();
    let files = std::fs::read_dir(parts[1]).unwrap();
    let mut files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
    files.sort();
    for file in files {
        let bytes = std::fs::read(&file).unwrap();
        // Заголовок: «P6», стороны и 255, потом сразу точки.
        let mut lines = bytes.splitn(4, |byte| *byte == b'\n');
        let mut line = || lines.next().unwrap();
        assert_eq!(line(), b"P6");
        let sides = String::from_utf8(line().to_vec()).unwrap();
        let sides: Vec<u32> = sides.split(' ').map(|side| side.parse().unwrap()).collect();
        assert_eq!(line(), b"255");
        let size = gpu::Size {
            width: sides[0],
            height: sides[1],
        };
        let points = line().as_chunks::<3>().0.iter();
        let pixels: Vec<u8> = points.flat_map(|[r, g, b]| [*r, *g, *b, 255]).collect();
        let picture = uploaded(&gpu, size, &pixels);
        if detailer.as_ref().is_none_or(|(known, _)| *known != size) {
            let made = Detailer::open(neural.clone(), size, Levels::PLAIN, parts[0].into());
            detailer = Some((size, made.unwrap()));
        }
        let (_, detailer) = detailer.as_ref().unwrap();
        let ticket = detailer.enlarge(Urgency::Interactive, &picture).unwrap();
        let detailed = ticket.wait(WAIT).unwrap().unwrap();
        gpu.wait(detailed.ready, WAIT).unwrap();
        let halves = gpu.read_texture(&detailed.picture).unwrap().bytes;
        let points = halves.as_chunks::<8>().0.iter();
        let large = detailed.picture.size();
        let mut answer = format!("P6\n{} {}\n255\n", large.width, large.height).into_bytes();
        answer.extend(points.flat_map(|point| {
            [0, 2, 4].map(|at| {
                let level = half::f16::from_le_bytes([point[at], point[at + 1]]).to_f32();
                (level.clamp(0.0, 1.0) * 255.0).round() as u8
            })
        }));
        std::fs::write(
            format!("{}/{}", parts[2], file.file_name().unwrap().display()),
            answer,
        )
        .unwrap();
    }
}
