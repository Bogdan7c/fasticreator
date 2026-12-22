//! Очистка голоса целиком: от шумных отсчётов до чистых, на настоящем Vulkan со строгой
//! проверкой. Эталон посчитан исходной сетью (`models/voice/convert.py`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use gpu::{Gpu, Validation};
use neural::{Neural, Urgency, voice::CleanVoice};
use safetensors::SafeTensors;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(60);

/// Видеокарта и нейросети теста. При уничтожении проверяет, что нарушений Vulkan не было.
struct Bench {
    neural: Neural,
    gpu: Gpu,
}

fn bench() -> Bench {
    let gpu =
        Gpu::headless(Validation::Strict).expect("для проверки нужны Vulkan 1.3 и слой проверки");
    Bench {
        neural: Neural::start(gpu.clone(), || {}).unwrap(),
        gpu,
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.gpu.wait_idle(WAIT).unwrap();
            assert_eq!(self.gpu.complaints(), Vec::<String>::new());
        }
    }
}

fn half(bits: u16) -> f32 {
    let sign = if bits >> 15 == 1 { -1.0 } else { 1.0 };
    let (exponent, fraction) = (i32::from(bits >> 10 & 31), f32::from(bits & 1023));
    sign * match exponent {
        0 => fraction * 2f32.powi(-24),
        _ => (1.0 + fraction / 1024.0) * 2f32.powi(exponent - 15),
    }
}

fn reference() -> (Vec<f32>, Vec<f32>) {
    let file = SafeTensors::deserialize(include_bytes!("voice_reference.safetensors")).unwrap();
    let read = |name| {
        let halves = file.tensor(name).unwrap().data().as_chunks::<2>().0;
        halves
            .iter()
            .map(|bytes| half(u16::from_le_bytes(*bytes)))
            .collect::<Vec<_>>()
    };
    (read("noisy"), read("clean"))
}

fn power(samples: impl Iterator<Item = f32>) -> f32 {
    samples.map(|sample| sample * sample).sum()
}

/// Насколько ошибка тише ожидаемого звука, в децибелах.
fn accuracy(expected: &[f32], actual: &[f32]) -> f32 {
    assert_eq!(expected.len(), actual.len());
    let error = power(expected.iter().zip(actual).map(|(a, b)| a - b));
    10.0 * (power(expected.iter().copied()) / error).log10()
}

#[test]
fn matches_the_original_network() {
    let bench = bench();
    let (noisy, clean) = reference();
    let ticket = bench
        .neural
        .run(Urgency::Interactive, CleanVoice::new(noisy.into()));
    let result = ticket.wait(WAIT).unwrap().unwrap();
    let accuracy = accuracy(&clean, &result);
    println!("точность {accuracy:.1} дБ");
    assert!(accuracy > 50.0, "расхождение с эталоном: {accuracy:.1} дБ");
}

/// Настоящая скорость: сколько секунд звука чистится за секунду и на что уходит время.
#[test]
#[ignore = "замер скорости: cargo test -p neural --release -- --ignored --nocapture"]
fn speed() {
    let gpu = Gpu::headless(Validation::Off).unwrap();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let (noisy, _) = reference();
    let run = |repeats: usize| {
        let started = std::time::Instant::now();
        let ticket = neural.run(
            Urgency::Background,
            CleanVoice::new(noisy.repeat(repeats).into()),
        );
        ticket.wait(WAIT).unwrap().unwrap();
        started.elapsed().as_secs_f64()
    };
    println!("первый запуск вместе с загрузкой: {:.3} с", run(1));
    let seconds = 60.0;
    let spent = run(20);
    println!(
        "минута звука: {spent:.3} с, быстрее звука в {:.0} раз",
        seconds / spent
    );
    let memory = gpu.memory();
    println!(
        "веса {:.1} МБ",
        memory.used(gpu::Purpose::Model) as f64 / 1e6
    );
    gpu.set_profiling(true);
    run(2);
    let mut spans = std::collections::BTreeMap::<String, f64>::new();
    let timings = gpu.take_timings();
    for span in timings.iter().flat_map(|timing| &timing.spans) {
        *spans.entry(span.label.clone()).or_default() += span.milliseconds;
    }
    let pieces = timings.len() as f64;
    let mut spans: Vec<_> = spans.into_iter().collect();
    spans.sort_by(|a, b| b.1.total_cmp(&a.1));
    println!(
        "кусок целиком: {:.2} мс",
        spans.iter().map(|span| span.1).sum::<f64>() / pieces
    );
    for (label, milliseconds) in spans.iter().take(14) {
        println!("  {label}: {:.3} мс", milliseconds / pieces);
    }
}

/// Два канала считаются вперемешку, но память сети у каждого своя: ответы не зависят от
/// соседа. Длина любая, даже нулевая.
#[test]
fn channels_do_not_disturb_each_other() {
    let bench = bench();
    let (noisy, clean) = reference();
    let run = |samples: Vec<f32>| {
        bench
            .neural
            .run(Urgency::Background, CleanVoice::new(samples.into()))
    };
    let finish = |ticket: neural::Ticket<Vec<f32>>| ticket.wait(WAIT).unwrap().unwrap();
    let other: Vec<f32> = noisy.iter().rev().copied().collect();
    let alone = finish(run(other.clone()));
    let left = run(noisy.clone());
    let right = run(other);
    let short = run(noisy[..70_001].to_vec());
    let empty = run(Vec::new());
    assert!(accuracy(&clean, &finish(left)) > 50.0);
    assert_eq!(finish(right), alone);
    // Последние отсчёты короткого звука слышат за собой тишину, поэтому их не сверяем.
    let short = finish(short);
    assert_eq!(short.len(), 70_001);
    assert!(accuracy(&clean[..67_000], &short[..67_000]) > 45.0);
    assert_eq!(finish(empty), Vec::<f32>::new());
}

/// Испорченный отсчёт портит только своё место, а не весь звук до конца.
#[test]
fn broken_samples_do_not_poison_the_rest() {
    let bench = bench();
    let (mut noisy, clean) = reference();
    noisy[1000] = f32::NAN;
    noisy[1001] = f32::INFINITY;
    noisy[1002] = f32::MAX;
    let ticket = bench
        .neural
        .run(Urgency::Background, CleanVoice::new(noisy.into()));
    let result = ticket.wait(WAIT).unwrap().unwrap();
    assert!(result.iter().all(|sample| sample.is_finite()));
    let last_second = clean.len() - 48_000;
    let accuracy = accuracy(&clean[last_second..], &result[last_second..]);
    assert!(accuracy > 30.0, "в конце расхождение {accuracy:.1} дБ");
}

/// Полная тишина понемногу меняет привычку сети, но сколько бы она ни длилась, дальше
/// короткой паузы дело не заходит: делить на ноль сети не приходится.
#[test]
fn long_silence_is_no_worse_than_a_pause() {
    let bench = bench();
    let (noisy, _) = reference();
    let after = |seconds: usize| {
        let silence = vec![0.0; seconds * 48_000];
        let samples = [silence.as_slice(), &noisy].concat();
        let ticket = bench
            .neural
            .run(Urgency::Background, CleanVoice::new(samples.into()));
        let result = ticket.wait(WAIT).unwrap().unwrap();
        assert!(result.iter().all(|sample| sample.is_finite()));
        result[silence.len()..].to_vec()
    };
    let accuracy = accuracy(&after(10), &after(100));
    println!("после тишины {accuracy:.1} дБ");
    assert!(accuracy > 20.0, "после тишины расхождение {accuracy:.1} дБ");
}

/// Не мешает ли нейросеть кадру: время рисования 1080p в тишине и под полной загрузкой сетью.
#[test]
#[ignore = "замер скорости: cargo test -p neural --release -- --ignored --nocapture"]
fn picture_is_not_delayed_by_the_network() {
    let gpu = Gpu::headless(Validation::Off).unwrap();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let size = gpu::Size {
        width: 1920,
        height: 1080,
    };
    let canvas = gpu
        .create_texture(gpu::Purpose::Canvas, size, gpu::Format::Rgba8)
        .unwrap();
    let measure = || {
        let mut spent: Vec<f64> = (0..200)
            .map(|_| {
                let started = std::time::Instant::now();
                let mut recorder = gpu.recorder().unwrap();
                // Двадцать заливок целого кадра — примерно работа обычной сборки.
                for _ in 0..20 {
                    recorder.clear(&canvas, [0.2, 0.4, 0.6, 1.0]);
                }
                let submission = recorder.submit().unwrap();
                gpu.wait(submission, WAIT).unwrap();
                started.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        spent.sort_by(f64::total_cmp);
        (spent[spent.len() / 2], spent[spent.len() * 99 / 100])
    };
    let (typical, worst) = measure();
    println!("кадр в тишине: обычно {typical:.2} мс, худший из ста {worst:.2} мс");
    let (noisy, _) = reference();
    let busy = neural.run(
        Urgency::Background,
        CleanVoice::new(noisy.repeat(400).into()),
    );
    std::thread::sleep(Duration::from_millis(500));
    let (typical, worst) = measure();
    assert!(busy.poll().is_none(), "сеть закончила раньше замера");
    println!("вместе с сетью: обычно {typical:.2} мс, худший из ста {worst:.2} мс");
}
