//! Чего стоит журнал проигрывателю. Монтаж играет без остановки, а уровень журнала меняется по кругу, поэтому нагрев и
//! соседи по машине мешают всем уровням одинаково. Пределов не утверждает: числа зависят от машины, их читает человек.
//!
//! Меряется время процессора у двух потоков движка, картинки и звука: всё, чем журнал мог бы задержать кадр. Звуковая
//! карта подставная, динамики молчат.
//!
//! `cargo run --release -p media-engine --example journal_cost`
#![allow(clippy::unwrap_used)]
use media_engine::{
    playback::{
        Player,
        stand::{StandCard, player_of},
    },
    test_support::*,
    timeline::*,
};
use recorder::{FlightRecorder, Folders, Levels, Ports, Settings};
use std::{
    fs,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use trace::{Level, Recorder};

const ROUNDS: usize = 16;
/// Столько играет один уровень за круг.
const TURN: Duration = Duration::from_millis(1500);
/// После смены уровня столько не меряют: в работе ещё прежние кадры.
const SETTLING: Duration = Duration::from_millis(200);
const LEVELS: [Level; 3] = [Level::Off, Level::Events, Level::Telemetry];
/// Имена потоков система хранит обрезанными до пятнадцати букв.
const THREADS: [(&str, &str); 2] = [("картинка", "fasticreator-pi"), ("звук", "fasticreator-so")];
/// Файла хватает на столько, поэтому клипы повторяются.
const CLIP_SECONDS: f64 = 4.0;
const CLIPS: u64 = 30;
const VOICES: u64 = 8;

/// Снятое с размытием, над ним заливка, а под ними восемь голосов.
fn scene() -> Timeline {
    let pictures = media(
        "raw-pictures.nut",
        "-f lavfi -i testsrc2=s=320x180:r=30:d=4 -c:v rawvideo -pix_fmt yuv420p -f nut",
    );
    // Голоса звучат без перерыва: открытие файла посреди замера стоило бы дороже всего журнала.
    let tone = media(
        "cost-tone.wav",
        "-f lavfi -i sine=f=300:r=48000:d=120 -ac 2 -c:a pcm_s16le",
    );
    let whole = CLIPS as f64 * CLIP_SECONDS;
    let place = |id: u64| {
        let from = id as f64 * CLIP_SECONDS;
        range(from, from + CLIP_SECONDS)
    };
    let filmed = (0..CLIPS).map(|id| {
        let content = VisualContent::Media(segment(pictures.clone(), 0.0));
        let mut filmed = clip(id + 1, content, VisualStyle::default());
        filmed.range = place(id);
        filmed.effects = vec![effect("gaussian_blur", &[])].into();
        filmed
    });
    let glass = VisualStyle {
        opacity: 0.3,
        ..VisualStyle::default()
    };
    let mut tint = clip(
        1_000,
        VisualContent::Media(segment(solid("c03030"), 0.0)),
        glass,
    );
    tint.range = range(0.0, whole);
    let mut scene = timeline(vec![filmed.collect(), vec![tint]]);
    scene.duration = seconds(whole);
    let voices = (0..VOICES).map(|number| {
        let id = 10_000 + number;
        audio_clip(id, tone.clone(), 0.0, whole, 0.0)
    });
    scene.audio_clips = voices.collect();
    scene
}

/// Сколько наносекунд процессора взял каждый из потоков движка с их рождения.
fn processor_time() -> [u64; THREADS.len()] {
    let mut spent = [0; THREADS.len()];
    for thread in fs::read_dir("/proc/self/task").unwrap() {
        let thread = thread.unwrap().path();
        let name = fs::read_to_string(thread.join("comm")).unwrap_or_default();
        let Some(place) = THREADS.iter().position(|(_, known)| *known == name.trim()) else {
            continue;
        };
        let counted = fs::read_to_string(thread.join("schedstat")).unwrap();
        // Поток подставной карты носит имя того, кто его завёл. Его доля от журнала не зависит.
        spent[place] += counted.split(' ').next().unwrap().parse::<u64>().unwrap();
    }
    spent
}

#[derive(Clone, Default)]
struct Measured {
    /// Процессорное время на кадр, в микросекундах, по кругам.
    per_frame: [Vec<f64>; THREADS.len()],
    records_per_frame: Vec<f64>,
}

/// Играет дальше и меряет один отрезок.
fn turn(player: &Player, measured: &mut Measured) {
    let play = |length: Duration| {
        let began = Instant::now();
        let mut frames = 0u32;
        while began.elapsed() < length {
            frames += u32::from(player.poll().frame.is_some());
            thread::sleep(Duration::from_millis(1));
        }
        frames
    };
    play(SETTLING);
    let written = || trace::installed().map_or(0, |recorder| recorder.status().written);
    let (before, records) = (processor_time(), written());
    let frames = f64::from(play(TURN).max(1));
    let after = processor_time();
    for (place, spent) in measured.per_frame.iter_mut().enumerate() {
        spent.push((after[place] - before[place]) as f64 / 1e3 / frames);
    }
    measured
        .records_per_frame
        .push((written() - records) as f64 / frames);
}

fn median(numbers: &[f64]) -> f64 {
    let mut sorted = numbers.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or_default()
}

/// Разброс: середина расстояний от середины.
fn spread(numbers: &[f64]) -> f64 {
    let middle = median(numbers);
    let away: Vec<f64> = numbers
        .iter()
        .map(|number| (number - middle).abs())
        .collect();
    median(&away)
}

/// Чёрный ящик, каким его держит программа. Уровни дальше ставит сам пример.
fn black_box() -> FlightRecorder {
    let mut settings = Settings::default();
    settings.memory.levels = Levels::everywhere(Level::Off);
    let journal = Recorder::new(settings.rings()).unwrap();
    trace::install(journal.clone()).unwrap();
    let ports = Ports {
        storages: Arc::new(Folders),
        signals: Vec::new(),
    };
    FlightRecorder::start(journal, settings, ports).unwrap().0
}

fn main() {
    let gpu = gpu();
    let scene = scene();
    let frame = Duration::from_secs_f64(scene.frame_rate.frame_start(1).as_secs_f64());
    let player = player_of(&StandCard::default(), gpu, scene, Arc::new(|| {}));
    player.play(1.0);
    let mut without = Measured::default();
    (0..4).for_each(|_| turn(&player, &mut without));

    let _flight = black_box();
    let journal = trace::installed().unwrap();
    let mut levels = vec![Measured::default(); LEVELS.len()];
    for round in 0..ROUNDS {
        for step in 0..LEVELS.len() {
            // Порядок сдвигается: никто не идёт всё время первым после соседа.
            let place = (round + step) % LEVELS.len();
            journal.set_every_level(LEVELS[place]);
            turn(&player, &mut levels[place]);
        }
    }

    println!(
        "Кадр {:.2} мс. Время процессора на кадр, мкс (середина ± разброс).",
        frame.as_secs_f64() * 1e3
    );
    let silent = levels[0].clone();
    let named = std::iter::once(("без журнала", &without));
    let named = named.chain(LEVELS.iter().map(|level| level.name()).zip(&levels));
    for (name, measured) in named {
        print!(
            "{name:>12}: {:6.1} записей",
            median(&measured.records_per_frame)
        );
        for (place, (thread, _)) in THREADS.iter().enumerate() {
            let own = &measured.per_frame[place];
            // Соседи по кругу мерились рядом, поэтому сравнивают их попарно.
            let extra: Vec<f64> = own
                .iter()
                .zip(&silent.per_frame[place])
                .map(|(one, off)| one - off)
                .collect();
            print!(
                " | {thread} {:7.1} ± {:4.1}, прибавка {:+6.1} = {:+.3} % кадра",
                median(own),
                spread(own),
                median(&extra),
                median(&extra) / frame.as_secs_f64() / 1e4,
            );
        }
        println!();
    }
}
