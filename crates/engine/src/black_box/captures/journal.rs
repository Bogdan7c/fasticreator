//! Что съёмка пишет в общий журнал.
use super::Refusal;
use recorder::CapturePoint;
use trace::{FrameTrace, Label, Level, Subsystem, Value};

/// Кадр или звук снят и лежит рядом с записями происшествия.
pub static TAKEN: Label =
    Label::new(Subsystem::Tools, Level::Events, "capture.taken").with_values(&["point", "bytes"]);
/// Снять не вышло. Кадр и звук от этого не ждали.
pub static REFUSED: Label =
    Label::new(Subsystem::Tools, Level::Events, "capture.refused").with_values(&["point", "why"]);

pub(super) fn taken(point: CapturePoint, bytes: u64, frame: FrameTrace) {
    trace::event(&TAKEN)
        .caused_by(frame.frame)
        .value(Value::code(number_of(point)))
        .value(Value::bytes(bytes))
        .send();
}

pub(super) fn refused(point: CapturePoint, why: Refusal, frame: FrameTrace) {
    trace::event(&REFUSED)
        .caused_by(frame.frame)
        .value(Value::code(number_of(point)))
        .value(Value::code(why as i64))
        .send();
}

/// Числа не переставляют: по ним читают и старые записи.
const fn number_of(point: CapturePoint) -> i64 {
    match point {
        CapturePoint::Source => 1,
        CapturePoint::Clip => 2,
        CapturePoint::Mask => 3,
        CapturePoint::Matter => 4,
        CapturePoint::Frame => 5,
        CapturePoint::Sound => 6,
    }
}
