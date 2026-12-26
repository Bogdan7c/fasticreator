//! Чтение журнала. У каждого читателя своё место в каждом кольце, поэтому читатели не отбирают записи друг
//! у друга, а пишущие о них не знают: забытый или медленный читатель никого не держит.
use crate::{
    clock::Moment,
    ids::{EventId, ThreadNumber},
    label::{Directory, Label},
    lane::{Rings, Share},
    record::{Record, decode, written_at},
    recorder::Recorder,
};
use std::ops::Range;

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

/// Сколько записей не дошло до читателя.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    Exactly(u64),
    /// Вытеснены до того, как читатель начал. Сколько из них моложе его начала, уже не узнать.
    AtMost(u64),
}

/// Чьи записи потеряны.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    Thread(ThreadNumber),
    /// Кольцо сменило слишком много владельцев и этого уже не помнит.
    Forgotten,
    /// Потоков, которым кольца не досталось: их записи не ложились в журнал вовсе.
    Ringless,
}

/// Потери одного пишущего.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loss {
    pub whose: Whose,
    /// Роль потока, если он себя назвал.
    pub role: Option<&'static Label>,
    pub records: Lost,
}

impl Loss {
    fn ringless(records: Lost) -> Self {
        Self {
            whose: Whose::Ringless,
            role: None,
            records,
        }
    }
}

/// Складывает доли одного пишущего вместе.
pub(crate) fn losses(
    shares: impl IntoIterator<Item = Share>,
    directory: &mut Directory,
) -> Vec<Loss> {
    let mut losses = Vec::new();
    for share in shares {
        let loss = Loss {
            whose: share.thread.map_or(Whose::Forgotten, Whose::Thread),
            role: directory.label(share.role),
            records: Lost::Exactly(share.records),
        };
        add_loss(&mut losses, loss);
    }
    losses
}

/// Прибавляет к потере того же пишущего и того же рода, а новую ставит отдельно.
pub(crate) fn add_loss(losses: &mut Vec<Loss>, added: Loss) {
    for known in losses.iter_mut().filter(|known| known.whose == added.whose) {
        match (&mut known.records, added.records) {
            (Lost::Exactly(sum), Lost::Exactly(more)) | (Lost::AtMost(sum), Lost::AtMost(more)) => {
                *sum += more;
                known.role = added.role;
                return;
            }
            (Lost::Exactly(_), Lost::AtMost(_)) | (Lost::AtMost(_), Lost::Exactly(_)) => {}
        }
    }
    losses.push(added);
}

/// Всё новое с прошлого чтения.
#[derive(Clone, Debug, Default)]
pub struct Batch {
    /// По порядку укладки. Запись соседнего потока, сделанная в миг чтения, может прийти со следующей
    /// порцией и оказаться чуть старше последней.
    pub records: Vec<Record>,
    pub losses: Vec<Loss>,
}

/// Один читатель. Читает из любого потока и не мешает ни пишущим, ни другим читателям.
pub struct Reader {
    recorder: Recorder,
    /// Номер следующей записи в каждом кольце.
    positions: Vec<u64>,
    directory: Directory,
    unplaced: u64,
    /// Потери, известные ещё до первого чтения.
    earlier_losses: Vec<Loss>,
}

impl Reader {
    pub(crate) fn new(recorder: Recorder, start: Start) -> Self {
        let mut reader = Self {
            positions: vec![0; recorder.lanes().count()],
            directory: Directory::default(),
            unplaced: match start {
                Start::Beginning => 0,
                Start::Now | Start::Since(_) => recorder.unplaced(),
            },
            earlier_losses: Vec::new(),
            recorder,
        };
        if matches!(start, Start::Since(_)) && reader.unplaced > 0 {
            let loss = Loss::ringless(Lost::AtMost(reader.unplaced));
            reader.earlier_losses.push(loss);
        }
        for (lane, rings) in reader.recorder.lanes().used() {
            reader.positions[usize::from(lane)] = match start {
                Start::Beginning => 0,
                Start::Now => rings.records.written(),
                Start::Since(moment) => {
                    let (position, doubtful) = position_since(rings, moment);
                    let shares = rings.shares(doubtful, Some(moment));
                    for mut loss in losses(shares, &mut reader.directory) {
                        if let Lost::Exactly(records) = loss.records {
                            loss.records = Lost::AtMost(records);
                        }
                        add_loss(&mut reader.earlier_losses, loss);
                    }
                    position
                }
            };
        }
        reader
    }

    /// Забирает всё, что появилось с прошлого раза. Для каждого пишущего прочитанное и потерянное вместе
    /// равны написанному.
    pub fn read(&mut self) -> Batch {
        let unplaced = self.recorder.unplaced();
        let mut batch = Batch {
            records: Vec::new(),
            losses: std::mem::take(&mut self.earlier_losses),
        };
        if unplaced > self.unplaced {
            let loss = Loss::ringless(Lost::Exactly(unplaced - self.unplaced));
            batch.losses.push(loss);
            self.unplaced = unplaced;
        }
        for (lane, rings) in self.recorder.lanes().used() {
            let position = &mut self.positions[usize::from(lane)];
            let written = rings.records.written();
            let available = rings.records.displaced().clamp(*position, written);
            let mut lost = LostRanges::new(rings, *position..available);
            for position in available..written {
                let record = rings.records.read(position).and_then(|words| {
                    decode(EventId::at(lane, position), &words, &mut self.directory)
                });
                match record {
                    Some(record) => batch.records.push(record),
                    None => lost.add(position),
                }
            }
            for loss in losses(lost.shares(), &mut self.directory) {
                add_loss(&mut batch.losses, loss);
            }
            *position = written;
        }
        batch
            .records
            .sort_by_key(|record| (record.written, record.id));
        batch
    }
}

/// Вытесненное одного кольца сплошными кусками: так имена владельцев ищут один раз на кусок.
struct LostRanges<'rings> {
    rings: &'rings Rings,
    ranges: Vec<Range<u64>>,
}

impl<'rings> LostRanges<'rings> {
    fn new(rings: &'rings Rings, known: Range<u64>) -> Self {
        Self {
            rings,
            ranges: vec![known],
        }
    }

    fn add(&mut self, position: u64) {
        match self.ranges.last_mut() {
            Some(last) if last.end == position => last.end += 1,
            _ => self.ranges.push(position..position + 1),
        }
    }

    fn shares(self) -> impl Iterator<Item = Share> {
        let rings = self.rings;
        self.ranges
            .into_iter()
            .flat_map(move |range| rings.shares(range, None))
    }
}

/// Первая запись не раньше `moment` и вытесненные до неё, о возрасте которых судить уже не по чему.
/// Записи одного кольца идут по времени, поэтому хватает прохода от новых к старым.
fn position_since(rings: &Rings, moment: Moment) -> (u64, Range<u64>) {
    let mut position = rings.records.written();
    while let Some(previous) = position.checked_sub(1) {
        match rings.records.read(previous) {
            Some(words) if written_at(&words) >= moment => position = previous,
            Some(_) => return (position, 0..0),
            None => return (position, 0..position),
        }
    }
    (position, 0..0)
}
