//! Общий журнал программы. Один на процесс, чтобы любой слой писал в него, ничего не получая сверху.
use crate::{
    ids::{EventId, ThreadNumber},
    label::Label,
    record::RawRecord,
    recorder::Recorder,
    refusals::{Refusals, RefusedPlace},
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
    /// `None` — поток ещё ничего не писал.
    static SEAT: RefCell<Option<Seat>> = const { RefCell::new(None) };
}

/// Место потока в общем журнале.
enum Seat {
    /// Свободных колец не было. Искать снова есть смысл, только когда счёт освобождений изменится.
    Waiting {
        thread: ThreadNumber,
        /// Где считают то, что поток не смог записать.
        refused: RefusedPlace,
        releases: u64,
    },
    Taken(Writer),
}

impl Seat {
    /// Первое место потока.
    fn first(recorder: &Recorder) -> Self {
        let lanes = recorder.lanes();
        let thread = lanes.number_thread();
        Self::find(recorder, thread, || lanes.refusals().claim(thread))
    }

    fn find(
        recorder: &Recorder,
        thread: ThreadNumber,
        refused: impl FnOnce() -> RefusedPlace,
    ) -> Self {
        // Счёт снимается до поиска: освобождённое во время него найдётся в следующий раз.
        let releases = recorder.lanes().releases();
        match Writer::take(recorder, thread, ROLE.get()) {
            Some(writer) => Self::Taken(writer),
            None => Self::Waiting {
                thread,
                refused: refused(),
                releases,
            },
        }
    }

    /// Своё кольцо, а если его всё ещё нет — где считать потерю.
    fn writer(&mut self, recorder: &Recorder) -> Result<&Writer, RefusedPlace> {
        if let Self::Waiting {
            thread,
            refused,
            releases,
        } = *self
            && releases != recorder.lanes().releases()
        {
            *self = Self::find(recorder, thread, || refused);
        }
        match self {
            Self::Taken(writer) => Ok(writer),
            Self::Waiting { refused, .. } => Err(*refused),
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
        let recorder = self.0;
        let written = SEAT.try_with(|seat| {
            let mut seat = seat.try_borrow_mut().ok()?;
            let seat = seat.get_or_insert_with(|| Seat::first(recorder));
            Some(seat.writer(recorder).map(|writer| {
                writer.name(ROLE.get());
                writer.write(record)
            }))
        });
        // Поток может уже заканчиваться, а сама запись — прийти из распределителя памяти, пока кольцо
        // занимают. Места потока тогда не узнать, но потеря всё равно посчитана.
        let refused = match written.ok().flatten() {
            Some(Ok(event)) => return Some(event),
            Some(Err(refused)) => refused,
            None => Refusals::NAMELESS,
        };
        recorder.count_refused(refused, ROLE.get());
        None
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
