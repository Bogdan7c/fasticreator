//! Две полосы видеокарты. Кадр и окно едут по своей, долгие вычисления — по соседней,
//! поэтому нейросеть, занятая минутным клипом, не задерживает плеер.
use crate::{
    device::Device,
    error::{Result, Stage},
    queue::{InFlight, Submission},
    tape::Commands,
};
use ash::vk;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

/// Кому нужна работа видеокарты.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lane {
    /// Кадр, окно и всё, чего прямо сейчас ждёт человек.
    Picture,
    /// Вычисления, которые уступают кадру.
    Background,
}

impl Lane {
    pub(crate) const ALL: [Self; 2] = [Self::Picture, Self::Background];
}

/// Где у видеокарты находится очередь полосы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct QueuePlace {
    pub(crate) family: u32,
    pub(crate) index: u32,
}

/// Места обеих очередей. На простой видеокарте они могут совпасть.
#[derive(Clone, Copy, Debug)]
pub(crate) struct QueuePlaces {
    pub(crate) picture: QueuePlace,
    pub(crate) background: QueuePlace,
}

impl QueuePlaces {
    /// Подбирает фоновую очередь к уже выбранной очереди кадра. Лучше всего отдельный
    /// вычислительный блок: он работает одновременно с рисованием.
    pub(crate) fn choose(families: &[vk::QueueFamilyProperties], picture: u32) -> Self {
        let separate = (0u32..).zip(families).find(|(_, family)| {
            family.queue_flags.contains(vk::QueueFlags::COMPUTE)
                && !family.queue_flags.contains(vk::QueueFlags::GRAPHICS)
        });
        let own_queues = families
            .get(picture as usize)
            .map_or(1, |family| family.queue_count);
        let background = match separate {
            Some((family, _)) => QueuePlace { family, index: 0 },
            None => QueuePlace {
                family: picture,
                index: u32::from(own_queues > 1),
            },
        };
        Self {
            picture: QueuePlace {
                family: picture,
                index: 0,
            },
            background,
        }
    }

    pub(crate) fn of(&self, lane: Lane) -> QueuePlace {
        match lane {
            Lane::Picture => self.picture,
            Lane::Background => self.background,
        }
    }

    /// Умеет ли очередь полосы рисовать: отдельный вычислительный блок только считает.
    pub(crate) fn can_draw(&self, lane: Lane) -> bool {
        self.of(lane).family == self.picture.family
    }

    /// Семейства, которым нужна общая память; одно, если полосы из одного семейства.
    pub(crate) fn families(&self) -> Vec<u32> {
        let mut families = vec![self.picture.family, self.background.family];
        families.dedup();
        families
    }
}

/// Очередь Vulkan: работать с ней разрешено одному потоку за раз. Полосы с общей очередью
/// держат один и тот же замок.
pub(crate) type SharedQueue = Arc<Mutex<vk::Queue>>;

/// Состояние одной полосы.
pub(crate) struct LaneState {
    /// Работа, которую видеокарта ещё читает.
    pub(crate) in_flight: Mutex<VecDeque<InFlight>>,
    /// Держат, пока ресурсы законченной работы уничтожаются. Кто дождался этого замка, может
    /// быть уверен, что соседний поток уже ничего из них не держит.
    pub(crate) releasing: Mutex<()>,
    /// Отработавшие буферы команд для следующих записей.
    pub(crate) idle: Mutex<Vec<Commands>>,
    pub(crate) queue: SharedQueue,
    /// Номер последней отправки. Замок держат всю отправку: номера обязаны идти по порядку.
    pub(crate) last: Mutex<u64>,
    /// Счётчик, который видеокарта поднимает до номера каждой законченной отправки.
    pub(crate) progress: vk::Semaphore,
}

impl LaneState {
    pub(crate) fn open(device: &Device, queue: SharedQueue) -> Result<Self> {
        let mut kind =
            vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
        // SAFETY: устройство живо; счётчик освобождает владелец полосы.
        let progress =
            unsafe { device.raw.create_semaphore(&info, None) }.stage("счётчик готовности")?;
        Ok(Self {
            in_flight: Mutex::default(),
            releasing: Mutex::default(),
            idle: Mutex::default(),
            queue,
            last: Mutex::new(0),
            progress,
        })
    }

    /// До какого номера видеокарта уже дошла.
    pub(crate) fn done(&self, device: &Device) -> Result<u64> {
        // SAFETY: счётчик живёт вместе с полосой.
        unsafe { device.raw.get_semaphore_counter_value(self.progress) }
            .stage("проверка готовности")
    }

    /// Ожидание этой отправки другой записью.
    pub(crate) fn wait_info(&self, submission: Submission) -> vk::SemaphoreSubmitInfo<'static> {
        vk::SemaphoreSubmitInfo::default()
            .semaphore(self.progress)
            .value(submission.number)
            .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn family(flags: vk::QueueFlags, count: u32) -> vk::QueueFamilyProperties {
        vk::QueueFamilyProperties::default()
            .queue_flags(flags)
            .queue_count(count)
    }

    const DRAWS: vk::QueueFlags = vk::QueueFlags::from_raw(
        vk::QueueFlags::GRAPHICS.as_raw() | vk::QueueFlags::COMPUTE.as_raw(),
    );

    #[test]
    fn background_takes_the_separate_compute_block() {
        let places =
            QueuePlaces::choose(&[family(DRAWS, 1), family(vk::QueueFlags::COMPUTE, 4)], 0);
        assert_eq!(
            places.background,
            QueuePlace {
                family: 1,
                index: 0
            }
        );
        assert_eq!(places.families(), [0, 1]);
        // Барьер не вправе называть ступени рисования там, где рисовать нечем.
        assert_eq!(Lane::ALL.map(|lane| places.can_draw(lane)), [true, false]);
    }

    #[test]
    fn background_takes_the_second_queue_of_the_same_block() {
        let places = QueuePlaces::choose(&[family(DRAWS, 2)], 0);
        assert_eq!(
            places.background,
            QueuePlace {
                family: 0,
                index: 1
            }
        );
        assert_eq!(places.families(), [0]);
        assert_eq!(Lane::ALL.map(|lane| places.can_draw(lane)), [true, true]);
    }

    #[test]
    fn single_queue_is_shared() {
        let places = QueuePlaces::choose(&[family(DRAWS, 1)], 0);
        assert_eq!(places.background, places.picture);
    }
}
