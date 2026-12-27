//! Как событие попадает в журнал: сборка записи на стеке и одна укладка в кольцо.
use crate::{
    clock::When,
    ids::{EventId, Reference, ThreadNumber},
    journey::Causes,
    label::Label,
    lane::Tenure,
    record::{Phase, RawRecord, Role},
    recorder::Recorder,
    value::Value,
};
use std::cell::Cell;

/// Своё кольцо одного пишущего. Его можно передать другому потоку, но не делить: на одно кольцо пишет один.
///
/// ```compile_fail
/// fn shared_between_threads<T: Sync>() {}
/// shared_between_threads::<trace::Writer>();
/// ```
pub struct Writer {
    recorder: Recorder,
    tenure: Tenure,
    /// `Cell` заодно запрещает делить пишущего между потоками: на этом держится целость кольца.
    role: Cell<Option<&'static Label>>,
}

impl Writer {
    pub(crate) fn take(
        recorder: &Recorder,
        thread: ThreadNumber,
        role: Option<&'static Label>,
    ) -> Option<Self> {
        Some(Self {
            tenure: recorder.lanes().take(thread, role, || recorder.now())?,
            recorder: recorder.clone(),
            role: Cell::new(role),
        })
    }

    pub fn thread(&self) -> ThreadNumber {
        self.tenure.thread()
    }

    /// То же, что [`event`](crate::event), но в это кольцо.
    pub fn event(&self, label: &'static Label) -> Event<&Self> {
        Event::new(label, self.recorder.admits(label).then_some(self))
    }

    /// Кладёт запись и застревает посреди укладки, пока идёт `meanwhile`: так проверяют того, кто читает
    /// журнал рядом с остановленным потоком. Работающей программе это не нужно.
    #[doc(hidden)]
    pub fn stuck_while(&self, label: &'static Label, meanwhile: impl FnOnce()) -> EventId {
        let role = self.role.get();
        self.tenure.push(&mut RawRecord::new(label), role, || {
            let written = self.recorder.now();
            meanwhile();
            written
        })
    }

    pub(crate) fn name(&self, role: Option<&'static Label>) {
        if self.role.get() != role {
            self.role.set(role);
            self.tenure.rename(role, || self.recorder.now());
        }
    }

    pub(crate) fn write(&self, record: &mut RawRecord) -> EventId {
        self.tenure
            .push(record, self.role.get(), || self.recorder.now())
    }
}

/// Куда уходит запись: в кольцо нынешнего потока или в отдельное.
pub trait Destination: sealed::Put {}

pub(crate) mod sealed {
    use super::{EventId, RawRecord, Recorder};

    pub trait Put: Copy {
        fn recorder(&self) -> &Recorder;

        /// `None` — кольца не досталось, потеря посчитана.
        fn put(self, record: &mut RawRecord) -> Option<EventId>;
    }
}

impl sealed::Put for &Writer {
    fn recorder(&self) -> &Recorder {
        &self.recorder
    }

    fn put(self, record: &mut RawRecord) -> Option<EventId> {
        Some(self.write(record))
    }
}

impl Destination for &Writer {}

/// Событие, которое ещё собирают. Если подсистема выключена, внутри пусто и ни один шаг ничего не делает.
///
/// Заканчивают одним из четырёх: [`send`](Self::send), [`start`](Self::start), [`span`](Self::span),
/// [`sample`](Self::sample). Шаги отдают ссылку, а не само событие: иначе каждый перекладывал бы всю запись.
#[must_use = "событие попадёт в журнал только после send, start, span или sample"]
pub struct Event<To: Destination>(Option<(RawRecord, To)>);

impl<To: Destination> Event<To> {
    /// `to` — `None`, если уровень подсистемы такую метку не пропускает.
    #[inline]
    pub(crate) fn new(label: &'static Label, to: Option<To>) -> Self {
        // Не `map`: с ним пустое событие копировало бы и место под запись.
        match to {
            Some(to) => Self(Some((RawRecord::new(label), to))),
            None => Self(None),
        }
    }

    /// О чём запись. Предметов бывает несколько.
    #[inline]
    #[must_use = "событие ещё не записано"]
    pub fn about(&mut self, subject: impl Reference) -> &mut Self {
        self.link(Role::Subject, subject)
    }

    /// Из-за чего она появилась. Причин бывает несколько.
    #[inline]
    #[must_use = "событие ещё не записано"]
    pub fn caused_by(&mut self, cause: impl Reference) -> &mut Self {
        self.link(Role::Cause, cause)
    }

    /// То же, когда число причин заранее неизвестно.
    #[inline]
    #[must_use = "событие ещё не записано"]
    pub fn caused_by_each(
        &mut self,
        causes: impl IntoIterator<Item = impl Reference>,
    ) -> &mut Self {
        if self.0.is_some() {
            for cause in causes {
                self.link(Role::Cause, cause);
            }
        }
        self
    }

    /// Причины, приехавшие вместе с работой. Если в дороге их поместилось не всё, запись отмечена неполной.
    #[inline]
    #[must_use = "событие ещё не записано"]
    pub fn caused_by_all(&mut self, causes: &Causes) -> &mut Self {
        if let Some((record, _)) = &mut self.0 {
            for cause in causes.iter() {
                record.link(Role::Cause, cause);
            }
            if causes.is_cut() {
                record.mark_truncated();
            }
        }
        self
    }

    #[inline]
    #[must_use = "событие ещё не записано"]
    pub fn value(&mut self, value: Value) -> &mut Self {
        if let Some((record, _)) = &mut self.0 {
            record.value(value);
        }
        self
    }

    /// Время самого события, если оно случилось раньше записи или идёт по часам устройства.
    #[inline]
    #[must_use = "событие ещё не записано"]
    pub fn at(&mut self, time: impl When) -> &mut Self {
        if let Some((record, to)) = &mut self.0 {
            record.set_time(time.stamp(to.recorder()));
        }
        self
    }

    /// Мгновенное событие. Ответ годится как причина следующих.
    #[inline]
    pub fn send(&mut self) -> Option<EventId> {
        self.put(Phase::Instant)
    }

    /// Очередное значение счётчика.
    #[inline]
    pub fn sample(&mut self) -> Option<EventId> {
        self.put(Phase::Counter)
    }

    /// Начало отрезка. Конец запишется сам, когда [`Span`] закончится, в том числе в другом потоке.
    #[inline]
    pub fn start(&mut self) -> Span<To> {
        let opening = self.put(Phase::Begin);
        Span(self.0.as_ref().map(|(record, to)| OpenSpan {
            opening,
            end: record.closing(opening),
            to: *to,
        }))
    }

    /// Отрезок, который уже закончился: проход видеокарты или ожидание, измеренное под замком. Ответ —
    /// номер его начала.
    #[inline]
    pub fn span(&mut self, from: impl When, until: impl When) -> Option<EventId> {
        let mut span = self.at(from).start();
        let open = span.0.as_mut()?;
        open.end.set_time(until.stamp(open.to.recorder()));
        open.opening
    }

    #[inline]
    fn link(&mut self, role: Role, reference: impl Reference) -> &mut Self {
        if let Some((record, _)) = &mut self.0
            && let Some(id) = reference.id()
        {
            record.link(role, id);
        }
        self
    }

    #[inline]
    fn put(&mut self, phase: Phase) -> Option<EventId> {
        let (record, to) = self.0.as_mut()?;
        record.set_phase(phase);
        to.put(record)
    }
}

struct OpenSpan<To> {
    /// `None` — начало записать было некуда. Конец всё равно запишется или будет посчитан потерянным: иначе
    /// о нём не осталось бы и следа.
    opening: Option<EventId>,
    end: RawRecord,
    to: To,
}

/// Идущий отрезок. Начатый закончится в журнале, даже если запись тем временем выключили: иначе он
/// остался бы вечно открытым.
#[must_use = "отрезок закончится сразу, если его не удержать в переменной"]
pub struct Span<To: Destination>(Option<OpenSpan<To>>);

impl<To: Destination> Span<To> {
    /// Номер начала: на него ссылаются те, кого отрезок породил.
    pub fn id(&self) -> Option<EventId> {
        self.0.as_ref().and_then(|open| open.opening)
    }

    /// Число, известное только к концу: сколько прочитали, сколько ждали. Имя ему даёт следующее место
    /// после чисел начала: [`Label::with_values`].
    pub fn value(&mut self, value: Value) {
        if let Some(open) = &mut self.0 {
            open.end.value(value);
        }
    }

    /// Причина, ставшая известной по ходу дела.
    pub fn caused_by(&mut self, cause: impl Reference) {
        if let Some(open) = &mut self.0
            && let Some(id) = cause.id()
        {
            open.end.link(Role::Cause, id);
        }
    }

    /// Заканчивает отрезок здесь. То же делает конец его жизни, но так конец видно в коде.
    pub fn end(self) {}
}

impl<To: Destination> Drop for Span<To> {
    fn drop(&mut self) {
        if let Some(open) = &mut self.0 {
            open.to.put(&mut open.end);
        }
    }
}
