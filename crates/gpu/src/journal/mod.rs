//! Что видеокарта пишет в общий журнал: отправки, очередь, проходы, ожидания, копии, показ и отказы.
//!
//! Связь с кадром несёт сам [`Gpu`]: копия, полученная от [`Gpu::working_for`], знает, ради чего работает, и всё
//! записанное через неё ссылается на этот кадр. Кто цели не назвал, у того она неизвестна.
//!
//! Метки открыты: владелец чёрного ящика по ним решает, что считать бедой. Смысл, уровни и единицы каждой
//! перечислены в `docs/core/events.md`.
mod clock;
mod names;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use clock::{CardTime, JournalClock, Sight};
pub(crate) use names::pass_number;
pub use names::{PassName, pass_names};

use crate::{
    clock::TickScale,
    error::{GpuError, GpuFault, Result},
    lane::Lane,
    memory::{Allowance, Purpose},
    queue::{Gpu, Readiness, Submission},
    timing::Whole,
    transfers::{Transfer, TransferDirection},
    window::{FrameFate, NoFrame, Presented, WindowFrame},
};
use std::time::Instant;
use trace::{Causes, FrameTrace, Label, Level, SubmissionId, Subsystem, Value};

/// Процессор отдаёт запись драйверу. Сюда входит и ожидание соседей по полосе, и место в очереди драйвера.
pub static SUBMIT: Label = Label::new(Subsystem::Card, Level::Telemetry, "card.submit")
    .with_values(&["lane", "in_flight"]);
/// Отправка принята, а видеокарта занята другим. Причины — те, кто стоял впереди.
pub static QUEUED: Label =
    Label::new(Subsystem::Card, Level::Telemetry, "card.queued").with_values(&["lane"]);
/// Один проход на часах видеокарты.
pub static PASS: Label =
    Label::new(Subsystem::Card, Level::Telemetry, "card.pass").with_values(&["place", "pass"]);
/// То же для звука. Чтение отметок времени может задержать его поток, поэтому только по особой просьбе.
pub static SOUND_PASS: Label =
    Label::new(Subsystem::Card, Level::Trace, "card.sound_pass").with_values(&["place", "pass"]);
/// Работа, которую никто не подписал: между проходами своей отправки, до первого или после последнего. Чья она, видно
/// только по самой отправке.
pub static UNNAMED: Label = Label::new(Subsystem::Card, Level::Telemetry, "card.unnamed");
/// Проходы, время которых узнать не удалось.
pub static UNMEASURED: Label =
    Label::new(Subsystem::Card, Level::Telemetry, "card.unmeasured").with_values(&["passes"]);
pub static FINISHED: Label =
    Label::new(Subsystem::Card, Level::Telemetry, "card.finished").with_values(&["known_by"]);
/// Процессор стоит и ждёт видеокарту.
pub static WAIT: Label =
    Label::new(Subsystem::Card, Level::Telemetry, "card.wait").with_values(&["lane", "answer"]);
/// Чтение отметок времени: некоторые драйверы заставляют в нём ждать всю очередь.
pub static READ_MARKS: Label = Label::new(Subsystem::Card, Level::Telemetry, "card.read_marks");
pub static COPIED: Label = Label::new(Subsystem::Card, Level::Telemetry, "card.copied")
    .with_values(&["to_card", "from_card", "within_card", "copies"]);
/// Сборка шейдера драйвером.
pub static PIPELINE: Label =
    Label::new(Subsystem::Card, Level::Telemetry, "card.pipeline").with_values(&["pass"]);
pub static REFUSED: Label =
    Label::new(Subsystem::Card, Level::Events, "card.refused").with_values(&["fault", "lane"]);
pub static LOST: Label = Label::new(Subsystem::Card, Level::Events, "card.lost");
pub static EXHAUSTED: Label = Label::new(Subsystem::Memory, Level::Events, "memory.exhausted")
    .with_values(&["purpose", "wanted", "taken"]);
/// Какая доля дозволенной видеопамяти занята. Пишется, когда занятое заметно изменилось, а не при каждом выделении.
pub static FILLED: Label = Label::new(Subsystem::Memory, Level::Events, "memory.filled")
    .with_values(&["share", "used", "budget"]);
pub static EVICTED: Label = Label::new(Subsystem::Memory, Level::Telemetry, "memory.evicted")
    .with_values(&["wanted", "released"]);
/// Окно ждёт свободную картинку у системы показа.
pub static WINDOW_WAIT: Label =
    Label::new(Subsystem::Card, Level::Telemetry, "card.window_wait").with_values(&["answer"]);
/// Кадр окна отдан видеокарте. Очередь показа о нём ещё не знает.
pub static PRESENT_SENT: Label = Label::new(Subsystem::Card, Level::Events, "card.present.sent");
/// Очередь показа приняла кадр. На экране его ещё не было.
pub static PRESENT_ACCEPTED: Label =
    Label::new(Subsystem::Card, Level::Events, "card.present.accepted");
/// Очередь показа отказалась от кадра: на экран он не попадёт.
pub static PRESENT_REFUSED: Label =
    Label::new(Subsystem::Card, Level::Events, "card.present.refused").with_values(&["answer"]);
/// Система показа прошла этот кадр. Увидел ли его человек, Vulkan не говорит.
pub static PRESENT_PASSED: Label =
    Label::new(Subsystem::Card, Level::Events, "card.present.passed");
/// Система показа выбросила принятый кадр.
pub static PRESENT_DROPPED: Label =
    Label::new(Subsystem::Card, Level::Events, "card.present.dropped");
/// Что стало с принятым кадром, узнать нельзя.
pub static PRESENT_UNKNOWN: Label =
    Label::new(Subsystem::Card, Level::Events, "card.present.unknown");

/// Заносит метки в общий список заранее: первая запись новой метки может подождать соседа, а звуку ждать нельзя.
pub fn declare() {
    trace::declare(&[
        &SUBMIT,
        &QUEUED,
        &PASS,
        &SOUND_PASS,
        &UNNAMED,
        &UNMEASURED,
        &FINISHED,
        &WAIT,
        &READ_MARKS,
        &COPIED,
        &PIPELINE,
        &REFUSED,
        &LOST,
        &EXHAUSTED,
        &FILLED,
        &EVICTED,
        &WINDOW_WAIT,
        &PRESENT_SENT,
        &PRESENT_ACCEPTED,
        &PRESENT_REFUSED,
        &PRESENT_PASSED,
        &PRESENT_DROPPED,
        &PRESENT_UNKNOWN,
    ]);
}

/// Который сейчас час, если отрезок с такой меткой пишут. Часы без надобности не спрашивают.
pub(crate) fn began(label: &'static Label) -> Option<Instant> {
    trace::is_recorded(label).then(Instant::now)
}

fn number(count: usize) -> Value {
    Value::count(u64::try_from(count).unwrap_or(u64::MAX))
}

const fn lane_code(lane: Lane) -> Value {
    Value::code(match lane {
        Lane::Picture => 1,
        Lane::Background => 2,
        Lane::Sound => 3,
    })
}

/// Вид отказа числом. Числа не переставляют: по ним читают и старые записи.
pub const fn fault_number(fault: GpuFault) -> i64 {
    match fault {
        GpuFault::Unavailable => 1,
        GpuFault::Lost => 2,
        GpuFault::OutOfMemory => 3,
        GpuFault::Timeout => 4,
        GpuFault::Shader => 5,
        GpuFault::Other => 6,
    }
}

/// Нужны ли журналу проходы этой полосы.
pub(crate) fn measures(lane: Lane) -> bool {
    trace::is_recorded(pass_label(lane))
}

const fn pass_label(lane: Lane) -> &'static Label {
    match lane {
        Lane::Picture | Lane::Background => &PASS,
        Lane::Sound => &SOUND_PASS,
    }
}

/// Отправка в пути: всё, что о ней понадобится, когда она закончится.
#[derive(Clone, Copy)]
pub(crate) struct Flight {
    pub(crate) id: SubmissionId,
    pub(crate) lane: Lane,
    /// Когда драйвер её принял.
    pub(crate) accepted: Instant,
    /// Кто стоял впереди неё.
    pub(crate) ahead: Causes,
}

/// Чем занята отправка и сколько их в полосе вместе с ней.
pub(crate) fn submitted(flight: &Flight, purpose: FrameTrace, from: Instant, in_flight: usize) {
    trace::event(&SUBMIT)
        .about(flight.id)
        .about(purpose.work)
        .caused_by(purpose.frame)
        .value(lane_code(flight.lane))
        .value(number(in_flight))
        .span(from, flight.accepted);
}

pub(crate) fn copied(id: SubmissionId, transfers: &[Transfer]) {
    if transfers.is_empty() || !trace::is_recorded(&COPIED) {
        return;
    }
    let bytes = |direction: TransferDirection| {
        let moved = transfers.iter();
        let moved = moved.filter(|transfer| transfer.direction == direction);
        Value::bytes(moved.map(|transfer| transfer.bytes).sum())
    };
    let mut record = trace::event(&COPIED);
    let mut record = record.about(id);
    for direction in TransferDirection::ALL {
        record = record.value(bytes(direction));
    }
    record.value(number(transfers.len())).sample();
}

/// Время одного прохода, как его прочитали у видеокарты.
#[derive(Clone, Copy)]
pub(crate) struct PassMarks {
    pub(crate) place: u32,
    pub(crate) pass: i64,
    pub(crate) begin: u64,
    pub(crate) end: u64,
}

/// Во сколько раз работа без подписи может быть короче всей отправки и ещё попадёт в записи. Мельче — барьеры и
/// заливки между проходами: держать отправку они не могли, а записей прибавили бы больше, чем сами проходы. Человеку
/// выбирать нечего: это граница между делом и промежутком, а не подробность журнала.
const SMALLEST_UNNAMED_SHARE: i64 = 20;

/// Проходы законченной отправки: сколько она ждала, что считала и когда закончила.
pub(crate) struct PassWriter<'a> {
    pub(crate) flight: &'a Flight,
    pub(crate) scale: TickScale,
    pub(crate) time: CardTime,
    /// Края самой отправки.
    pub(crate) whole: Whole,
}

impl PassWriter<'_> {
    /// Видеокарта взялась за отправку не сразу.
    pub(crate) fn queued(&self) {
        trace::event(&QUEUED)
            .about(self.flight.id)
            .caused_by_all(&self.flight.ahead)
            .value(lane_code(self.flight.lane))
            .span(
                self.flight.accepted,
                self.time.stamp(self.scale, self.whole.begin),
            );
    }

    /// Между этими тактами не шёл ни один подписанный проход, а видеокарта была занята.
    pub(crate) fn unnamed(&self, from: u64, until: u64) {
        let whole = self.scale.distance(self.whole.begin, self.whole.end);
        let lasted = self.scale.distance(from, until);
        if lasted <= 0 || lasted < whole / SMALLEST_UNNAMED_SHARE {
            return;
        }
        trace::event(&UNNAMED).about(self.flight.id).span(
            self.time.stamp(self.scale, from),
            self.time.stamp(self.scale, until),
        );
    }

    pub(crate) fn pass(&self, marks: PassMarks) {
        trace::event(pass_label(self.flight.lane))
            .about(self.flight.id)
            .value(Value::count(marks.place.into()))
            .value(Value::code(marks.pass))
            .span(
                self.time.stamp(self.scale, marks.begin),
                self.time.stamp(self.scale, marks.end),
            );
    }

    pub(crate) fn finished(&self) {
        trace::event(&FINISHED)
            .about(self.flight.id)
            .at(self.time.stamp(self.scale, self.whole.end))
            .value(Value::code(KNOWN_BY_CARD))
            .send();
    }
}

/// Конец назвали часы видеокарты.
const KNOWN_BY_CARD: i64 = 1;
/// Конец заметил процессор: на самом деле он был раньше.
const NOTICED_LATER: i64 = 2;

/// Отправка закончена, а когда именно, видеокарта не сказала.
pub(crate) fn noticed_finished(id: SubmissionId) {
    trace::event(&FINISHED)
        .about(id)
        .value(Value::code(NOTICED_LATER))
        .send();
}

pub(crate) fn unmeasured(id: SubmissionId, passes: u32) {
    if passes > 0 {
        trace::event(&UNMEASURED)
            .about(id)
            .value(Value::count(passes.into()))
            .send();
    }
}

/// Процессор дождался отправки или своего срока.
pub(crate) fn waited(gpu: &Gpu, submission: Submission, from: Instant, answer: &Result<Readiness>) {
    let answer = match answer {
        Ok(Readiness::Ready) => 1,
        Ok(Readiness::Late) => 2,
        Err(_) => 3,
    };
    trace::event(&WAIT)
        .about(gpu.purpose().work)
        .caused_by(gpu.numbered(submission))
        .value(lane_code(submission.lane()))
        .value(Value::code(answer))
        .span(from, Instant::now());
}

pub(crate) fn built(purpose: FrameTrace, label: &str, from: Instant) {
    trace::event(&PIPELINE)
        .about(purpose.work)
        .value(Value::code(pass_number(label)))
        .span(from, Instant::now());
}

/// `lane` — `None`, если до отправки дело не дошло: драйвер не принял сам шейдер.
pub(crate) fn refused(purpose: FrameTrace, error: &GpuError, lane: Option<Lane>) {
    let mut record = trace::event(&REFUSED);
    let mut record = record
        .caused_by(purpose.purpose())
        .value(Value::code(fault_number(error.fault())));
    if let Some(lane) = lane {
        record = record.value(lane_code(lane));
    }
    record.send();
}

pub(crate) fn lost(purpose: FrameTrace) {
    trace::event(&LOST).caused_by(purpose.purpose()).send();
}

/// Памяти не хватило даже после того, как запасы подвинулись. `taken` — сколько уже занимает сама программа.
pub(crate) fn exhausted(purpose: Option<Purpose>, wanted: u64, taken: u64) {
    // Ноль — память готовили под работу, назначение которой ещё не названо.
    let purpose = purpose.map_or(0, |purpose| purpose as i64 + 1);
    trace::event(&EXHAUSTED)
        .value(Value::code(purpose))
        .value(Value::bytes(wanted))
        .value(Value::bytes(taken))
        .send();
}

pub(crate) fn filled(allowance: Allowance) {
    let Some(share) = allowance.share() else {
        return;
    };
    trace::event(&FILLED)
        .value(Value::ratio(share))
        .value(Value::bytes(allowance.used))
        .value(Value::bytes(allowance.budget))
        .send();
}

pub(crate) fn evicted(wanted: u64, released: u64) {
    if released > 0 {
        trace::event(&EVICTED)
            .value(Value::bytes(wanted))
            .value(Value::bytes(released))
            .send();
    }
}

pub(crate) fn window_waited(
    answer: &Result<std::result::Result<WindowFrame, NoFrame>>,
    from: Instant,
) {
    let answer = match answer {
        Ok(Ok(_)) => 1,
        Ok(Err(NoFrame::Empty)) => 2,
        Ok(Err(NoFrame::Timeout)) => 3,
        Ok(Err(NoFrame::Outdated)) => 4,
        Ok(Err(NoFrame::SurfaceLost)) => 5,
        Err(_) => 6,
    };
    trace::event(&WINDOW_WAIT)
        .value(Value::code(answer))
        .span(from, Instant::now());
}

/// Окно без нового кадра монтажа сюда не пишет: его кадры рассказали бы только о себе.
pub(crate) fn present_sent(frame: FrameTrace, submission: SubmissionId) {
    if frame.frame.is_some() {
        trace::event(&PRESENT_SENT)
            .about(frame.frame)
            .caused_by(submission)
            .send();
    }
}

pub(crate) fn present_answered(frame: FrameTrace, answer: Presented) {
    let refusal = match answer {
        Presented::Accepted(_) => None,
        Presented::Outdated => Some(1),
        Presented::SurfaceLost => Some(2),
    };
    if frame.frame.is_none() {
        return;
    }
    match refusal {
        None => trace::event(&PRESENT_ACCEPTED).about(frame.frame).send(),
        Some(code) => trace::event(&PRESENT_REFUSED)
            .about(frame.frame)
            .value(Value::code(code))
            .send(),
    };
}

/// Чем кончилось ожидание в очереди показа. Кадр, который ещё ждёт, сюда не приходит.
pub(crate) fn present_ended(frame: FrameTrace, fate: FrameFate) {
    let label = match fate {
        FrameFate::Queued => return,
        FrameFate::Completed => &PRESENT_PASSED,
        FrameFate::Dropped => &PRESENT_DROPPED,
        FrameFate::Unknown => &PRESENT_UNKNOWN,
    };
    trace::event(label).about(frame.frame).send();
}
