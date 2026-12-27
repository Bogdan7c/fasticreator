//! Чего стоит рекордер тем, кто пишет, и самому себе. Пределов не утверждает: числа зависят от машины и её
//! загрузки, их читает человек. На диск кладёт только во временную папку и убирает её за собой.
//!
//! `cargo run --release -p recorder --example cost`
use recorder::{FlightRecorder, Folders, Levels, Ports, Reading, Settings, Signal, TriggerKind};
use std::{
    env, fs,
    hint::black_box,
    path::Path,
    process,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use trace::{FrameId, JobId, Label, Level, Recorder, Subsystem, Value, Writer};

static WORKER: Label = Label::thread(Subsystem::Jobs, "cost.worker");
static STEP: Label = Label::new(Subsystem::Jobs, Level::Events, "cost.step").with_values(&["n"]);
static FAILED: Label = Label::new(Subsystem::Files, Level::Events, "cost.failed");

const RECORDS: u64 = 20_000;
const RUNS: usize = 300;
/// Столько записей в секунду даёт подробная запись кадров и столько — обычные события.
const RATES: [u64; 3] = [1_000, 20_000, 200_000];
const WATCHED: Duration = Duration::from_secs(4);

fn write(writer: &Writer, number: u64) {
    let sent = writer
        .event(&STEP)
        .about(FrameId::new(number))
        .caused_by(JobId::new(number))
        .value(Value::count(number))
        .send();
    black_box(sent);
}

/// Средняя цена одной записи: половина прогонов дешевле.
fn price(writer: &Writer) -> f64 {
    let mut runs: Vec<f64> = (0..RUNS)
        .map(|_| {
            let began = Instant::now();
            (0..RECORDS).for_each(|number| write(writer, number));
            began.elapsed().as_nanos() as f64 / RECORDS as f64
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    runs[RUNS / 2]
}

/// Пишет ровным шагом и смотрит, сколько берут потоки рекордера.
fn watch(flight: &FlightRecorder, writer: &Writer, per_second: u64) {
    let began = Instant::now();
    let mut number = 0;
    while began.elapsed() < WATCHED {
        let due = began.elapsed().as_micros() as u64 * per_second / 1_000_000;
        while number < due {
            write(writer, number);
            number += 1;
        }
        thread::sleep(Duration::from_millis(1));
    }
    flight.flush(Duration::from_secs(5));
    let status = flight.status();
    println!(
        "  {per_second:>7} записей/с: собирающий поток {:>4} ‰ ядра, пишущий {:>3} ‰; на диске {:>8} КБ, \
         пропущено {}, вытеснено до него {}",
        status.cost.collector_permille,
        status.cost.disk_permille,
        status.disk.written_bytes / 1024,
        status.disk.skipped_records,
        status.disk.displaced_records,
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = env::temp_dir().join(format!("recorder-cost-{}", process::id()));
    let measured = measure(&folder);
    if folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    measured
}

fn measure(folder: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let memory = Settings::default();
    let mut both = memory.clone();
    both.disk.enabled = true;
    both.disk.folder = Some(folder.to_path_buf());
    both.disk.levels = Levels::everywhere(Level::Trace);
    let mut off = memory.clone();
    off.memory.enabled = false;

    let journal = Recorder::new(memory.rings())?;
    let writer = journal.writer(&WORKER)?;
    journal.set_every_level(Level::Events);
    println!(
        "цена записи, журнал без рекордера: {:.1} нс",
        price(&writer)
    );
    let ports = Ports {
        storages: Arc::new(Folders),
        signals: vec![Signal {
            kind: TriggerKind::Error,
            label: &FAILED,
            reading: Reading::Occurrence,
        }],
    };
    let (flight, _) = FlightRecorder::start(journal.clone(), off, ports)?;
    println!(
        "рекордер выключен:                 {:.1} нс",
        price(&writer)
    );
    for (name, settings) in [("только память", memory), ("память и диск", both)]
    {
        flight.apply(settings);
        println!("{name}: запись стоит {:.1} нс", price(&writer));
        flight.flush(Duration::from_secs(5));
        for rate in RATES {
            watch(&flight, &writer, rate);
        }
    }
    let began = Instant::now();
    let story = flight.remembered(Duration::from_secs(60))?;
    println!(
        "рассказ о {} записях: {:?}",
        story.entries().len(),
        began.elapsed()
    );
    let began = Instant::now();
    flight.trigger(TriggerKind::Manual);
    println!("просьба закрепить: {:?}", began.elapsed());
    Ok(())
}
