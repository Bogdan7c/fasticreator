//! Отметки времени одной записи. Наборы отметок служат снова и снова: драйвер заводит их дорого.
use crate::{
    clock::{CardClock, TickScale},
    device::Device,
    error::{Result, Stage},
    feed::Audience,
    lane::Lane,
    queue::Submission,
    timing::{Span, Timing},
};
use ash::vk;
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

/// Больше замеров одна запись не хранит: лишние проходы считаются неизмеренными. Предел размера одного набора, а не
/// выбор человека.
const MAX_SPANS: u32 = 256;

const STAGE: &str = "замер времени";

/// Набор отметок в видеопамяти.
struct MarkSet {
    pool: vk::QueryPool,
    device: Arc<Device>,
}

impl MarkSet {
    fn create(device: &Arc<Device>) -> Result<Self> {
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(MAX_SPANS * 2);
        // SAFETY: устройство живо; освобождает `Drop`.
        let pool = unsafe { device.raw.create_query_pool(&info, None) }.stage(STAGE)?;
        Ok(Self {
            pool,
            device: device.clone(),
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

    pub(crate) fn clear(&self) {
        self.sets().clear();
    }
}

/// Начатый проход.
struct Opened {
    label: String,
    is_closed: bool,
}

/// Отметки времени одной записи.
pub(crate) struct Stopwatch {
    /// `None`: очередь этой полосы мерить не умеет.
    marks: Option<(MarkSet, TickScale)>,
    spans: Vec<Opened>,
    /// Проходы, которым не нашлось места.
    unmeasured: u32,
    audience: Audience,
}

impl Stopwatch {
    pub(crate) fn start(
        device: &Arc<Device>,
        shelf: &MarkShelf,
        lane: Lane,
        buffer: vk::CommandBuffer,
        audience: Audience,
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
                    .cmd_reset_query_pool(buffer, set.pool, 0, MAX_SPANS * 2)
            };
        }
        Ok(Self {
            marks,
            spans: Vec::new(),
            unmeasured: 0,
            audience,
        })
    }

    /// Отмечает начало. `None`: времени у этого прохода не будет.
    pub(crate) fn begin(&mut self, buffer: vk::CommandBuffer, label: &str) -> Option<u32> {
        let number = self.spans.len() as u32;
        if self.marks.is_none() || number >= MAX_SPANS {
            self.unmeasured += 1;
            return None;
        }
        self.spans.push(Opened {
            label: label.to_owned(),
            is_closed: false,
        });
        self.mark(buffer, number * 2);
        Some(number)
    }

    pub(crate) fn end(&mut self, buffer: vk::CommandBuffer, number: u32) {
        if let Some(span) = self.spans.get_mut(number as usize) {
            span.is_closed = true;
            self.mark(buffer, number * 2 + 1);
        }
    }

    fn mark(&self, buffer: vk::CommandBuffer, query: u32) {
        let Some((set, _)) = &self.marks else { return };
        // SAFETY: запись открыта, номер меньше размера набора и используется один раз.
        unsafe {
            set.device.raw.cmd_write_timestamp2(
                buffer,
                // Прежняя работа закончена целиком: проходы не засчитывают время друг друга.
                vk::PipelineStageFlags2::ALL_COMMANDS,
                set.pool,
                query,
            );
        }
    }

    /// Читает замеры законченной записи, отдаёт их подписчикам, а набор — следующей записи.
    pub(crate) fn report(
        self,
        submission: Submission,
        sent: Instant,
        shelf: &MarkShelf,
        clock: &CardClock,
    ) -> Result<()> {
        let mut timing = Timing {
            submission,
            sent,
            spans: Vec::with_capacity(self.spans.len()),
            unmeasured: self.unmeasured,
            scale: None,
            clock: None,
        };
        if let Some((set, scale)) = self.marks {
            timing.scale = Some(scale);
            timing.clock = clock.matched(&set.device);
            let answers = match read(&set, self.spans.len() * 2) {
                Ok(answers) => answers,
                Err(error) => {
                    // Проходы были, а времени их уже не узнать: подписчик видит потерю, а не пустоту.
                    timing.unmeasured += self.spans.len() as u32;
                    self.audience.tell(timing);
                    return Err(error);
                }
            };
            for (span, marks) in self.spans.into_iter().zip(answers.as_chunks::<2>().0) {
                let ([Some(begin), Some(end)], true) = (marks, span.is_closed) else {
                    timing.unmeasured += 1;
                    continue;
                };
                timing.spans.push(Span {
                    label: span.label,
                    begin: *begin,
                    end: *end,
                    milliseconds: scale.nanoseconds(scale.distance(*begin, *end).max(0)) / 1e6,
                });
            }
            shelf.sets().push(set);
        }
        self.audience.tell(timing);
        Ok(())
    }
}

/// Такты отметок по порядку. `None`: отметка не поставлена, так бывает у начатого и брошенного прохода.
fn read(set: &MarkSet, count: usize) -> Result<Vec<Option<u64>>> {
    // Видеокарта кладёт рядом с тактом признак: ноль — отметки нет.
    let mut answers = vec![[0u64; 2]; count];
    if answers.is_empty() {
        return Ok(Vec::new());
    }
    // SAFETY: видеокарта закончила запись; каждой отметке отведены такт и признак.
    let read = unsafe {
        set.device.raw.get_query_pool_results(
            set.pool,
            0, // первая отметка набора
            &mut answers,
            vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WITH_AVAILABILITY,
        )
    };
    match read {
        // «Не готово» относится к брошенным проходам: остальные отметки прочитаны.
        Ok(()) | Err(vk::Result::NOT_READY) => {}
        Err(code) => return Err(code).stage(STAGE),
    }
    let answers = answers.into_iter();
    Ok(answers
        .map(|[tick, is_set]| (is_set != 0).then_some(tick))
        .collect())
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
