//! Чтение журнала. У каждого читателя своё место в каждом кольце, поэтому читатели не отбирают записи друг
//! у друга, а пишущие о них не знают: забытый или медленный читатель никого не держит.
use crate::{
    bell::Nap,
    clock::Moment,
    ids::EventId,
    label::Directory,
    lane::{Cut, Rings},
    loss::{Bounds, Loss, LossList},
    record::{Record, WORDS, decode, written_at},
    recorder::Recorder,
    ring::Progress,
};
use std::{mem, ops::Range};

/// С какого места читать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// С первой записи журнала: вытесненное до читателя попадёт в его потери.
    Beginning,
    /// С этого мгновения: прошлое читателю не нужно.
    Now,
    /// С записей, положенных не раньше этого момента.
    Since(Moment),
}

/// Всё новое с прошлого чтения.
#[derive(Clone, Debug, Default)]
pub struct Batch {
    /// По порядку укладки. Запись соседнего потока, сделанная в миг чтения, может прийти со следующей
    /// порцией и оказаться чуть старше последней.
    pub records: Vec<Record>,
    pub losses: Vec<Loss>,
}

/// Докуда прочитан один источник: кольцо или счёт потерь потока без кольца.
#[derive(Clone, Copy)]
struct Cursor {
    /// Номер следующей записи.
    position: u64,
    /// Всё, начиная с неё, положено не раньше этого момента.
    not_before: Moment,
    /// Столько записей к последней границе уже начали, но ещё не положили. У кольца — самое большее одна.
    unsettled: u64,
}

/// О положенном до читателя не известно ничего.
const AT_BEGINNING: Cursor = Cursor {
    position: 0,
    not_before: Moment::EARLIEST,
    unsettled: 0,
};

/// Один читатель. Читает из любого потока и не мешает ни пишущим, ни другим читателям.
pub struct Reader {
    recorder: Recorder,
    /// Записи и потери вне этих пределов читателю не нужны.
    bounds: Bounds,
    /// По номерам дорожек.
    lanes: Vec<Cursor>,
    /// В том же порядке, что [`Cut::refusals`].
    refusals: Vec<Cursor>,
    /// Последняя граница, до которой читали.
    read_until: Moment,
    /// Потери, которые ждут ближайшего чтения.
    losses: LossList,
}

impl Reader {
    pub(crate) fn new(recorder: Recorder, start: Start) -> Self {
        match start {
            Start::Beginning => Self::at_beginning(recorder, Bounds::ALWAYS),
            Start::Now => {
                let mut reader = Self::at_beginning(recorder, Bounds::ALWAYS);
                reader.skip_everything();
                reader
            }
            Start::Since(from) => {
                let to = Moment::LATEST;
                Self::within(recorder, Bounds { from, to })
            }
        }
    }

    /// Читатель, которому нужно только это время.
    pub(crate) fn within(recorder: Recorder, bounds: Bounds) -> Self {
        let mut reader = Self::at_beginning(recorder, bounds);
        reader.skip_older();
        reader
    }

    fn at_beginning(recorder: Recorder, bounds: Bounds) -> Self {
        let lanes = recorder.lanes();
        Self {
            bounds,
            lanes: vec![AT_BEGINNING; lanes.count()],
            refusals: vec![AT_BEGINNING; lanes.refusals().read().count()],
            read_until: Moment::EARLIEST,
            losses: LossList::new(bounds),
            recorder,
        }
    }

    fn skip_everything(&mut self) {
        let cut = self.cut();
        for (cursor, progress) in self.lanes.iter_mut().zip(cut.lanes) {
            cursor.position = progress.map_or(0, |progress| progress.written);
        }
        for (cursor, refused) in self.refusals.iter_mut().zip(cut.refusals) {
            cursor.position = refused.records;
        }
    }

    /// Встаёт на первую запись нужного времени. Вытесненные до неё — потеря, о возрасте которой судить уже
    /// не по чему, если только перед ней не нашлось целой записи.
    fn skip_older(&mut self) {
        for (lane, rings) in self.recorder.lanes().used() {
            let whole = kept(rings, 0, rings.records.written());
            let end = whole.end;
            let found = first_since(rings, whole, self.bounds.from);
            if found.previous.is_none() {
                let unknown = Moment::EARLIEST..=Moment::LATEST;
                let displaced = 0..found.position;
                self.losses.add_displaced(rings, displaced, unknown);
            }
            let not_before = if found.position < end {
                self.bounds.from
            } else {
                found.previous.unwrap_or(Moment::EARLIEST)
            };
            self.lanes[usize::from(lane)] = Cursor {
                position: found.position,
                not_before,
                unsettled: 0,
            };
        }
    }

    /// Забирает всё, что появилось с прошлого раза. Для каждого пишущего прочитанное и потерянное вместе
    /// равны написанному. Порция целиком лежит в памяти; кому это дорого, берёт записи по одной:
    /// [`read_each`](Self::read_each).
    pub fn read(&mut self) -> Batch {
        let cut = self.cut();
        let mut records = Vec::with_capacity(self.most_waiting(&cut));
        let losses = self.advance(&cut, |record, _| records.push(record));
        records.sort_unstable_by_key(|record| (record.written, record.id));
        Batch { records, losses }
    }

    /// То же, но записи приходят по одной и нигде не копятся: сначала все от одного кольца, потом от
    /// следующего. По времени они упорядочены только внутри кольца.
    pub fn read_each(&mut self, mut take: impl FnMut(Record)) -> Vec<Loss> {
        let cut = self.cut();
        self.advance(&cut, |record, _| take(record))
    }

    /// Проводит границу: дальше читают только то, что лежит до неё.
    pub(crate) fn cut(&self) -> Cut {
        self.recorder.lanes().cut(self.recorder.now())
    }

    /// Сколько записей самое большее отдаст [`advance`](Self::advance) до этой границы.
    pub(crate) fn most_waiting(&self, cut: &Cut) -> usize {
        let of_lane = |(lane, progress): (u16, &Option<Progress>)| {
            let rings = self.recorder.lanes().rings(lane)?;
            let waiting = self.waiting(rings, lane, (*progress)?);
            Some(waiting.end - waiting.start)
        };
        let waiting: u64 = (0..=u16::MAX).zip(&cut.lanes).filter_map(of_lane).sum();
        // Больше памяти, чем адресов, кольца занять не могли.
        usize::try_from(waiting).unwrap_or(usize::MAX)
    }

    /// Отдаёт всё нужное до границы и двигает место читателя.
    pub(crate) fn advance(
        &mut self,
        cut: &Cut,
        mut take: impl FnMut(Record, &[u64; WORDS]),
    ) -> Vec<Loss> {
        for (lane, progress) in (0..=u16::MAX).zip(&cut.lanes) {
            match progress {
                Some(progress) => self.read_lane(lane, *progress, cut.at, &mut take),
                None => self.lanes[usize::from(lane)].not_before = cut.at.next(),
            }
        }
        for (cursor, refused) in self.refusals.iter_mut().zip(&cut.refusals) {
            self.losses
                .add_refused(refused, cursor.position, cursor.not_before);
            cursor.position = refused.records;
            let is_past_bounds = cursor.not_before > self.bounds.to;
            cursor.unsettled = if is_past_bounds {
                0
            } else {
                refused.being_counted
            };
            if refused.being_counted == 0 {
                cursor.not_before = cut.at.next();
            }
        }
        self.read_until = cut.at;
        mem::take(&mut self.losses.found)
    }

    fn read_lane(
        &mut self,
        lane: u16,
        progress: Progress,
        cut_at: Moment,
        take: &mut impl FnMut(Record, &[u64; WORDS]),
    ) {
        let Some(rings) = self.recorder.lanes().rings(lane) else {
            return;
        };
        let waiting = self.waiting(rings, lane, progress);
        let cursor = &mut self.lanes[usize::from(lane)];
        if cursor.not_before > self.bounds.to {
            // Здесь уже читали записи моложе нужных: остальные ещё моложе.
            return;
        }
        for position in waiting.clone() {
            let Some(words) = rings.records.read(position) else {
                continue;
            };
            let label = |number| self.losses.directory.label(number);
            let Some(record) = decode(EventId::at(lane, position), &words, label) else {
                continue;
            };
            // Всё, что между прошлой прочитанной и этой, вытеснено, и положили его между ними же.
            let known = cursor.not_before..=record.written;
            let displaced = cursor.position..position;
            self.losses.add_displaced(rings, displaced, known);
            cursor.position = position + 1;
            cursor.not_before = record.written;
            if record.written >= self.bounds.from {
                take(record, &words);
            }
        }
        let unknown_end = cursor.not_before..=Moment::LATEST;
        let displaced = cursor.position..waiting.end;
        self.losses.add_displaced(rings, displaced, unknown_end);
        cursor.position = waiting.end;
        let is_past_bounds = waiting.end < progress.written;
        cursor.unsettled = u64::from(progress.is_writing && !is_past_bounds);
        if is_past_bounds {
            cursor.not_before = self.bounds.to.next();
        } else if !progress.is_writing {
            cursor.not_before = cut_at.next();
        }
    }

    /// Непрочитанные записи кольца не моложе нужных. Часть могут вытеснить прямо во время чтения.
    fn waiting(&self, rings: &Rings, lane: u16, progress: Progress) -> Range<u64> {
        let position = self.lanes[usize::from(lane)].position;
        let kept = kept(rings, position, progress.written);
        let start = kept.start;
        start..first_since(rings, kept, self.bounds.to.next()).position
    }

    /// До какого момента журнал прочитан: всё, что положено не позже, отдано или названо потерянным. Запись,
    /// начатая к этому мигу, но ещё не положенная, придёт со следующим чтением.
    pub fn read_until(&self) -> Moment {
        self.read_until
    }

    /// Право уснуть, пока в журнал не напишут. `None` — новое уже есть, и спать рано. Разбудят тот поток, который спросил, поэтому он же и
    /// засыпает; другим читателям и пишущим его сон не мешает.
    pub fn nap(&self) -> Option<Nap> {
        let bell = self.recorder.lanes().bell();
        bell.listen();
        if self.has_news() {
            bell.pass_on();
            return None;
        }
        Some(Nap::of_this_thread(self.recorder.clone()))
    }

    /// Появилось ли что-нибудь с прошлого чтения. Начатая запись — тоже новость: её вот-вот положат.
    fn has_news(&self) -> bool {
        let lanes = self.recorder.lanes();
        let mut used = lanes.used();
        let is_new = |(lane, rings): (u16, &Rings)| {
            let progress = rings.records.progress();
            progress.is_writing || progress.written != self.lanes[usize::from(lane)].position
        };
        let mut refused = self.refusals.iter().zip(lanes.refusals().read());
        used.any(is_new)
            || refused.any(|(cursor, now)| now.being_counted > 0 || now.records != cursor.position)
    }

    /// Дождался ли читатель каждой записи, начатой до последней границы.
    pub(crate) fn is_settled(&self) -> bool {
        let mut cursors = self.lanes.iter().chain(&self.refusals);
        cursors.all(|cursor| cursor.unsettled == 0)
    }

    /// Заканчивает чтение. Чего не дождался, то становится потерей.
    pub(crate) fn finish(mut self) -> (Vec<Loss>, Directory) {
        let lanes = self.recorder.lanes();
        for (lane, rings) in lanes.used() {
            let cursor = self.lanes[usize::from(lane)];
            if cursor.unsettled > 0 {
                self.losses.add_being_written(rings, cursor.position);
            }
        }
        for (cursor, refused) in self.refusals.iter().zip(lanes.refusals().read()) {
            if cursor.unsettled > 0 {
                self.losses.add_being_counted(&refused, cursor.unsettled);
            }
        }
        (self.losses.found, self.losses.directory)
    }
}

/// Записи с `position`, которые кольцо ещё помнит.
fn kept(rings: &Rings, position: u64, written: u64) -> Range<u64> {
    let oldest = written.saturating_sub(rings.records.capacity());
    position.max(oldest).min(written)..written
}

struct Found {
    position: u64,
    /// Время записи прямо перед найденной. `None` — её уже вытеснили или она не из тех, где искали.
    previous: Option<Moment>,
}

/// Первая запись не раньше `moment`; нет такой — конец `range`. Записи одного кольца идут по времени, а
/// вытеснение всегда идёт с начала, поэтому хватает деления пополам.
fn first_since(rings: &Rings, range: Range<u64>, moment: Moment) -> Found {
    let mut found = Found {
        position: range.start,
        previous: None,
    };
    let mut end = range.end;
    while found.position < end {
        let middle = found.position + (end - found.position) / 2;
        let written = rings.records.read(middle).map(|words| written_at(&words));
        if written.is_some_and(|written| written >= moment) {
            end = middle;
        } else {
            found = Found {
                position: middle + 1,
                previous: written,
            };
        }
    }
    found
}
