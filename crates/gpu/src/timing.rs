//! Профайлер: сколько миллисекунд видеокарта потратила на каждый подписанный проход.
use crate::{
    device::Device,
    error::{Result, Stage},
    queue::Submission,
};
use ash::vk;
use std::sync::Arc;

/// Больше замеров одна запись не хранит: лишние проходы остаются без времени.
const MAX_SPANS: u32 = 256;

/// Время одного прохода.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub label: String,
    pub milliseconds: f64,
}

/// Замеры одной отправки, по порядку проходов.
#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    pub submission: Submission,
    pub spans: Vec<Span>,
}

/// Отметки времени одной записи.
pub(crate) struct Stopwatch {
    pool: vk::QueryPool,
    labels: Vec<String>,
    device: Arc<Device>,
}

impl Stopwatch {
    pub(crate) fn start(device: &Arc<Device>, buffer: vk::CommandBuffer) -> Result<Self> {
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(MAX_SPANS * 2);
        // SAFETY: устройство живо; освобождает `Drop`.
        let pool = unsafe { device.raw.create_query_pool(&info, None) }.stage("замер времени")?;
        // SAFETY: запись только что открыта, проходов в ней ещё нет.
        unsafe {
            device
                .raw
                .cmd_reset_query_pool(buffer, pool, 0, MAX_SPANS * 2)
        };
        Ok(Self {
            pool,
            labels: Vec::new(),
            device: device.clone(),
        })
    }

    /// Отмечает начало. `None`: место для замеров кончилось.
    pub(crate) fn begin(&mut self, buffer: vk::CommandBuffer, label: &str) -> Option<u32> {
        let number = self.labels.len() as u32;
        if number >= MAX_SPANS {
            return None;
        }
        self.labels.push(label.to_owned());
        self.mark(buffer, number * 2);
        Some(number)
    }

    pub(crate) fn end(&self, buffer: vk::CommandBuffer, number: u32) {
        self.mark(buffer, number * 2 + 1);
    }

    fn mark(&self, buffer: vk::CommandBuffer, query: u32) {
        // SAFETY: запись открыта, номер меньше размера запаса и используется один раз.
        unsafe {
            self.device.raw.cmd_write_timestamp2(
                buffer,
                // Прежняя работа закончена целиком: проходы не засчитывают время друг друга.
                vk::PipelineStageFlags2::ALL_COMMANDS,
                self.pool,
                query,
            );
        }
    }

    /// Читает замеры законченной записи.
    pub(crate) fn read(self, submission: Submission) -> Result<Timing> {
        let mut marks = vec![0u64; self.labels.len() * 2];
        if !marks.is_empty() {
            // SAFETY: видеокарта закончила запись, все отметки проставлены.
            unsafe {
                self.device.raw.get_query_pool_results(
                    self.pool,
                    0,
                    &mut marks,
                    vk::QueryResultFlags::TYPE_64,
                )
            }
            .stage("замер времени")?;
        }
        let tick = f64::from(self.device.limits.timestamp_period) / 1e6;
        let spans = self
            .labels
            .iter()
            .zip(marks.as_chunks::<2>().0)
            .map(|(label, [start, end])| Span {
                label: label.clone(),
                milliseconds: end.saturating_sub(*start) as f64 * tick,
            })
            .collect();
        Ok(Timing { submission, spans })
    }
}

impl Drop for Stopwatch {
    fn drop(&mut self) {
        // SAFETY: запись закончена или не отправлялась.
        unsafe { self.device.raw.destroy_query_pool(self.pool, None) };
    }
}
