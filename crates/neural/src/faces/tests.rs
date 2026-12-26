//! Сеть на видеокарте против эталона и поиск лиц в настоящих кадрах.
use super::{FaceFinder, model::FaceModel};
use crate::{
    Neural, Urgency,
    picture::Grid,
    session::{Input, Session},
    weights::Weights,
};
use gpu::{Gpu, Validation};
use std::time::Duration;

/// Размер из `reference.py`.
const GRID: Grid = Grid {
    width: 96,
    height: 64,
};
const WAIT: Duration = Duration::from_secs(60);

/// Тот же кадр, что в `reference.py`.
fn waves() -> Vec<f32> {
    let mut points = Vec::with_capacity(GRID.places() as usize * 4);
    for place in 0..GRID.places() {
        let x = (f64::from(place % GRID.width) + 0.5) / f64::from(GRID.width);
        let y = (f64::from(place / GRID.width) + 0.5) / f64::from(GRID.height);
        let waves = [
            (9.0 * x + 5.0 * y).sin(),
            (7.0 * y - 3.0 * x).cos(),
            (11.0 * x * y + 1.0).sin(),
        ];
        points.extend(waves.map(|wave| (wave * 0.4 + 0.5) as f32));
        points.push(0.0);
    }
    points
}

#[test]
fn a_tiny_network_answers_like_the_reference() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let tiny = include_bytes!("../../models/faces/tiny.safetensors");
    let answers = Weights::read(include_bytes!("../../models/faces/answer.safetensors")).unwrap();
    let model = FaceModel::build(&gpu, &Weights::read(tiny).unwrap(), GRID).unwrap();
    let mut session = Session::new(&gpu, model.network.clone()).unwrap();
    let picture = waves();
    // Второй прогон не помнит первого.
    for _ in 0..2 {
        let mut computation = gpu.computation().unwrap();
        let inputs = [(model.picture, Input::Numbers(&picture))];
        session.run(&mut computation, &inputs).unwrap();
        let levels = model.answers.map(|answer| {
            let bytes = session.row_bytes(answer);
            computation.download(session.rows(answer), bytes).unwrap()
        });
        let submission = computation.submit().unwrap();
        for (number, level) in levels.iter().enumerate() {
            let given: &[f32] = bytemuck::cast_slice(level.read(&gpu, submission, WAIT).unwrap());
            let name = format!("level.{number}");
            let (_, expected) = answers.floats::<3>(&name).unwrap();
            assert_eq!(expected.len(), given.len());
            let power =
                |numbers: &mut dyn Iterator<Item = f32>| numbers.map(|x| x * x).sum::<f32>();
            let missed = power(&mut expected.iter().zip(given).map(|(a, b)| a - b));
            let accuracy = 10.0 * (power(&mut expected.iter().copied()) / missed).log10();
            println!("{name}: {accuracy:.1} дБ");
            assert!(accuracy > 60.0, "{name}: {accuracy:.1}");
        }
    }
}

/// Ровный кадр — это не лицо, а кадр другого размера не ломает рабочее место.
#[test]
fn an_empty_frame_has_no_faces() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let finder = FaceFinder::new(Neural::start(gpu.clone(), || {}).unwrap());
    for (width, height) in [(320, 180), (180, 320), (180, 320)] {
        let size = gpu::Size { width, height };
        let grey = [120, 130, 110, 255].repeat((width * height) as usize);
        let picture = uploaded(&gpu, size, &grey);
        let found = finder.find(Urgency::Interactive, &picture, 0.5);
        assert_eq!(found.wait(WAIT).unwrap().unwrap(), []);
    }
}

fn uploaded(gpu: &Gpu, size: gpu::Size, pixels: &[u8]) -> gpu::Texture {
    let row = size.width as usize * 4;
    gpu.upload_texture(gpu::Purpose::Source, size, gpu::Format::Rgba8, pixels, row)
        .unwrap()
}

/// Настоящие кадры `ppm` из папки `FASTICREATOR_FACES`: печатает лица в точках кадра и время.
#[test]
#[ignore = "нужны кадры"]
fn faces_of_a_folder_are_found() {
    let gpu = Gpu::headless(Validation::Off).unwrap();
    let finder = FaceFinder::new(Neural::start(gpu.clone(), || {}).unwrap());
    let files = std::fs::read_dir(std::env::var("FASTICREATOR_FACES").unwrap()).unwrap();
    let mut files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
    files.retain(|file| file.extension().is_some_and(|kind| kind == "ppm"));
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
        let points = lines.nth(1).unwrap().as_chunks::<3>().0.iter();
        let pixels: Vec<u8> = points.flat_map(|[r, g, b]| [*r, *g, *b, 255]).collect();
        let picture = uploaded(&gpu, size, &pixels);
        let begun = std::time::Instant::now();
        let found = finder.find(Urgency::Interactive, &picture, 0.4);
        let faces = found.wait(WAIT).unwrap().unwrap();
        let spent = begun.elapsed().as_secs_f64() * 1e3;
        println!("кадр {} {spent:.0} мс", file.file_name().unwrap().display());
        for face in faces {
            let [x, y] = face.corner;
            let [w, h] = face.size;
            let (across, down) = (size.width as f32, size.height as f32);
            let [x, y, w, h] = [x * across, y * down, w * across, h * down].map(f32::round);
            println!("лицо {x} {y} {w} {h} {:.2}", face.sure);
        }
    }
}
