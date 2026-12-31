//! Поток звука: куски сведения, их части, недосып карты, её потеря и возврат, прыжки часов.
//!
//! Вызов звуковой карты сюда не пишет. Он только считает атомиками, а рассказывает о сосчитанном поток звука, который
//! заглядывает в счётчики после каждого куска и не реже ста раз в секунду.
use super::{Part, absence, signed};
use crate::{audio::CardReport, timeline::AudioFormat};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use trace::{EventId, FrameTrace, JobId, Label, Level, PlanId, Span, Subsystem, ThisThread, Value};

/// Один кусок сведения. `buffered` — сколько отсчётов оставалось у карты, когда за него взялись.
pub static BLOCK: Label =
    Label::new(Subsystem::Sound, Level::Telemetry, "sound.block").with_values(&["buffered"]);
/// Звук одного клипа внутри куска: чтение файла, скорость, эффекты и громкость.
pub static SOUND_CLIP: Label =
    Label::new(Subsystem::Sound, Level::Telemetry, "sound.clip").with_values(&["clip"]);
/// Кусок готовился дольше, чем звучит: запас карты убывает.
pub static SOUND_LATE: Label =
    Label::new(Subsystem::Sound, Level::Events, "sound.late").with_values(&["took", "lasts"]);
/// Поток звука не сводил: спал между досыпаниями, ждал замка, открывал карту или ему не дали процессор. Пишется, только
/// если за это время карта осталась без звука.
pub static SOUND_AWAY: Label = Label::new(Subsystem::Sound, Level::Telemetry, "sound.thread_away");
/// Карта просила звук, а его не было: столько отсчётов прозвучало тишиной. Причины — всё, чем поток звука был занят с
/// прошлого куска: и то, что он не сводил, и кусок, который он готовил.
pub static STARVED: Label =
    Label::new(Subsystem::Sound, Level::Events, "sound.starved").with_values(&["frames", "times"]);
/// Первый кусок, сведённый по этому плану монтажа, отдан в запас звуковой карты: отсюда правка пойдёт в звук, как только карта
/// доиграет уже отданное. Один раз на план. Услышал ли его человек, не знает никто.
pub static SOUND_HANDED: Label = Label::new(Subsystem::Sound, Level::Events, "sound.handed");
/// О пропуске сообщила сама карта.
pub static XRUN: Label =
    Label::new(Subsystem::Sound, Level::Events, "sound.xrun").with_values(&["times"]);
pub static CARD_OPENED: Label =
    Label::new(Subsystem::Sound, Level::Events, "sound.card.opened").with_values(&["rate"]);
/// Звука не будет, пока карту не откроют снова.
pub static CARD_LOST: Label =
    Label::new(Subsystem::Sound, Level::Events, "sound.card.lost").with_values(&["why"]);
/// Пропавшая посреди игры карта снова играет.
pub static CARD_RETURNED: Label =
    Label::new(Subsystem::Sound, Level::Events, "sound.card.returned");
/// Система сама увела звук на другое устройство.
pub static CARD_REROUTED: Label =
    Label::new(Subsystem::Sound, Level::Events, "sound.card.rerouted").with_values(&["times"]);
/// Система не дала потоку карты старшинства: пропуски вероятнее.
pub static REALTIME_DENIED: Label = Label::new(
    Subsystem::Sound,
    Level::Events,
    "sound.card.realtime_denied",
);
/// Часы звука переставлены разом, а с ними и картинка. Больше нуля — время отступило назад.
pub static CLOCK_JUMPED: Label = Label::new(
    Subsystem::Synchronization,
    Level::Events,
    "synchronization.clock_jumped",
)
.with_values(&["by"]);

/// Почему звук остался без карты. Числа не переставляют: по ним читают и старые записи.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WhyLost {
    /// Сообщила об ошибке.
    Failed = 1,
    /// Молча перестала просить звук.
    Silent = 2,
    /// Не открылась.
    NotOpened = 3,
    /// Карта ни при чём: не вышло свести сам звук.
    NotMixed = 4,
}

/// Работа, внутри которой сейчас сводят звук. Одна на всё сведение: копии достаются клипам и вложенным монтажам, а
/// пишут все о том, что идёт прямо сейчас.
#[derive(Clone, Debug, Default)]
pub(crate) struct CurrentWork(Rc<Cell<Option<JobId>>>);

impl CurrentWork {
    pub(crate) fn set(&self, work: Option<JobId>) {
        self.0.set(work);
    }

    /// Для видеокарты: всё, что граф отправит и чего дождётся, относится к этой работе.
    pub(crate) fn trace(&self) -> FrameTrace {
        FrameTrace::of_work(self.0.get())
    }

    /// Начинает звук клипа. Пока ответ жив, вложенное пишет уже о нём: иначе время составного клипа засчиталось бы и
    /// ему, и его содержимому.
    pub(crate) fn enter_clip(&self, clip: u64) -> Option<InsideClip> {
        trace::is_recorded(&SOUND_CLIP).then(|| {
            let part = Part::of_clip(&SOUND_CLIP, self.trace(), &[clip]);
            InsideClip {
                outer: self.0.replace(part.inside.work),
                work: self.clone(),
                _part: part,
            }
        })
    }
}

/// Идущий звук клипа: заканчивается вместе со значением.
pub(crate) struct InsideClip {
    outer: Option<JobId>,
    work: CurrentWork,
    _part: Part,
}

impl Drop for InsideClip {
    fn drop(&mut self) {
        self.work.set(self.outer);
    }
}

/// Кусок, который сводят прямо сейчас.
pub(crate) struct BlockStory {
    began: Instant,
    span: Span<ThisThread>,
    /// О нём пишут части куска.
    pub(crate) inside: Option<JobId>,
}

impl BlockStory {
    /// `None` — ни куски, ни опоздания никому не нужны.
    pub(crate) fn begin(buffered: usize) -> Option<Self> {
        if !trace::is_recorded(&SOUND_LATE) {
            return None;
        }
        let inside = trace::is_recorded(&BLOCK).then(JobId::fresh);
        let frames = i64::try_from(buffered).unwrap_or(i64::MAX);
        Some(Self {
            began: Instant::now(),
            span: trace::event(&BLOCK)
                .about(inside)
                .caused_by(inside)
                .value(Value::audio_frames(frames))
                .start(),
            inside,
        })
    }

    pub(crate) fn end(self) -> DoneBlock {
        let number = self.span.id();
        self.span.end();
        DoneBlock {
            number,
            began: self.began,
            took: self.began.elapsed(),
        }
    }
}

/// Сведённый кусок.
#[derive(Clone, Copy)]
pub(crate) struct DoneBlock {
    /// Годится причиной того, что случилось, пока кусок готовили.
    number: Option<EventId>,
    began: Instant,
    took: Duration,
}

impl DoneBlock {
    /// Игра идёт, а кусок прозвучит `lasts`: готовить его дольше — значит проедать запас карты.
    pub(crate) fn check(self, lasts: Duration) {
        if self.took > lasts {
            trace::event(&SOUND_LATE)
                .caused_by(self.number)
                .value(Value::duration(self.took))
                .value(Value::duration(lasts))
                .send();
        }
    }
}

/// Помнит счётчики карты и рассказывает о том, что в них прибавилось.
#[derive(Default)]
pub(crate) struct SoundWatch {
    seen: CardReport,
    /// Когда смотрели в прошлый раз. `None` — ещё не смотрели или длительностей не пишут.
    looked: Option<Instant>,
    clock_jumps: u64,
}

impl SoundWatch {
    /// `block` — кусок, который готовили перед этим взглядом. Остальное время с прошлого взгляда поток не сводил, и
    /// тишина в нём — вина не куска.
    pub(crate) fn look(&mut self, report: CardReport, block: Option<DoneBlock>) {
        let now = trace::is_recorded(&SOUND_AWAY).then(Instant::now);
        let looked = std::mem::replace(&mut self.looked, now);
        let before = std::mem::replace(&mut self.seen, report);
        let news =
            |counted: fn(&CardReport) -> u64| counted(&report).saturating_sub(counted(&before));
        let starved = news(|report| report.shortages);
        if starved > 0 {
            let missing = news(|report| report.missing_frames);
            let until = block.map(|block| block.began).or(now);
            let away = looked.zip(until);
            let away = away.and_then(|(from, until)| absence(&SOUND_AWAY, from, until, None));
            trace::event(&STARVED)
                .caused_by(away)
                .caused_by(block.and_then(|block| block.number))
                .value(Value::audio_frames(
                    i64::try_from(missing).unwrap_or(i64::MAX),
                ))
                .value(Value::count(starved))
                .send();
        }
        for (label, times) in [
            (&XRUN, news(|report| report.xruns)),
            (&CARD_REROUTED, news(|report| report.reroutes)),
        ] {
            if times > 0 {
                trace::event(label).value(Value::count(times)).send();
            }
        }
        if report.is_realtime_denied && !before.is_realtime_denied {
            trace::event(&REALTIME_DENIED).send();
        }
    }

    /// Первый взгляд нового запуска. До него поток звука мог и отдыхать на паузе, поэтому тишину, о которой ещё не
    /// рассказали, его отсутствием не объясняют.
    pub(crate) fn look_after_rest(&mut self, report: CardReport) {
        self.looked = None;
        self.look(report, None);
    }

    /// Часы открытой сейчас карты: сколько раз их переставляли и на сколько в последний раз, в наносекундах.
    pub(crate) fn look_at_clock(&mut self, jumps: u64, last: i64) {
        if jumps > self.clock_jumps {
            trace::event(&CLOCK_JUMPED).value(signed(last)).send();
        }
        self.clock_jumps = jumps;
    }

    /// У новой карты часы свои.
    pub(crate) fn forget_clock(&mut self) {
        self.clock_jumps = 0;
    }
}

pub(crate) fn sound_handed(plan: PlanId) {
    trace::event(&SOUND_HANDED).about(plan).send();
}

pub(crate) fn card_opened(format: AudioFormat) {
    trace::event(&CARD_OPENED)
        .value(Value::hertz(format.sample_rate.into()))
        .send();
}

pub(crate) fn card_lost(why: WhyLost) {
    trace::event(&CARD_LOST)
        .value(Value::code(why as i64))
        .send();
}

pub(crate) fn card_returned() {
    trace::event(&CARD_RETURNED).send();
}
