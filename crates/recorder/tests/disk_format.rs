//! Файл журнала после обрыва и порчи: целое читается, испорченное названо, выдуманного нет.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    FOLDER, FakeStorages, PATIENCE, WORKER, all_on_one_page, files_of, on_disk, read_session,
    stand, steps, write_steps,
};
use recorder::{Ending, Entry, Fault, LossReason, Settled, Story};
use std::time::SystemTime;
use trace::{FrameId, Id, JobId, OperationId, Value, VariantId};

const NAME: &str = "00000000000001-1-1";

struct Written {
    file: Vec<u8>,
    story: Story,
    /// Конец каждого блока файла вместе с началом первого.
    borders: Vec<usize>,
}

/// Настоящий файл рекордера из трёх глав с записями всех видов.
fn written() -> Written {
    let mut settings = on_disk();
    settings.disk.levels = common::everything();
    let stand = stand(settings);
    let writer = stand.writer();
    for chapter in 0..3 {
        write_steps(&writer, chapter * 4..chapter * 4 + 3);
        let mut work = writer
            .event(&common::DETAIL)
            .about(FrameId::new(chapter))
            .about(VariantId::new(2))
            .caused_by(OperationId::new(u64::MAX))
            .value(Value::ratio(-0.25))
            .start();
        work.caused_by(JobId::new(300));
        work.value(Value::ticks(i64::MIN));
        work.end();
        assert_eq!(stand.flight.flush(PATIENCE), Settled::Everything);
    }
    let session = stand.flight.session().to_owned();
    assert_eq!(stand.flight.stop(), Settled::Everything);
    let (story, checks) = read_session(&stand.storages, &session);
    assert_eq!(checks.len(), 1);
    assert!(
        checks[0].is_whole() && checks[0].chapters == 3,
        "{checks:?}"
    );
    let file = files_of(&stand.storages, FOLDER)
        .into_values()
        .next()
        .unwrap();
    let mark = b"\xfcBLK";
    let starts = (0..file.len()).filter(|at| file[*at..].starts_with(mark));
    let borders = starts.chain([file.len()]).collect();
    Written {
        file,
        story,
        borders,
    }
}

fn read(file: &[u8]) -> (Story, recorder::FileCheck) {
    let storages = FakeStorages::default();
    let name = format!("{NAME}-000001.fcjournal");
    storages.put(FOLDER, &name, file.to_vec(), SystemTime::now());
    let (story, mut checks) = read_session(&storages, NAME);
    (story, checks.remove(0))
}

#[test]
fn a_record_comes_back_from_the_file_exactly_as_it_was() {
    let written = written();
    let entries = written.story.entries();
    assert_eq!(entries.len(), 15);
    assert_eq!(steps(&written.story), [0, 1, 2, 4, 5, 6, 8, 9, 10]);
    let [begin, end] = [&entries[3], &entries[4]];
    assert_eq!(begin.name(), common::DETAIL.name());
    let about: Vec<Id> = begin.subjects().collect();
    assert_eq!(about, [FrameId::new(0).into(), VariantId::new(2).into()]);
    assert_eq!(
        begin.causes().collect::<Vec<_>>(),
        [OperationId::new(u64::MAX).into()]
    );
    assert_eq!(begin.value("index"), Some(Value::ratio(-0.25)));
    assert_eq!(end.opening(), Some(begin.id));
    assert_eq!(end.values, [(1, Value::ticks(i64::MIN))]);
    let role = begin.role.as_ref().unwrap();
    assert_eq!(role.name, WORKER.name());
    assert!(written.story.answer(&all_on_one_page()).is_complete);
    let unix = written.story.unix_milliseconds(begin.written).unwrap();
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap();
    assert!((now.as_millis() as i64 - unix).abs() < 600_000);
}

#[test]
fn a_file_cut_at_any_byte_keeps_every_finished_block() {
    let written = written();
    for length in 0..=written.file.len() {
        let (story, check) = read(&written.file[..length]);
        // Первый блок — открывающий, последний — закрывающий, между ними главы по пять записей.
        let finished = written.borders[1..]
            .iter()
            .filter(|end| **end <= length)
            .count();
        let chapters = finished.saturating_sub(1).min(3);
        assert_eq!(check.chapters, chapters, "обрыв на {length}");
        assert_eq!(story.entries(), &written.story.entries()[..chapters * 5]);
        let is_at_border = length == 0 || written.borders.contains(&length);
        let faults: Vec<Fault> = check.faults.iter().map(|place| place.fault).collect();
        if is_at_border {
            assert_eq!(faults, [], "обрыв на {length}: хвоста нет");
        } else {
            assert_eq!(faults, [Fault::CutOff], "обрыв на {length}");
            let mut losses = story.losses().iter();
            assert!(losses.any(|loss| loss.reason == LossReason::CutOff));
            assert!(!story.answer(&all_on_one_page()).is_complete);
        }
        let is_closed = check.ending == Ending::Closed;
        assert_eq!(is_closed, length == written.file.len(), "обрыв на {length}");
    }
}

#[test]
fn a_changed_byte_spoils_one_block_and_invents_nothing() {
    let written = written();
    let of_chapter =
        |chapter: usize| -> &[Entry] { &written.story.entries()[chapter * 5..(chapter + 1) * 5] };
    for at in 0..written.file.len() {
        for change in [0x01, 0x80, 0xff] {
            let mut file = written.file.clone();
            file[at] ^= change;
            let (story, check) = read(&file);
            let block = written.borders.iter().filter(|start| **start <= at).count();
            let spoiled = block.checked_sub(2).filter(|chapter| *chapter < 3);
            let whole = (0..3).filter(|chapter| Some(*chapter) != spoiled);
            let expected: Vec<Entry> = whole.flat_map(of_chapter).cloned().collect();
            assert_eq!(story.entries(), expected, "байт {at} ^ {change}");
            assert!(!check.is_whole(), "байт {at} ^ {change}: порча не замечена");
            if spoiled.is_some() {
                assert!(!story.answer(&all_on_one_page()).is_complete);
            }
        }
    }
}

#[test]
fn garbage_is_a_reason_and_not_a_crash() {
    let (story, check) = read(&vec![0xfc; 5000]);
    assert!(story.entries().is_empty() && story.period().is_none());
    assert_eq!(check.faults[0].fault, Fault::CutOff);
    let written = written();
    // Две склеенные половины: чужой конец после обрыва всё равно находится.
    let middle = written.borders[2] + 10;
    let mut joined = written.file[..middle].to_vec();
    joined.extend_from_slice(&written.file[written.borders[3]..]);
    let (story, _) = read(&joined);
    assert_eq!(steps(&story), [0, 1, 2, 8, 9, 10]);
    let loss = story.losses().first().unwrap();
    let [before, after] = [&story.entries()[4], &story.entries()[5]];
    assert!(loss.during.from >= before.written && loss.during.to <= after.written);
}
