//! Отметки времени одной записи. Наборы отметок служат снова и снова: драйвер заводит их дорого.
//!
//! Слушателей двое: подписчики [`crate::TimingFeed`] и общий журнал. Журналу подпись прохода не нужна, только её номер,
//! поэтому ради него одного ничего не выделяется.
use crate::{
    clock::{CardClock, TickScale},
    device::Device,
    error::{Result, Stage},
    feed::Audience,
    journal::{self, Flight, PassMarks, PassWriter},
    lane::Lane,
    queue::Submission,
    timing::{Span, Timing, Whole},
};
use ash::vk;
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

/// Больше замеров одна запись не хранит: лишние проходы считаются неизмеренными. Предел размера одного набора, а не
/// выбор человека.
const MAX_SPANS: u32 = 256;
/// Первая пара отметок набора — края всей записи. По одним проходам их не узнать: подписывают не всё, что считается.
const WHOLE: u32 = 0;
/// Пары отметок в наборе: края записи и проходы.
const PAIRS: u32 = MAX_SPANS + 1;

const STAGE: &str = "замер времени";

/// Такт и признак рядом с ним: ноль — отметка не поставлена.
type Mark = [u64; 2];

/// Набор отметок в видеопамяти. Вместе с ним служат снова и списки, в которых их разбирают.
struct MarkSet {
    pool: vk::QueryPool,
    spans: Vec<Opened>,
    answers: Vec<Mark>,
    device: Arc<Device>,
}

impl MarkSet {
    fn create(device: &Arc<Device>) -> Result<Self> {
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(PAIRS * 2);
        // SAFETY: устройство живо; освобождает `Drop`.
        let pool = unsafe { device.raw.create_query_pool(&info, None) }.stage(STAGE)?;
        Ok(Self {
            pool,
            spans: Vec::with_capacity(MAX_SPANS as usize),
            answers: Vec::with_capacity(PAIRS as usize * 2),
            device: device.clone(),
        })
    }

    /// Читает отметки краёв записи и всех начатых проходов. Запись без единого прохода ничего не меряла.
    fn read(&mut self) -> Result<()> {
        self.answers.clear();
        if self.spans.is_empty() {
            return Ok(());
        }
        self.answers.resize((self.spans.len() + 1) * 2, [0; 2]);
        // SAFETY: видеокарта закончила запись; каждой отметке отведены такт и признак.
        let read = unsafe {
            self.device.raw.get_query_pool_results(
                self.pool,
                0, // первая отметка набора
                &mut self.answers,
                vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WITH_AVAILABILITY,
            )
        };
        match read {
            // «Не готово» относится к брошенным проходам: остальные отметки прочитаны.
            Ok(()) | Err(vk::Result::NOT_READY) => Ok(()),
            Err(code) => Err(code).stage(STAGE),
        }
    }

    /// Вся запись от первой команды до последней, вместе с работой без подписи.
    fn whole(&self) -> Option<Whole> {
        let [begin, end] = self.answers.first_chunk::<2>()?;
        let is_known = begin[1] != 0 && end[1] != 0;
        is_known.then_some(Whole {
            begin: begin[0],
            end: end[0],
        })
    }

    /// Проходы, у которых известны оба края, по порядку начала.
    fn measured(&self) -> impl Iterator<Item = (&Opened, PassMarks)> {
        let marks = self.answers.as_chunks::<2>().0.iter().skip(1);
        let spans = self.spans.iter().zip(marks).zip(0..);
        spans.filter_map(|((span, [begin, end]), place)| {
            let is_whole = span.is_closed && begin[1] != 0 && end[1] != 0;
            let marks = PassMarks {
                place,
                pass: span.pass,
                begin: begin[0],
                end: end[0],
            };
            is_whole.then_some((span, marks))
        })
    }
}

impl Drop for MarkSet {
    fn drop(&mut self) {
        // SAFETY: запись закончена или не отправлялась.
        unsafe { self.device.raw.destroy_query_pool(self.pool, None) };
    }
}

/// Свободные наборы. Их не больше, чем записей было в работе одновременно.
#[derive(Default)]
pub(crate) struct MarkShelf(Mutex<Vec<MarkSet>>);

impl MarkShelf {
    fn sets(&self) -> MutexGuard<'_, Vec<MarkSet>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take(&self, device: &Arc<Device>) -> Result<MarkSet> {
        let spare = self.sets().pop();
        spare.map_or_else(|| MarkSet::create(device), Ok)
    }

    fn give_back(&self, mut set: MarkSet) {
        set.spans.clear();
        self.sets().push(set);
    }

    pub(crate) fn clear(&self) {
        self.sets().clear();
    }
}

/// Начатый проход.
struct Opened {
    /// Подпись для подписчиков. `None` — их нет.
    label: Option<String>,
    /// Номер подписи для журнала.
    pass: i64,
    is_closed: bool,
}

/// Кому нужны замеры одной записи.
pub(crate) struct Listeners {
    /// `None` — подписчиков нет.
    pub(crate) audience: Option<Audience>,
    pub(crate) is_journaled: bool,
}

/// Отметки времени одной записи.
pub(crate) struct Stopwatch {
    /// `None`: очередь этой полосы мерить не умеет.
    marks: Option<(MarkSet, TickScale)>,
    /// Проходы, которым не нашлось места.
    unmeasured: u32,
    listeners: Listeners,
}

impl Stopwatch {
    pub(crate) fn start(
        device: &Arc<Device>,
        shelf: &MarkShelf,
        lane: Lane,
        buffer: vk::CommandBuffer,
        listeners: Listeners,
    ) -> Result<Self> {
        let marks = device
            .tick_scale(lane)
            .map(|scale| shelf.take(device).map(|set| (set, scale)))
            .transpose()?;
        if let Some((set, _)) = &marks {
            // SAFETY: запись только что открыта, проходов в ней ещё нет; прежняя запись с этим набором закончена.
            unsafe {
                device
                    .raw
                    .cmd_reset_query_pool(buffer, set.pool, 0, PAIRS * 2)
            };
            mark(set, buffer, WHOLE, Edge::Begin);
        }
        Ok(Self {
            marks,
            unmeasured: 0,
            listeners,
        })
    }

    /// Отмечает начало. `None`: времени у этого прохода не будет.
    pub(crate) fn begin(&mut self, buffer: vk::CommandBuffer, label: &str) -> Option<u32> {
        let has_room = |(set, _): &&mut (MarkSet, TickScale)| set.spans.len() < MAX_SPANS as usize;
        let Some((set, _)) = self.marks.as_mut().filter(has_room) else {
            self.unmeasured += 1;
            return None;
        };
        let number = set.spans.len() as u32;
        let is_heard = self.listeners.audience.is_some();
        set.spans.push(Opened {
            label: is_heard.then(|| label.to_owned()),
            pass: if self.listeners.is_journaled {
                journal::pass_number(label)
            } else {
                0
            },
            is_closed: false,
        });
        mark(set, buffer, pair_of(number), Edge::Begin);
        Some(number)
    }

    pub(crate) fn end(&mut self, buffer: vk::CommandBuffer, number: u32) {
        let Some((set, _)) = &mut self.marks else {
            return;
        };
        if let Some(span) = set.spans.get_mut(number as usize) {
            span.is_closed = true;
            mark(set, buffer, pair_of(number), Edge::End);
        }
    }

    /// Запись закончена: дальше команд не будет.
    pub(crate) fn close(&self, buffer: vk::CommandBuffer) {
        // Без проходов отметки не читают: чтение не бесплатно, а рассказать можно только о том, что запись была.
        if let Some((set, _)) = self.marks.as_ref().filter(|(set, _)| !set.spans.is_empty()) {
            mark(set, buffer, WHOLE, Edge::End);
        }
    }

    /// Узнает ли журнал из этих отметок хоть об одном проходе.
    pub(crate) fn tells_journal(&self) -> bool {
        let has_passes = |(set, _): &(MarkSet, TickScale)| !set.spans.is_empty();
        self.listeners.is_journaled && self.marks.as_ref().is_some_and(has_passes)
    }

    /// Читает замеры законченной записи, отдаёт их слушателям, а набор — следующей записи.
    pub(crate) fn report(
        self,
        submission: Submission,
        sent: Instant,
        flight: &Flight,
        shelf: &MarkShelf,
        clock: &CardClock,
    ) -> Result<()> {
        let mut timing = Timing {
            submission,
            sent,
            spans: Vec::new(),
            unmeasured: self.unmeasured,
            whole: None,
            scale: None,
            clock: None,
        };
        let mut outcome = Ok(());
        let mut is_end_known = false;
        if let Some((mut set, scale)) = self.marks {
            timing.scale = Some(scale);
            timing.clock = clock.matched(&set.device);
            outcome = set.read();
            if outcome.is_ok() {
                timing.whole = set.whole();
                timing.unmeasured += (set.spans.len() - set.measured().count()) as u32;
                if self.listeners.is_journaled {
                    is_end_known = write_passes(&set, scale, &timing, flight, clock);
                }
                if self.listeners.audience.is_some() {
                    timing.spans = spans_for_readers(&set, scale);
                }
                shelf.give_back(set);
            } else {
                // Проходы были, а времени их уже не узнать: слушатель видит потерю, а не пустоту.
                timing.unmeasured += set.spans.len() as u32;
            }
        }
        if self.listeners.is_journaled {
            journal::unmeasured(flight.id, timing.unmeasured);
        }
        if !is_end_known {
            journal::noticed_finished(flight.id);
        }
        if let Some(audience) = self.listeners.audience {
            audience.tell(timing);
        }
        outcome
    }
}

/// Пишет в журнал ожидание в очереди, каждый проход и работу без подписи между ними. Отвечает, стало ли известно,
/// когда запись закончилась.
fn write_passes(
    set: &MarkSet,
    scale: TickScale,
    timing: &Timing,
    flight: &Flight,
    clock: &CardClock,
) -> bool {
    let Some(whole) = timing.whole else {
        return false;
    };
    let Some(time) = clock.for_journal(scale, timing.clock, whole.begin) else {
        return false;
    };
    let writer = PassWriter {
        flight,
        scale,
        time,
        whole,
    };
    // Свободная видеокарта берётся за работу раньше, чем драйвер возвращается из вызова: тогда она не ждала.
    let began = timing
        .clock
        .and_then(|clock| clock.moment(scale, whole.begin));
    let is_idle = began.is_some_and(|began| began.at <= flight.accepted);
    if !is_idle {
        writer.queued();
    }
    // До какого такта уже известно, что считалось.
    let mut told = whole.begin;
    for (_, marks) in set.measured() {
        writer.unnamed(told, marks.begin);
        writer.pass(marks);
        // Проход внутри прохода кончается раньше внешнего, хотя начат позже.
        if scale.distance(told, marks.end) > 0 {
            told = marks.end;
        }
    }
    writer.unnamed(told, whole.end);
    writer.finished();
    true
}

fn spans_for_readers(set: &MarkSet, scale: TickScale) -> Vec<Span> {
    let spans = set.measured().map(|(span, marks)| Span {
        label: span.label.clone().unwrap_or_default(),
        begin: marks.begin,
        end: marks.end,
        milliseconds: scale.nanoseconds(scale.distance(marks.begin, marks.end).max(0)) / 1e6,
    });
    spans.collect()
}

/// Какой край пары отмечают.
#[derive(Clone, Copy)]
enum Edge {
    Begin = 0,
    End = 1,
}

/// Пара отметок прохода с таким номером.
const fn pair_of(pass: u32) -> u32 {
    WHOLE + 1 + pass
}

fn mark(set: &MarkSet, buffer: vk::CommandBuffer, pair: u32, edge: Edge) {
    // SAFETY: запись открыта, номер меньше размера набора и используется один раз.
    unsafe {
        set.device.raw.cmd_write_timestamp2(
            buffer,
            // Прежняя работа закончена целиком: проходы не засчитывают время друг друга.
            vk::PipelineStageFlags2::ALL_COMMANDS,
            set.pool,
            pair * 2 + edge as u32,
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::{Gpu, TimingFeed, Validation};
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(20);

    /// Набор отметок заводится один раз, а не на каждую отправку.
    #[test]
    fn mark_sets_serve_again() {
        let gpu = Gpu::headless(Validation::Strict).unwrap();
        let feed = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
        let mut pools = Vec::new();
        for _ in 0..5 {
            let submission = gpu.computation().unwrap().submit().unwrap();
            gpu.wait(submission, WAIT).unwrap();
            let sets = gpu.mark_shelf().sets();
            pools.push(sets.iter().map(|set| set.pool).collect::<Vec<_>>());
        }
        assert_eq!(pools[0].len(), 1);
        assert!(pools.iter().all(|set| *set == pools[0]), "{pools:?}");
        assert_eq!(feed.take().timings.len(), 5);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
