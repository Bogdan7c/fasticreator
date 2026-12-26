//! Общий журнал программы. Один на процесс, чтобы любой слой писал в него, ничего не получая сверху.
use crate::{
    ids::EventId,
    label::Label,
    record::RawRecord,
    recorder::Recorder,
    writer::{Destination, Event, Writer, sealed::Put},
};
use std::{
    cell::{Cell, RefCell},
    fmt,
    sync::OnceLock,
};

static RECORDER: OnceLock<Recorder> = OnceLock::new();

thread_local! {
    // Отдельно от кольца и без деструктора: назваться поток может и при выключенном журнале, ничего не
    // занимая.
    static ROLE: Cell<Option<&'static Label>> = const { Cell::new(None) };
    static SEAT: RefCell<Seat> = const { RefCell::new(Seat::Vacant) };
}

/// Место потока в общем журнале.
enum Seat {
    Vacant,
    /// Свободных колец не было. Искать снова есть смысл, только когда счёт освобождений изменится.
    Waiting {
        releases: u64,
    },
    Taken(Writer),
}

impl Seat {
    fn writer(&mut self, recorder: &Recorder) -> Option<&Writer> {
        let is_waiting = |seen| recorder.lanes().releases() == seen;
        match self {
            Self::Waiting { releases } if is_waiting(*releases) => return None,
            Self::Vacant | Self::Waiting { .. } => {
                // Счёт снимается до поиска: освобождённое во время него найдётся в следующий раз.
                let releases = recorder.lanes().releases();
                *self = match Writer::take(recorder, ROLE.get()) {
                    Some(writer) => Self::Taken(writer),
                    None => Self::Waiting { releases },
                };
            }
            Self::Taken(_) => {}
        }
        match self {
            Self::Taken(writer) => Some(writer),
            Self::Vacant | Self::Waiting { .. } => None,
        }
    }
}

/// Кольцо того потока, который пишет. Первая запись потока занимает для него кольцо.
#[derive(Clone, Copy)]
pub struct ThisThread(&'static Recorder);

impl Put for ThisThread {
    fn recorder(&self) -> &Recorder {
        self.0
    }

    fn put(self, record: &mut RawRecord) -> Option<EventId> {
        // Поток может уже заканчиваться, а сама запись — прийти из распределителя памяти, пока кольцо
        // занимают. Писать тогда некуда, и это такая же посчитанная потеря.
        let written = SEAT.try_with(|seat| {
            let mut seat = seat.try_borrow_mut().ok()?;
            let writer = seat.writer(self.0)?;
            writer.name(ROLE.get());
            Some(writer.write(record))
        });
        let event = written.ok().flatten();
        if event.is_none() {
            self.0.count_unplaced();
        }
        event
    }
}

impl Destination for ThisThread {}

/// Общий журнал уже есть, второго не бывает.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlreadyInstalled;

impl fmt::Display for AlreadyInstalled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("общий журнал программы уже задан")
    }
}

impl std::error::Error for AlreadyInstalled {}

/// Делает журнал общим. До этого [`event`] ничего не пишет.
pub fn install(recorder: Recorder) -> Result<(), AlreadyInstalled> {
    RECORDER.set(recorder).map_err(|_| AlreadyInstalled)
}

/// Общий журнал, если он задан.
pub fn installed() -> Option<&'static Recorder> {
    RECORDER.get()
}

/// Новое событие в кольцо нынешнего потока.
#[inline]
pub fn event(label: &'static Label) -> Event<ThisThread> {
    let recorder = RECORDER.get().filter(|recorder| recorder.admits(label));
    Event::new(label, recorder.map(ThisThread))
}

/// Попадёт ли метка в общий журнал: нужно, только если числа для записи дорого считать.
#[inline]
pub fn is_recorded(label: &'static Label) -> bool {
    RECORDER
        .get()
        .is_some_and(|recorder| recorder.admits(label))
}

/// Называет роль нынешнего потока. Зовут в его начале, до первой записи.
pub fn name_thread(role: &'static Label) {
    ROLE.set(Some(role));
}
