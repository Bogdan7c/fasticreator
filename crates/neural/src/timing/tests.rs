//! Сеть на видеокарте против исходной программы и слова настоящей записи.
use super::{
    Found, ROWS, Timekeeper,
    model::{COLUMNS, TimingModel},
    run::Listener,
};
use crate::shelf::Model;
use gpu::{Gpu, Validation};
use safetensors::SafeTensors;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(60);
pub(crate) static REFERENCE: &[u8] = include_bytes!("../../models/timing/reference.safetensors");
pub(crate) static LETTERS: &[u8] = include_bytes!("../../models/timing/letters.json");
/// В эталоне лежит каждый такой ряд.
const EVERY: usize = 10;

/// Тот же звук, что в `reference.py`: два тона с паузами.
fn sound() -> Vec<f32> {
    use std::f64::consts::TAU;
    (0..480_000)
        .map(|sample| {
            let time = f64::from(sample) / 16_000.0;
            let low = (TAU * (200.0 + 30.0 * time) * time).sin();
            let high = 0.3 * (TAU * 1700.0 * time).sin();
            if time % 3.0 < 2.0 {
                (low + high) as f32
            } else {
                0.0
            }
        })
        .collect()
}

#[test]
fn a_tiny_model_answers_like_the_original_program() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let model = Arc::new(TimingModel::build(&gpu, [REFERENCE, LETTERS]).unwrap());
    let mut listener = Listener::new(&gpu, model).unwrap();
    let sound = sound();
    let file = SafeTensors::deserialize(REFERENCE).unwrap();
    let expected = file.tensor("test.scores").unwrap();
    let letters = expected.shape()[1];
    let wanted: Vec<u32> = (0..letters as u32).collect();
    let mut answers = (0..).map(|portion| {
        let mut computation = gpu.computation().unwrap();
        let scores = listener
            .listen(&mut computation, portion, &sound, &wanted)
            .unwrap();
        let submission = computation.submit().unwrap();
        scores.map(|scores| (scores, submission))
    });
    let (scores, submission) = answers.find_map(|answer| answer).unwrap();
    let given: &[f32] = bytemuck::cast_slice(scores.read(&gpu, submission, WAIT).unwrap());
    assert_eq!(given.len(), (ROWS * COLUMNS) as usize);
    let expected: Vec<f32> = expected
        .data()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|half| half::f16::from_le_bytes(*half).to_f32())
        .collect();
    let mut worst = 0f32;
    for (number, expected) in expected.chunks_exact(letters).enumerate() {
        let start = number * EVERY * COLUMNS as usize;
        let row = &given[start..start + COLUMNS as usize];
        for (expected, given) in expected.iter().zip(row) {
            worst = worst.max((expected - given).abs());
        }
        let best = expected.iter().copied().fold(f32::MIN, f32::max);
        assert!((row[COLUMNS as usize - 1] - best).abs() < 0.05);
        // Почти равные буквы половинная точность эталона могла поменять местами.
        let letter = row[COLUMNS as usize - 2] as usize;
        assert!(
            (expected[letter] - best).abs() < 0.05,
            "ряд {number}: {letter}"
        );
    }
    println!("самое большое расхождение {worst}");
    assert!(worst < 0.05, "{worst}");
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

fn find(gpu: &Gpu, keeper: &mut Timekeeper, sound: &[f32], texts: &[&str]) -> Found {
    keeper.start(sound, texts.iter().copied());
    while let Some(submission) = keeper.step(gpu).unwrap() {
        gpu.wait(submission, WAIT).unwrap();
    }
    let found = keeper.finish(gpu).unwrap().unwrap();
    assert!(!keeper.is_busy());
    found
}

#[test]
fn every_word_gets_a_place_in_order() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let model = Arc::new(TimingModel::build(&gpu, [REFERENCE, LETTERS]).unwrap());
    let mut keeper = Timekeeper::new(&gpu, model).unwrap();
    let sound = &sound()[..16_000 * 7];
    let texts = ["Раз, два — 3!", "", "four"];
    let phrases = find(&gpu, &mut keeper, sound, &texts).phrases;
    let written: Vec<Vec<&str>> = phrases
        .iter()
        .zip(texts)
        .map(|(words, text)| words.iter().map(|word| &text[word.text.clone()]).collect())
        .collect();
    assert_eq!(written, [vec!["Раз,", "два —", "3!"], vec![], vec!["four"]]);
    let mut last = 0.0;
    for word in phrases.iter().flatten() {
        assert!(word.seconds.start >= last && word.seconds.end > word.seconds.start);
        last = word.seconds.end;
    }
    assert!(last <= 7.2, "{last}");
    // Текст, который в этот звук не влезет, остаётся без слов, а не ломает работу.
    let long = "длинно ".repeat(40);
    let found = find(&gpu, &mut keeper, &sound[..8000], &[&long]);
    assert_eq!(found.phrases, [vec![]]);
    assert_eq!(found.hums, []);
}

/// Слова настоящей записи: `FASTICREATOR_TIMING_MODEL` — папка модели, `FASTICREATOR_TIMING_SOUND` —
/// папка, где рядом лежат `имя.f32` (16 кГц, один канал) и `имя.txt`. Ответ — в `имя.words` и `имя.hums`.
#[test]
#[ignore = "нужна скачанная модель: cargo test -p neural --release -- --ignored --nocapture words_of_real"]
fn words_of_real_recordings() {
    let folder = |name| PathBuf::from(std::env::var_os(name).expect(name));
    let gpu = Gpu::headless(Validation::Off).unwrap();
    let clock = Instant::now();
    let model = TimingModel::load(&gpu, &folder("FASTICREATOR_TIMING_MODEL")).unwrap();
    println!(
        "загрузка {:.2} с, {} МБ",
        clock.elapsed().as_secs_f32(),
        model.bytes() >> 20
    );
    let mut keeper = Timekeeper::new(&gpu, Arc::new(model)).unwrap();
    let clock = Instant::now();
    let mut count = 0;
    for file in std::fs::read_dir(folder("FASTICREATOR_TIMING_SOUND")).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|kind| kind != "f32") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path.with_extension("txt")) else {
            continue;
        };
        let sound = std::fs::read(&path).unwrap();
        let sound = sound.as_chunks::<4>().0.iter();
        let sound: Vec<f32> = sound.map(|bytes| f32::from_le_bytes(*bytes)).collect();
        let found = find(&gpu, &mut keeper, &sound, &[&text]);
        let hums = found.hums.iter();
        let hums: Vec<String> = hums
            .map(|hum| format!("{:.3} {:.3}", hum.start, hum.end))
            .collect();
        std::fs::write(path.with_extension("hums"), hums.join("\n")).unwrap();
        let lines: Vec<String> = found.phrases[0]
            .iter()
            .map(|word| {
                format!(
                    "{:.3} {:.3} {}",
                    word.seconds.start,
                    word.seconds.end,
                    &text[word.text.clone()]
                )
            })
            .collect();
        std::fs::write(path.with_extension("words"), lines.join("\n")).unwrap();
        count += 1;
    }
    println!(
        "{count} записей, {:.0} мс на каждую",
        clock.elapsed().as_secs_f32() * 1000.0 / count as f32
    );
}
