//! Слои на видеокарте против исходной программы.
use super::{
    WINDOW_SAMPLES,
    model::{LANES, SpeechModel},
    run::{Reader, Written},
};
use crate::shelf::Model;
use gpu::{Gpu, Validation};
use safetensors::SafeTensors;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(60);
/// Словарь крошечной модели и её правила.
pub(super) static WORDS: &[u8] = include_bytes!("../../models/speech/words.json");
pub(super) static RULES: &[u8] = include_bytes!("../../models/speech/rules.json");
pub(super) static REFERENCE: &[u8] = include_bytes!("../../models/speech/reference.safetensors");

fn reference(name: &str) -> Vec<f32> {
    let file = SafeTensors::deserialize(REFERENCE).unwrap();
    let halves = file.tensor(name).unwrap().data().as_chunks::<2>().0;
    halves
        .iter()
        .map(|bytes| half::f16::from_le_bytes(*bytes).to_f32())
        .collect()
}

/// Тот же звук, что в `reference.py`: два тона с паузами.
fn sound() -> Vec<f32> {
    use std::f64::consts::TAU;
    (0..WINDOW_SAMPLES)
        .map(|sample| {
            let time = f64::from(sample) / 16_000.0;
            let low = 0.3 * (TAU * (200.0 + 30.0 * time) * time).sin();
            let high = 0.1 * (TAU * 1700.0 * time).sin();
            if time % 3.0 < 2.0 {
                (low + high) as f32
            } else {
                0.0
            }
        })
        .collect()
}

/// Насколько ошибка тише ответа, в децибелах.
fn accuracy(expected: &[f32], given: &[f32]) -> f32 {
    assert_eq!(expected.len(), given.len());
    let power = |numbers: &mut dyn Iterator<Item = f32>| numbers.map(|x| x * x).sum::<f32>();
    let missed = power(&mut expected.iter().zip(given).map(|(a, b)| a - b));
    10.0 * (power(&mut expected.iter().copied()) / missed).log10()
}

#[test]
fn a_tiny_model_answers_like_the_original_program() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let model = Arc::new(SpeechModel::build(&gpu, [REFERENCE, WORDS, RULES]).unwrap());
    let vocabulary = model.sizes.vocabulary as usize;
    let mut reader = Reader::new(&gpu, model).unwrap();
    let sound = sound();
    for lane in 0..LANES {
        for portion in 0..reader.portions() {
            let mut computation = gpu.computation().unwrap();
            reader
                .listen(&mut computation, portion, &sound, lane)
                .unwrap();
            let _ = computation.submit().unwrap();
        }
    }
    let tokens = reference("test.tokens");
    let expected = reference("test.scores");
    let length = tokens.len() / LANES as usize;
    for place in 0..length {
        let written = std::array::from_fn(|lane| Written {
            token: tokens[lane * length + place] as u32,
            place: place as u32,
        });
        let mut computation = gpu.computation().unwrap();
        let download = reader.write(&mut computation, written).unwrap();
        let submission = computation.submit().unwrap();
        let answer: &[f32] = bytemuck::cast_slice(download.read(&gpu, submission, WAIT).unwrap());
        for lane in 0..LANES as usize {
            let from = (lane * length + place) * vocabulary;
            let accuracy = accuracy(
                &expected[from..from + vocabulary],
                &answer[lane * vocabulary..(lane + 1) * vocabulary],
            );
            println!("дорожка {lane}, слог {place}: {accuracy:.1} дБ");
            assert!(
                accuracy > 45.0,
                "дорожка {lane}, слог {place}: {accuracy:.1} дБ"
            );
        }
    }
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Скорость настоящей модели. Папка модели — в `FASTICREATOR_SPEECH_MODEL`.
#[test]
#[ignore = "замер скорости, нужна скачанная модель: cargo test -p neural --release -- --ignored --nocapture speed"]
fn speed_of_a_real_model() {
    let path = std::env::var_os("FASTICREATOR_SPEECH_MODEL").expect("папка модели");
    let gpu = Gpu::headless(Validation::Off).unwrap();
    let clock = Instant::now();
    let model = Arc::new(SpeechModel::load(&gpu, &path.into()).unwrap());
    println!(
        "загрузка {:.2} с, {} МБ",
        clock.elapsed().as_secs_f32(),
        model.bytes() >> 20
    );
    let vocabulary = model.sizes.vocabulary;
    let mut reader = Reader::new(&gpu, model).unwrap();
    let sound = sound();
    gpu.set_profiling(true);
    for _ in 0..2 {
        gpu.take_timings();
        let clock = Instant::now();
        let mut longest = Duration::ZERO;
        for portion in 0..reader.portions() {
            let clock = Instant::now();
            let mut computation = gpu.computation().unwrap();
            reader.listen(&mut computation, portion, &sound, 0).unwrap();
            let submission = computation.submit().unwrap();
            gpu.wait(submission, WAIT).unwrap();
            longest = longest.max(clock.elapsed());
        }
        println!(
            "прослушивание {:.2} с, порций {}, дольше всех {:.0} мс",
            clock.elapsed().as_secs_f32(),
            reader.portions(),
            longest.as_secs_f32() * 1000.0
        );
    }
    print_costs(&gpu);
    for start in [0, 100, 400] {
        let clock = Instant::now();
        for place in start..start + 20 {
            let written = [Written {
                token: place % vocabulary,
                place,
            }; LANES as usize];
            let mut computation = gpu.computation().unwrap();
            let download = reader.write(&mut computation, written).unwrap();
            let submission = computation.submit().unwrap();
            download.read(&gpu, submission, WAIT).unwrap();
        }
        println!(
            "слог на месте {start}: {:.1} мс на {LANES} дорожки",
            clock.elapsed().as_secs_f32() * 1000.0 / 20.0
        );
    }
    print_costs(&gpu);
}

/// Сколько миллисекунд ушло на каждый вид операций. Номера слоёв в именах не различаются.
fn print_costs(gpu: &Gpu) {
    let mut costs = std::collections::BTreeMap::<String, (f32, u32)>::new();
    for span in gpu.take_timings().iter().flat_map(|timing| &timing.spans) {
        let name = span
            .label
            .replace(|letter: char| letter.is_ascii_digit(), "");
        let cost = costs.entry(name).or_default();
        cost.0 += span.milliseconds as f32;
        cost.1 += 1;
    }
    for (name, (cost, count)) in costs {
        println!("    {name}: {cost:.1} мс, раз {count}");
    }
}
