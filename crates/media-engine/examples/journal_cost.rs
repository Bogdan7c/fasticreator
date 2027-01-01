//! Чего стоит журнал проигрывателю. Монтаж играет без остановки, а уровень журнала меняется по кругу, поэтому нагрев и
//! соседи по машине мешают всем уровням одинаково. Пределов не утверждает: числа зависят от машины, их читает человек.
//!
//! Меряется время процессора у двух потоков движка, картинки и звука: всё, чем журнал мог бы задержать кадр. Звуковая
//! карта подставная, динамики молчат.
//!
//! Последней строкой — глубокий захват наготове: снимки каждого кадра копятся в видеопамяти, как если бы ждали беду. Ниже — цена одной
//! метки: по ней считают те, что пишет не проигрыватель, — окно, сборка монтажа, физика, нейросети, помощники.
//!
//! `cargo run --release -p media-engine --example journal_cost`, а с ключом `--json` — все круги одной строкой JSON: их судит
//! `tools/budgets`.
#![allow(clippy::unwrap_used)]
use color::{Lut, LutInput};
use gpu::TimingFeed;
use media_engine::{
    playback::{
        PictureSources, Player,
        stand::{StandCard, player_of},
    },
    snaps::{SnapOrder, SnapPoint, SnapRoom},
    test_support::*,
    timeline::*,
};
use recorder::{FlightRecorder, Folders, Levels, Ports, Settings};
use serde_json::json;
use std::{
    collections::BTreeSet,
    fs,
    num::{NonZeroU32, NonZeroUsize},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use trace::{Label, Level, Recorder, Subsystem, Value};

const ROUNDS: usize = 16;
/// Столько играет один уровень за круг.
const TURN: Duration = Duration::from_millis(1500);
/// После смены уровня столько не меряют: в работе ещё прежние кадры.
const SETTLING: Duration = Duration::from_millis(200);
/// Уровень журнала и держат ли при нём захват наготове.
const STATES: [(&str, Level, Captures); 4] = [
    ("off", Level::Off, Captures::Off),
    ("events", Level::Events, Captures::Off),
    ("telemetry", Level::Telemetry, Captures::Off),
    ("capture", Level::Telemetry, Captures::Ready),
];
/// Отправок одного отрезка столько не бывает: старые вытеснились бы, и счёт времени видеокарты был бы неполон.
const TIMINGS: NonZeroUsize = NonZeroUsize::new(8_192).unwrap();
/// Столько меток пишут подряд, чтобы узнать цену одной.
const MARKS: u32 = 1_000_000;
static MARK: Label = Label::new(Subsystem::Tools, Level::Telemetry, "example.mark")
    .with_values(&["first", "second"]);

#[derive(Clone, Copy, PartialEq)]
enum Captures {
    Off,
    Ready,
}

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
    // Чуть теплее, чем было: таблица обязана что-то менять, иначе её незачем рисовать.
    let cube = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 0.9\n1 0 0.9\n0 1 0.9\n1 1 0.9\n";
    let table = Arc::new(Lut::from_cube_file("warm".into(), cube).unwrap());
    let whole = CLIPS as f64 * CLIP_SECONDS;
    let place = |id: u64| {
        let from = id as f64 * CLIP_SECONDS;
        range(from, from + CLIP_SECONDS)
    };
    let filmed = (0..CLIPS).map(|id| {
        let content = VisualContent::Media(segment(pictures.clone(), 0.0));
        let mut filmed = clip(id + 1, content, VisualStyle::default());
        filmed.range = place(id);
        let graded = VideoEffect::Lut {
            table: table.clone(),
            input: LutInput::Screen,
            strength: 1.0,
        };
        filmed.effects = vec![effect("gaussian_blur", &[]), graded].into();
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
    /// Время видеокарты на кадр, в микросекундах. Пусто — она о времени не говорит.
    card_per_frame: Vec<f64>,
    /// Сколько стоит кадр целиком: середина и хвост круга.
    frame: [Vec<f64>; 2],
    records_per_frame: Vec<f64>,
}

/// Играет дальше и меряет один отрезок.
fn turn(player: &Player, card: &TimingFeed, measured: &mut Measured) {
    let play = |length: Duration| {
        let began = Instant::now();
        let (mut frames, mut costs) = (0u32, Vec::new());
        while began.elapsed() < length {
            let status = player.poll();
            frames += u32::from(status.frame.is_some());
            let news = status.pace.costs.iter();
            costs.extend(news.map(|cost| cost.time.as_secs_f64() * 1e6));
            thread::sleep(Duration::from_millis(1));
        }
        (frames, costs)
    };
    play(SETTLING);
    // Прежние отправки — цена прежнего уровня.
    drop(card.take());
    let written = || trace::installed().map_or(0, |recorder| recorder.status().written);
    let (before, records) = (processor_time(), written());
    let (frames, mut costs) = play(TURN);
    let after = processor_time();
    let frames = f64::from(frames.max(1));
    let busy = card.take().timings;
    if !busy.is_empty() {
        let busy: Duration = busy.iter().map(|timing| timing.busy()).sum();
        measured
            .card_per_frame
            .push(busy.as_secs_f64() * 1e6 / frames);
    }
    costs.sort_by(f64::total_cmp);
    if let Some(last) = costs.len().checked_sub(1) {
        for (place, percent) in [50, 99].into_iter().enumerate() {
            measured.frame[place].push(costs[last * percent / 100]);
        }
    }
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

/// Готовый кадр и каждый клип после эффектов, до 640 точек: столько берёт захват из коробки.
fn everything_the_page_offers() -> Arc<SnapOrder> {
    let one = NonZeroU32::MIN;
    Arc::new(SnapOrder {
        points: BTreeSet::from([SnapPoint::Frame, SnapPoint::Clip]),
        clip: None,
        longest_side: NonZeroU32::new(640).unwrap(),
        most_numbers: 1 << 20,
        room: SnapRoom::of(64 << 20),
        every: one,
        turn: 0,
        sound: None,
    })
}

/// Сколько наносекунд стоит одна метка там, где её ставят.
fn mark_cost() -> f64 {
    let began = Instant::now();
    for number in 0..MARKS {
        trace::event(&MARK)
            .value(Value::code(1))
            .value(Value::count(number.into()))
            .send();
    }
    began.elapsed().as_secs_f64() * 1e9 / f64::from(MARKS)
}

/// Все круги каждого уровня: судить по ним умеет `tools/budgets`, а не пример.
fn print_json(frame: Duration, levels: &[Measured], marks: [f64; 2]) {
    let states = STATES.iter().zip(levels).map(|((name, ..), measured)| {
        let [picture, sound] = &measured.per_frame;
        let [middle, tail] = &measured.frame;
        let told = json!({
            "picture_us": picture, "sound_us": sound, "card_us": measured.card_per_frame,
            "frame_us": middle, "frame_tail_us": tail, "records": measured.records_per_frame,
        });
        ((*name).to_owned(), told)
    });
    let states: serde_json::Map<_, _> = states.collect();
    let [off, on] = marks;
    let told = json!({
        "frame_us": frame.as_secs_f64() * 1e6, "states": states, "mark_ns": {"off": off, "telemetry": on},
    });
    println!("{told}");
}

fn main() {
    let is_for_a_program = std::env::args().skip(1).any(|key| key == "--json");
    let gpu = gpu();
    let card = gpu.watch_timings(TIMINGS);
    let scene = scene();
    let frame = Duration::from_secs_f64(scene.frame_rate.frame_start(1).as_secs_f64());
    let player = player_of(&StandCard::default(), gpu.clone(), scene, Arc::new(|| {}));
    player.play(1.0);
    let mut without = Measured::default();
    (0..4).for_each(|_| turn(&player, &card, &mut without));

    let order = everything_the_page_offers();
    let _flight = black_box();
    let journal = trace::installed().unwrap();
    let mut levels = vec![Measured::default(); STATES.len()];
    for round in 0..ROUNDS {
        for step in 0..STATES.len() {
            // Порядок сдвигается: никто не идёт всё время первым после соседа.
            let place = (round + step) % STATES.len();
            let (_, level, captures) = STATES[place];
            journal.set_every_level(level);
            player.draw_from(PictureSources {
                snaps: (captures == Captures::Ready).then(|| order.clone()),
                ..PictureSources::default()
            });
            turn(&player, &card, &mut levels[place]);
        }
    }

    let marks = [Level::Off, Level::Telemetry].map(|level| {
        journal.set_every_level(level);
        mark_cost()
    });
    if is_for_a_program {
        print_json(frame, &levels, marks);
    } else {
        print_table(frame, &without, &levels, marks);
    }
}

fn print_table(frame: Duration, without: &Measured, levels: &[Measured], marks: [f64; 2]) {
    println!(
        "Кадр {:.2} мс. Время процессора на кадр, мкс (середина ± разброс).",
        frame.as_secs_f64() * 1e3
    );
    let silent = levels[0].clone();
    let named = std::iter::once(("без журнала", without));
    let named = named.chain(STATES.iter().map(|(name, ..)| *name).zip(levels));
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
    for (level, cost) in [Level::Off, Level::Telemetry].into_iter().zip(marks) {
        println!("Метка с двумя числами, {:>9}: {cost:.0} нс", level.name());
    }
}
