//! Журнал помощника без окна: только в памяти. Помощник кончается вместе со своей работой, поэтому при
//! провале то, что он помнит, уходит в его вывод ошибок, а читает его тот, кто помощника запускал.

use recorder::Settings;
use std::{
    io::{self, Write},
    time::Duration,
};
use trace::{Number, Recorder, Subsystem};

/// Сколько последних записей попадает в вывод ошибок и за какое время. Не настройка: это объём сообщения об
/// одном провале, а не то, что человек хранит.
const MOST_LINES: usize = 200;
const SPAN: Duration = Duration::from_secs(600);

pub struct Errand {
    journal: Option<Recorder>,
}

impl Errand {
    /// Заводит журнал процесса с подробностью из настроек. Память выключена — журнала нет.
    pub fn start(settings: &Settings) -> Self {
        if !settings.memory.enabled {
            return Self { journal: None };
        }
        let (settings, _) = settings.clone().checked();
        let journal = match Recorder::new(settings.rings()) {
            Ok(journal) => journal,
            Err(error) => {
                eprintln!("black box: помощник без журнала: {error}");
                return Self { journal: None };
            }
        };
        for subsystem in Subsystem::ALL {
            journal.set_level(*subsystem, settings.memory.levels.of(*subsystem));
        }
        match trace::install(journal.clone()) {
            Ok(()) => Self {
                journal: Some(journal),
            },
            Err(error) => {
                eprintln!("black box: помощник без журнала: {error}");
                Self { journal: None }
            }
        }
    }

    /// Пишет последние записи по строке на каждую: имя и числа. Имён и путей в журнале нет.
    pub fn tell(&self, out: &mut dyn Write) -> io::Result<()> {
        match &self.journal {
            Some(journal) => tell(journal, out),
            None => Ok(()),
        }
    }
}

fn tell(journal: &Recorder, out: &mut dyn Write) -> io::Result<()> {
    let snapshot = journal.last(SPAN);
    let records: Vec<_> = snapshot.records().collect();
    let skipped = records.len().saturating_sub(MOST_LINES);
    writeln!(
        out,
        "journal: {} records before the failure",
        records.len() - skipped
    )?;
    let now = snapshot.read_until;
    for record in &records[skipped..] {
        let ago = now.since(record.written).unwrap_or_default();
        write!(
            out,
            "journal: -{:.3}s {}",
            ago.as_secs_f64(),
            record.label.name()
        )?;
        for name in record.label.value_names() {
            match record.value(name).map(|value| value.number) {
                Some(Number::Whole(number)) => write!(out, " {name}={number}")?,
                Some(Number::Real(number)) => write!(out, " {name}={number}")?,
                None => {}
            }
        }
        writeln!(out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_engine::journal::EXPORT_FAILED;
    use trace::{Label, Value};

    static HELPER: Label = Label::thread(Subsystem::Tools, "test.helper");

    #[test]
    fn a_failed_helper_tells_what_it_remembered() {
        let journal = Recorder::new(Settings::default().rings()).unwrap();
        journal.set_every_level(trace::Level::Events);
        let writer = journal.writer(&HELPER).unwrap();
        writer
            .event(&EXPORT_FAILED)
            .value(Value::count(12))
            .value(Value::code(6))
            .send();
        let errand = Errand {
            journal: Some(journal),
        };
        let mut told = Vec::new();
        errand.tell(&mut told).unwrap();
        let told = String::from_utf8(told).unwrap();
        assert!(told.contains("export.failed frames=12 code=6"), "{told}");
    }

    #[test]
    fn memory_turned_off_leaves_the_helper_without_a_journal() {
        let mut settings = Settings::default();
        settings.memory.enabled = false;
        let mut told = Vec::new();
        Errand::start(&settings).tell(&mut told).unwrap();
        assert!(told.is_empty());
    }
}
