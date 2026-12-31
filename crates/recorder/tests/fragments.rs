//! Место под фрагменты: разные беды друг друга не поглощают, а мелкие не занимают место тяжёлых.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    CARD_LOST, FAILED, FRAME_SHOWN, PATIENCE, SOUND_DRIFT, Stand, on_disk, quiet, stand, steps,
    wait_until, write_steps,
};
use recorder::{
    FragmentId, FragmentNotReady, LossReason, PinRefused, Settings, TriggerKind, WhenFull,
};
use std::time::Duration;
use trace::{Label, Level, Subsystem, Value, Window, Writer};

const MOMENT: Window = Window {
    before: Duration::from_millis(1),
    after: Duration::ZERO,
};

const fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

fn show_late(writer: &Writer) {
    let late = Value::duration(Duration::from_secs(1));
    writer.event(&FRAME_SHOWN).value(late).send();
}

fn cramped(when_full: WhenFull) -> Settings {
    let mut settings = quiet();
    settings.triggers.before = ms(1);
    settings.triggers.pause = Duration::ZERO;
    settings.triggers.most_fragments = 3;
    settings.triggers.when_full = when_full;
    settings
}

/// Столько подтормаживаний, каждое со своим фрагментом.
fn stutter(stand: &Stand, times: usize) {
    let writer = stand.writer();
    for _ in 0..times {
        show_late(&writer);
        stand.flight.collect_now();
        std::thread::sleep(ms(3));
        stand.flight.collect_now();
    }
}

fn pinned(stand: &Stand) -> Vec<(FragmentId, TriggerKind)> {
    let fragments = stand.flight.status().fragments;
    fragments
        .iter()
        .map(|one| (one.id, one.fired.kind))
        .collect()
}

/// Видеокарта пропала под конец чужого фрагмента: у неё свои «до» и «после».
#[test]
fn another_trouble_gets_its_own_time_after() {
    let mut settings = quiet();
    settings.triggers.after = ms(1200);
    let stand = stand(settings);
    let writer = stand.writer();
    write_steps(&writer, 0..1);
    show_late(&writer);
    stand.flight.collect_now();
    std::thread::sleep(ms(800));
    writer.event(&CARD_LOST).send();
    stand.flight.collect_now();
    std::thread::sleep(ms(800));
    // Время первого фрагмента вышло, а потеря карты ещё рассказывает.
    write_steps(&writer, 1..2);
    let [(first, _), (second, kind)] = pinned(&stand)[..] else {
        panic!("{:?}", pinned(&stand));
    };
    assert_eq!(kind, TriggerKind::DeviceLost);
    wait_until("оба собраны", || {
        stand.flight.collect_now();
        stand.flight.fragment(second).is_ok()
    });
    let [early, late] = [first, second].map(|id| stand.flight.fragment(id).unwrap());
    assert_eq!((steps(&early), steps(&late)), (vec![0], vec![0, 1]));
    // Каждый называет обе беды, начиная со своей.
    let kinds = |story: &recorder::Story| -> Vec<TriggerKind> {
        story.fired().iter().map(|fired| fired.kind).collect()
    };
    let [slow, lost] = [TriggerKind::LongFrame, TriggerKind::DeviceLost];
    assert_eq!(
        (kinds(&early), kinds(&late)),
        (vec![slow, lost], vec![lost, slow])
    );
}

#[test]
fn small_troubles_leave_room_for_the_person_and_for_great_ones() {
    let stand = stand(cramped(WhenFull::ReplaceAutomatic));
    stutter(&stand, 6);
    let status = stand.flight.status();
    assert_eq!((status.fragments.len(), status.replaced_fragments), (3, 3));
    assert_eq!(status.refused_fragments, 0, "остались самые свежие");

    // Просьба человека и потеря карты находят место, а друг друга не вытесняют.
    let mine = stand.flight.pin(MOMENT).unwrap();
    stand.writer().event(&CARD_LOST).send();
    stand.flight.collect_now();
    std::thread::sleep(ms(3));
    stutter(&stand, 4);
    let kinds: Vec<_> = pinned(&stand).into_iter().map(|(_, kind)| kind).collect();
    assert_eq!(
        kinds,
        [
            TriggerKind::Manual,
            TriggerKind::DeviceLost,
            TriggerKind::LongFrame
        ]
    );
    // Закреплённое человеком не уступает и ему самому.
    let lost = pinned(&stand)[1].0;
    stand.flight.pin(MOMENT).unwrap();
    stand.flight.pin(MOMENT).unwrap();
    assert_eq!(stand.flight.pin(MOMENT), Err(PinRefused::TooManyFragments));
    let gone = stand.flight.fragment(lost).map(drop);
    assert_eq!(gone, Err(FragmentNotReady::Unknown));
    stand.flight.collect_now();
    assert!(stand.flight.fragment(mine).is_ok());
    // Лёгкой беде среди одних закреплённых отказано вслух.
    stutter(&stand, 1);
    let status = stand.flight.status();
    assert_eq!(status.refused_fragments, 1);
    assert_eq!(status.last_refusal, Some(PinRefused::TooManyFragments));
}

#[test]
fn a_light_trouble_never_replaces_a_heavy_one() {
    let mut settings = cramped(WhenFull::ReplaceAutomatic);
    settings.triggers.most_fragments = 1;
    let stand = stand(settings.clone());
    stand.writer().event(&CARD_LOST).send();
    stand.flight.collect_now();
    std::thread::sleep(ms(3));
    stutter(&stand, 2);
    let kinds =
        |stand: &Stand| -> Vec<_> { pinned(stand).into_iter().map(|(_, kind)| kind).collect() };
    assert_eq!(kinds(&stand), [TriggerKind::DeviceLost]);
    assert_eq!(stand.flight.status().refused_fragments, 2);

    // Ещё не собранный уступает только тяжёлой беде: ровня не дала бы дожить до конца никому.
    settings.triggers.after = Duration::from_secs(60);
    let stand = common::stand(settings);
    let drift = Value::duration(Duration::from_secs(1));
    stutter(&stand, 1);
    stand.writer().event(&SOUND_DRIFT).value(drift).send();
    stand.flight.collect_now();
    assert_eq!(kinds(&stand), [TriggerKind::LongFrame]);
    stand.writer().event(&CARD_LOST).send();
    stand.flight.collect_now();
    assert_eq!(kinds(&stand), [TriggerKind::DeviceLost]);
}

#[test]
fn a_kept_fragment_stays_and_so_does_everything_when_asked() {
    let stand = stand(cramped(WhenFull::ReplaceAutomatic));
    stutter(&stand, 1);
    let first = pinned(&stand)[0].0;
    assert!(stand.flight.keep(first));
    assert!(!stand.flight.keep(FragmentId(404)));
    stutter(&stand, 5);
    let status = stand.flight.status();
    let kept: Vec<_> = status.fragments.iter().map(|one| one.is_kept).collect();
    assert_eq!(
        (pinned(&stand)[0].0, kept),
        (first, vec![true, false, false])
    );

    let stand = common::stand(cramped(WhenFull::KeepAll));
    stutter(&stand, 1);
    let first = pinned(&stand)[0].0;
    stutter(&stand, 5);
    let status = stand.flight.status();
    assert_eq!(
        (status.replaced_fragments, status.refused_fragments),
        (0, 3)
    );
    assert_eq!(pinned(&stand)[0].0, first);
    assert_eq!(stand.flight.pin(MOMENT), Err(PinRefused::TooManyFragments));
}

/// Память кончается раньше счёта: уступает столько, сколько нужно, а если не хватит всё равно — никто.
#[test]
fn memory_is_freed_only_when_it_is_enough() {
    let mut settings = cramped(WhenFull::ReplaceAutomatic);
    settings.triggers.most_fragments = 100;
    settings.memory.pinned_bytes = 64 << 10;
    settings.memory.fragment_bytes = 64 << 10;
    let stand = stand(settings);
    stutter(&stand, 1);
    let first = pinned(&stand)[0].0;
    // Собранный занимает по числу записей, но новому нужен весь предел.
    stutter(&stand, 1);
    assert_eq!(pinned(&stand).len(), 1);
    assert_ne!(pinned(&stand)[0].0, first);
    let window = Window {
        before: Duration::from_secs(60),
        after: Duration::ZERO,
    };
    let mine = stand.flight.pin(window).unwrap();
    stand.writer().event(&FAILED).send();
    stand.flight.collect_now();
    assert_eq!(pinned(&stand), [(mine, TriggerKind::Manual)]);
    assert_eq!(
        stand.flight.status().last_refusal,
        Some(PinRefused::MemoryIsPinned)
    );
}

/// Ради фрагментов, которые рекордер завёл сам, запись на диск не встаёт.
#[test]
fn automatic_fragments_do_not_stop_the_disk() {
    let record = |when_full: WhenFull| {
        let mut settings = on_disk();
        settings.triggers.when_full = when_full;
        settings.triggers.before = Duration::from_secs(60);
        settings.triggers.after = Duration::from_secs(60);
        settings.disk.quota_bytes = 256 << 10;
        settings.disk.segment_bytes = 64 << 10;
        settings.disk.block_bytes = 4 << 10;
        settings.disk.compression = 0;
        let stand = stand(settings);
        let writer = stand.writer();
        writer.event(&FAILED).send();
        for portion in 0..40 {
            write_steps(&writer, portion * 1000..(portion + 1) * 1000);
            stand.flight.flush(PATIENCE);
        }
        assert!(stand.storages.peak(common::FOLDER) as u64 <= 256 << 10);
        let (story, _) = stand.read_disk();
        let is_told = story
            .losses()
            .iter()
            .any(|loss| loss.reason == LossReason::Removed);
        // Хвостик последней порции влез бы и в остаток полной квоты: свежее — это вся порция.
        let newest: Vec<u64> = (39_000..40_000).collect();
        let is_fresh = steps(&story).ends_with(&newest);
        let is_refused = stand.flight.status().disk.skipped_records > 0;
        (is_refused, is_fresh, is_told)
    };
    let replaced = record(WhenFull::ReplaceAutomatic);
    assert_eq!(replaced, (false, true, true));
    let kept = record(WhenFull::KeepAll);
    assert_eq!(kept, (true, false, false));
}

#[test]
fn time_before_and_after_is_taken_from_the_settings() {
    let story_with = |before: Duration| {
        let mut settings = quiet();
        settings.triggers.before = before;
        let stand = stand(settings);
        let writer = stand.writer();
        write_steps(&writer, 0..1);
        std::thread::sleep(ms(400));
        write_steps(&writer, 1..2);
        writer.event(&FAILED).send();
        stand.flight.collect_now();
        stand.flight.collect_now();
        steps(&stand.flight.fragment(pinned(&stand)[0].0).unwrap())
    };
    assert_eq!(story_with(ms(200)), [1]);
    assert_eq!(story_with(Duration::from_secs(60)), [0, 1]);
}

/// Поток застрял посреди записи: столько, сколько разрешено, его ждут, а потом рассказывают без него.
#[test]
fn a_stuck_writer_is_waited_for_as_long_as_the_settings_say() {
    static STUCK: Label = Label::new(Subsystem::Jobs, Level::Events, "test.stuck");
    let pinned_beside_stuck = |patience: Duration| {
        let mut settings = quiet();
        settings.pace.wait_for_writers = patience;
        let stand = stand(settings);
        let mut told = None;
        stand.writer().stuck_while(&STUCK, || {
            let id = stand.flight.pin(MOMENT).unwrap();
            std::thread::sleep(ms(20));
            stand.flight.collect_now();
            told = Some(stand.flight.fragment(id).map(|story| {
                let losses = story.losses().iter();
                losses.map(|loss| loss.reason).collect::<Vec<_>>()
            }));
        });
        told.unwrap()
    };
    let impatient = pinned_beside_stuck(ms(1));
    assert_eq!(impatient, Ok(vec![LossReason::BeingWritten]));
    let patient = pinned_beside_stuck(Duration::from_secs(60));
    assert_eq!(patient, Err(FragmentNotReady::StillCollecting));
}
