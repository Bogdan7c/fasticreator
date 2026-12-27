//! Что журнал говорит о показе: каждому ответу системы — своя запись, и отказ согласием не назван. Настоящая система
//! показа отказывает редко, поэтому её ответы здесь подставлены.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::journal::tests::listen;
use std::time::Instant;
use trace::{Level, Number, Record};

fn output() -> (Gpu, WindowOutput) {
    Gpu::with_headless_output(Size::new(16, 16), Validation::Strict).unwrap()
}

fn code(record: &Record, value: &str) -> Option<i64> {
    match record.value(value)?.number {
        Number::Whole(number) => Some(number),
        Number::Real(_) => None,
    }
}

/// Имена записей о кадре и код ответа, если он есть.
fn names(records: &[Record]) -> Vec<(&'static str, Option<i64>)> {
    let names = records.iter();
    names
        .map(|one| (one.label.name(), code(one, "answer")))
        .collect()
}

#[test]
fn a_refusal_is_told_as_a_refusal_and_consent_as_consent() {
    let journal = listen(Level::Events);
    let (gpu, mut output) = output();
    let ticket = PresentTicket {
        chain: 1,
        number: 1,
    };
    for (answer, told) in [
        (Ok(false), ("card.present.accepted", None)),
        (Ok(true), ("card.present.accepted", None)),
        (
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR),
            ("card.present.refused", Some(1)),
        ),
        (
            Err(vk::Result::ERROR_SURFACE_LOST_KHR),
            ("card.present.refused", Some(2)),
        ),
    ] {
        let frame = FrameTrace::ordered(None);
        let presented = output.note_answer(answer, ticket, frame).unwrap();
        let is_accepted = presented == Presented::Accepted(ticket);
        assert_eq!(is_accepted, told.1.is_none(), "{answer:?}");
        let known = journal.told_about(frame.frame.unwrap());
        assert_eq!(names(&known), [told], "{answer:?}");
    }

    // Настройка вывода пропала, пока кадр рисовали: до очереди показа он не дошёл, и записано это тем же путём.
    let mut picture = output.acquire().unwrap().unwrap();
    let frame = FrameTrace::ordered(None);
    picture.carry(frame);
    let mut recorder = gpu.recorder().unwrap();
    recorder.clear(picture.texture(), [0.0; 4]);
    let chain = output.chain.take();
    let presented = output.present(recorder, picture, || {}).unwrap();
    assert_eq!(presented, Presented::Outdated);
    output.chain = chain;
    let known = journal.told_about(frame.frame.unwrap());
    let expected = [
        ("card.present.sent", None),
        ("card.present.refused", Some(1)),
    ];
    assert_eq!(names(&known), expected);
}

#[test]
fn every_fate_has_its_own_record_and_waiting_has_none() {
    let journal = listen(Level::Events);
    for (fate, told) in [
        (FrameFate::Queued, None),
        (FrameFate::Completed, Some("card.present.passed")),
        (FrameFate::Dropped, Some("card.present.dropped")),
        (FrameFate::Unknown, Some("card.present.unknown")),
    ] {
        let frame = FrameTrace::ordered(None);
        journal::present_ended(frame, fate);
        let known = journal.told_about(frame.frame.unwrap());
        let known: Vec<_> = known.iter().map(|one| one.label.name()).collect();
        assert_eq!(known, Vec::from_iter(told), "{fate:?}");
    }
}

/// Окно, которое не дождалось картинки, не записано как дождавшееся.
#[test]
fn waiting_for_a_window_picture_ends_with_what_really_happened() {
    let journal = listen(Level::Telemetry);
    let answers = || -> Vec<Option<i64>> {
        let told = journal.told(&journal::WINDOW_WAIT);
        let begun = told.iter().filter(|one| one.phase == trace::Phase::Begin);
        begun.map(|one| code(one, "answer")).collect()
    };
    let (_gpu, mut output) = output();
    let already = answers().len();
    let picture = output.acquire().unwrap().unwrap();
    assert_eq!(answers()[already..], [Some(1)]);
    drop(picture);
    let already = answers().len();
    let lost = || GpuError::Lost("проверка".into());
    for answer in [
        Ok(Err(NoFrame::Empty)),
        Ok(Err(NoFrame::Timeout)),
        Ok(Err(NoFrame::Outdated)),
        Ok(Err(NoFrame::SurfaceLost)),
        Err(lost()),
    ] {
        journal::window_waited(&answer, Instant::now());
    }
    assert_eq!(answers()[already..], [2, 3, 4, 5, 6].map(Some));
}
