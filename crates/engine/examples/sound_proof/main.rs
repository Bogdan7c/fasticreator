//! Доказательства звука одним инструментом: сколько стоит кусок, велик ли запас, опаздывают ли блоки, расходятся ли часы, через сколько
//! слышна правка и сколько раз звук переложили по дороге.
//!
//! Меряет тот же путь, которым звук идёт у человека: проект, проигрыватель, поток звука, запас, вызов карты. Карта по умолчанию
//! подставная, в колонках тихо. Числа берут из журнала и счётчиков самого движка; у каждой строки сказано, измерена она, выведена или
//! неизвестна, где предел и почему он такой. Что умеет — `--help`; как читать — «Допуски и замер» в `docs/media-engine.md`.
//!
//! Видео рядом пишет только отдельный процесс, настоящий помощник экспорта. Им становится эта же программа, запущенная с его ключом, как и
//! у редактора.
//!
//! Код выхода: 0 — всё в пределах, 1 — есть красные строки или несыгранные сцены, 2 — ключи не разобраны, 3 — вышло время.
#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "это программа для терминала"
)]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "это часть замеров")]
mod drift;
mod judge;
mod keys;
mod listener;
mod neighbours;
mod play;
mod price;
mod report;
mod response;
mod rows;
mod scenes;
mod spread;
mod tables;
#[cfg(test)]
mod tests;
mod toil;

use engine::{export::HELPER_FLAG, test_support::TempDir};
use gpu::Lane;
use keys::{HELP, Keys, SceneName, Speakers, Wish};
use media_engine::{Gpu, Validation, playback::stand::StandCard};
use play::Stage;
use report::Report;
use rows::Row;
use std::{
    env,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

const WRONG_KEYS: u8 = 2;
const OUT_OF_TIME: i32 = 3;
/// Сколько после предела дают доиграть начатое: дальше программу останавливают силой.
const GRACE: Duration = Duration::from_secs(60);

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    if arguments.first().is_some_and(|flag| flag == HELPER_FLAG) {
        return engine::export::run_helper(&recorder::Settings::default());
    }
    let keys = match Keys::parse(&arguments) {
        Ok(Wish::Help) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Ok(Wish::Prove(keys)) => keys,
        Err(why) => {
            eprintln!("{why}\n\n{HELP}");
            return ExitCode::from(WRONG_KEYS);
        }
    };
    match prove(&keys) {
        Ok(report) => verdict(&keys, &report),
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn verdict(keys: &Keys, report: &Report) -> ExitCode {
    let (red, troubles) = (report.red(), report.troubles());
    println!(
        "Красных строк: {red}. Не измерено частей: {troubles}. JSON: {}",
        keys.json.display()
    );
    if red + troubles > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Печатает готовую часть и переписывает JSON: повиснет следующая — эта уже не пропадёт.
fn publish(
    report: &mut Report,
    keys: &Keys,
    name: &str,
    rows: Result<Vec<Row>, String>,
) -> Result<(), String> {
    println!("{}", report.add(name, rows).markdown());
    std::fs::write(&keys.json, report.json()?)
        .map_err(|error| format!("JSON не записан, {}: {error}", keys.json.display()))
}

fn prove(keys: &Keys) -> Result<Report, String> {
    let began = Instant::now();
    stop_after(keys.limit + GRACE);
    if keys.speakers == Speakers::System {
        eprintln!(
            "Звук пойдёт на настоящую карту, не громче −40 дБ. Микрофон и настройки системы не тронуты."
        );
    }
    let gpu = Gpu::headless(Validation::from_environment()).map_err(|error| error.to_string())?;
    let recorder = listener::recorder()?;
    trace::install(recorder.clone()).map_err(|error| error.to_string())?;
    let mut report = Report::new(machine(&gpu, keys));
    println!("{}", report.heading());
    let stage = Stage {
        gpu: &gpu,
        recorder: &recorder,
        speakers: keys.speakers,
        stand: StandCard::default(),
        output: keys.size,
    };
    let in_time = |part: &dyn Fn() -> Result<Vec<Row>, String>| {
        if began.elapsed() < keys.limit {
            part()
        } else {
            Err("вышло общее время".to_owned())
        }
    };
    for name in &keys.scenes {
        eprintln!("{}…", name.told());
        let rows = in_time(&|| play(&stage, *name, keys));
        publish(&mut report, keys, name.told(), rows)?;
    }
    if !keys.scenes.is_empty() {
        eprintln!("отклик и цена измерений…");
        let rows = in_time(&|| {
            let mut rows = response::rows(&stage, scenes::choices(keys));
            rows.push(price::row());
            Ok(rows)
        });
        publish(&mut report, keys, "отклик и цена", rows)?;
    }
    if !keys.tables.is_empty() {
        let silent = tables::print(&gpu, keys);
        if silent > 0 {
            let why = format!("в {silent} строках звука не было вовсе");
            publish(&mut report, keys, "прежние таблицы", Err(why))?;
        }
    }
    let complaints = gpu.complaints();
    if !complaints.is_empty() {
        return Err(format!(
            "драйвер жаловался, замер не годится: {complaints:?}"
        ));
    }
    Ok(report)
}

fn play(stage: &Stage<'_>, name: SceneName, keys: &Keys) -> Result<Vec<Row>, String> {
    let folder = TempDir::new("sound-proof");
    let scene = scenes::scene(name, keys, stage.gpu, &folder)?;
    let pressure = scene.pressure;
    stage
        .play(scene, keys.length)
        .map(|observed| observed.rows(pressure))
}

/// На чём и чем мерили: без этого числа ничего не значат.
fn machine(gpu: &Gpu, keys: &Keys) -> Vec<(&'static str, String)> {
    let speakers = match keys.speakers {
        Speakers::Stand => "подставная, просит звук в темпе настоящей",
        Speakers::System => "системная, не громче −40 дБ",
    };
    let build = if cfg!(debug_assertions) {
        "отладочная: сроки ничего не говорят о настоящей программе"
    } else {
        "release"
    };
    let live = scenes::choices(keys).graph.live;
    vec![
        ("видеокарта", gpu.card().to_string()),
        ("полоса звука", format!("{:?}", gpu.lane_seat(Lane::Sound))),
        ("звуковая карта", speakers.to_owned()),
        ("сборка", build.to_owned()),
        (
            "сцена",
            format!(
                "{} с, кадр {}×{}",
                keys.length.as_secs_f64(),
                keys.size.width,
                keys.size.height
            ),
        ),
        (
            "граф",
            format!(
                "дорожек {}, блок {}, вперёд {}",
                keys.tracks, live.block_frames, live.blocks_ahead
            ),
        ),
    ]
}

/// Предел времени держит и то, что зависло: застрявшая видеокарта сама не отпустит.
fn stop_after(limit: Duration) {
    thread::spawn(move || {
        thread::sleep(limit);
        eprintln!("Замер не уложился в отведённое время и остановлен.");
        std::process::exit(OUT_OF_TIME);
    });
}
