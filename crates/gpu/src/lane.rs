//! Полосы видеокарты. Кадр и окно едут по своей, долгие вычисления — по соседней, поэтому нейросеть,
//! занятая минутным клипом, не задерживает плеер. У звука своя: он считается понемногу, но к сроку.
use crate::{
    device::Device,
    error::{Result, Stage},
    queue::{InFlight, Submission},
    tape::Commands,
};
use ash::vk;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, atomic::AtomicU64},
};

/// Кому нужна работа видеокарты.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lane {
    /// Кадр, окно и всё, чего прямо сейчас ждёт человек.
    Picture,
    /// Вычисления, которые уступают кадру.
    Background,
    /// Звук: короткие вычисления, которым нельзя опаздывать.
    Sound,
}

impl Lane {
    pub const ALL: [Self; 3] = [Self::Picture, Self::Background, Self::Sound];

    /// Полосы, законченную работу которых убирает отправка или ожидание в этой полосе. Освобождение чужих
    /// кадров бывает долгим, а звук ждать не может, поэтому он и остальные друг за другом не убирают.
    pub(crate) const fn neighbours(self) -> &'static [Self] {
        match self {
            Self::Picture | Self::Background => &[Self::Picture, Self::Background],
            Self::Sound => &[Self::Sound],
        }
    }

    /// Старшинство внутри одного семейства очередей. Это пожелание: драйвер Radeon (RADV) его не читает и слушает
    /// только старшинство всего семейства.
    const fn priority(self) -> f32 {
        match self {
            Self::Picture | Self::Sound => 1.0,
            Self::Background => 0.0,
        }
    }
}

/// Сколько работ полоса получила с начала программы и сколько из них закончено.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaneProgress {
    pub sent: u64,
    pub finished: u64,
}

impl LaneProgress {
    /// Сколько работ сейчас в пути.
    pub const fn in_flight(self) -> u64 {
        self.sent.saturating_sub(self.finished)
    }
}

/// Где у видеокарты находится очередь полосы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct QueuePlace {
    pub(crate) family: u32,
    pub(crate) index: u32,
}

/// Места очередей. На простой видеокарте они могут совпасть.
#[derive(Clone, Copy, Debug)]
pub(crate) struct QueuePlaces {
    pub(crate) picture: QueuePlace,
    pub(crate) background: QueuePlace,
    pub(crate) sound: QueuePlace,
}

/// Очереди одного семейства, которые открывает программа.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FamilyRequest {
    pub(crate) family: u32,
    /// Старшинство каждой очереди по порядку номеров.
    pub(crate) priorities: Vec<f32>,
}

impl QueuePlaces {
    /// Подбирает остальные очереди к уже выбранной очереди кадра. Фоновой работе лучше всего отдельный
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
        let picture = QueuePlace {
            family: picture,
            index: 0,
        };
        let mut places = Self {
            picture,
            background,
            // Очередь кадра отвечает быстро; за минутным фоновым расчётом звук опоздал бы.
            sound: picture,
        };
        places.sound = places.spare_queue(families).unwrap_or(picture);
        places
    }

    /// Свободная очередь для звука. Сначала семейство, где старшинство ни с кем не общее, затем соседка очереди
    /// кадра и только потом фоновой: у той старшинство низкое, а в одном семействе оно одно на всех.
    ///
    /// Последнее место временное. На Radeon 780M остаётся только оно, и звук идёт со старшинством нейросетей. Лучше
    /// ли ему там, чем за кадром в его очереди, покажет замер на самой карте: `examples/sound_latency.rs`.
    fn spare_queue(&self, families: &[vk::QueueFamilyProperties]) -> Option<QueuePlace> {
        let taken = [self.picture.family, self.background.family];
        let apart = (0u32..).zip(families).find(|(index, family)| {
            family.queue_flags.contains(vk::QueueFlags::COMPUTE) && !taken.contains(index)
        });
        if let Some((family, _)) = apart {
            return Some(QueuePlace { family, index: 0 });
        }
        taken.into_iter().find_map(|family| {
            let index = [self.picture, self.background]
                .iter()
                .filter(|place| place.family == family)
                .map(|place| place.index + 1)
                .max()?;
            let count = families.get(family as usize)?.queue_count;
            (index < count).then_some(QueuePlace { family, index })
        })
    }

    pub(crate) fn of(&self, lane: Lane) -> QueuePlace {
        match lane {
            Lane::Picture => self.picture,
            Lane::Background => self.background,
            Lane::Sound => self.sound,
        }
    }

    /// Какие очереди открыть. Старшинство общей очереди берётся по старшей из её полос.
    pub(crate) fn requests(&self) -> Vec<FamilyRequest> {
        let families = self.families().into_iter();
        families
            .map(|family| {
                let own = Lane::ALL.map(|lane| (self.of(lane), lane.priority()));
                let own = own.iter().filter(|(place, _)| place.family == family);
                let mut priorities = Vec::new();
                for (place, priority) in own {
                    let index = place.index as usize;
                    if priorities.len() <= index {
                        priorities.resize(index + 1, 0.0);
                    }
                    priorities[index] = priority.max(priorities[index]);
                }
                FamilyRequest { family, priorities }
            })
            .collect()
    }

    /// Умеет ли очередь полосы рисовать: отдельный вычислительный блок только считает.
    pub(crate) fn can_draw(&self, lane: Lane) -> bool {
        self.of(lane).family == self.picture.family
    }

    /// Семейства, которым нужна общая память; одно, если полосы из одного семейства.
    pub(crate) fn families(&self) -> Vec<u32> {
        let mut families = Lane::ALL.map(|lane| self.of(lane).family).to_vec();
        families.sort_unstable();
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
    /// Тот же номер для тех, кому полоса чужая: ждать её замка они не вправе.
    pub(crate) sent: AtomicU64,
    /// Последняя отправка, о проходах которой журнал узнает. О работе без подписей он знает только, что она была.
    pub(crate) measured: AtomicU64,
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
            sent: AtomicU64::new(0),
            measured: AtomicU64::new(0),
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
        assert_eq!(
            Lane::ALL.map(|lane| places.can_draw(lane)),
            [true, false, false]
        );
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
        assert_eq!(
            Lane::ALL.map(|lane| places.can_draw(lane)),
            [true, true, true]
        );
    }

    #[test]
    fn single_queue_is_shared() {
        let places = QueuePlaces::choose(&[family(DRAWS, 1)], 0);
        assert_eq!(places.background, places.picture);
        assert_eq!(places.sound, places.picture);
        assert_eq!(requests(&places), [(0, vec![1.0])]);
    }

    fn requests(places: &QueuePlaces) -> Vec<(u32, Vec<f32>)> {
        let requests = places.requests().into_iter();
        requests
            .map(|request| (request.family, request.priorities))
            .collect()
    }

    /// Очереди кадра и фона те же, что и без звука, где бы ни нашлось место звуку.
    #[test]
    fn sound_takes_the_best_spare_queue_and_moves_nobody() {
        const COUNTS: vk::QueueFlags = vk::QueueFlags::COMPUTE;
        let at = |family, index| QueuePlace { family, index };
        // Radeon: свободна только очередь рядом с фоновой.
        let radeon = QueuePlaces::choose(&[family(DRAWS, 1), family(COUNTS, 4)], 0);
        assert_eq!(radeon.sound, at(1, 1));
        assert_eq!(requests(&radeon), [(0, vec![1.0]), (1, vec![0.0, 1.0])]);
        // Рядом с кадром старшинство выше фонового.
        let wide = QueuePlaces::choose(&[family(DRAWS, 16), family(COUNTS, 8)], 0);
        assert_eq!((wide.background, wide.sound), (at(1, 0), at(0, 1)));
        assert_eq!(requests(&wide), [(0, vec![1.0, 1.0]), (1, vec![0.0])]);
        // Отдельное семейство лучше всего: его старшинство ни от кого не зависит.
        let families = [family(DRAWS, 2), family(COUNTS, 1), family(COUNTS, 1)];
        let apart = QueuePlaces::choose(&families, 0);
        assert_eq!((apart.background, apart.sound), (at(1, 0), at(2, 0)));
        assert_eq!(apart.families(), [0, 1, 2]);
        // Обе очереди заняты: звук делит ту, что отвечает быстрее.
        let tight = QueuePlaces::choose(&[family(DRAWS, 2)], 0);
        assert_eq!((tight.background, tight.sound), (at(0, 1), at(0, 0)));
        assert_eq!(requests(&tight), [(0, vec![1.0, 0.0])]);
    }
}
