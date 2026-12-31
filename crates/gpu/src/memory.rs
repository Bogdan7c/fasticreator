//! Учёт видеопамяти по назначению. Декодеры, холсты и кеши делят одну память, поэтому и
//! считаются в одном месте: только так можно решить, что освободить первым.
use crate::{
    device::Device,
    error::{GpuError, Result},
    journal,
    queue::Gpu,
};
use ash::{ext, vk};
use std::sync::{
    Arc, Mutex, PoisonError, Weak,
    atomic::{AtomicU64, Ordering},
};

/// Для чего занята память.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Purpose {
    /// Временные холсты сборки кадра.
    Canvas,
    /// Готовые кадры и миниатюры, которые показывает окно.
    Picture,
    /// Загруженные исходники: титры, фотографии, кадры программного декодера.
    Source,
    /// Таблицы цвета и другие данные эффектов.
    Table,
    /// Шрифты и значки.
    Interface,
    /// Вершины, индексы и загрузка картинок.
    Transfer,
    /// Веса нейросетей.
    Model,
    /// Рабочие буферы нейросетей и их состояние между кусками.
    Tensor,
    /// Состояние частиц и других расчётов: оно переживает кадр.
    Simulation,
    /// Блоки звука и состояние его обработки.
    Sound,
    /// Поверхности декодеров. Их выделяет не Vulkan, поэтому размер сообщает владелец.
    Decoder,
    /// Снимки кадра изнутри для чёрного ящика. Ноль, пока человек захвата не просил.
    Capture,
}

impl Purpose {
    pub const ALL: [Self; 12] = [
        Self::Canvas,
        Self::Picture,
        Self::Source,
        Self::Table,
        Self::Interface,
        Self::Transfer,
        Self::Model,
        Self::Tensor,
        Self::Simulation,
        Self::Sound,
        Self::Decoder,
        Self::Capture,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Canvas => "Canvases",
            Self::Picture => "Pictures",
            Self::Source => "Sources",
            Self::Table => "Tables",
            Self::Interface => "Interface",
            Self::Transfer => "Transfers",
            Self::Model => "Neural models",
            Self::Tensor => "Neural workspace",
            Self::Simulation => "Simulations",
            Self::Sound => "Sound",
            Self::Decoder => "Decoders",
            Self::Capture => "Captured moments",
        }
    }
}

/// Занятые байты по назначению.
#[derive(Default)]
pub(crate) struct Ledger([AtomicU64; Purpose::ALL.len()]);

impl Ledger {
    pub(crate) fn add(&self, purpose: Purpose, bytes: u64) {
        self.0[purpose as usize].fetch_add(bytes, Ordering::Relaxed);
    }

    pub(crate) fn remove(&self, purpose: Purpose, bytes: u64) {
        self.0[purpose as usize].fetch_sub(bytes, Ordering::Relaxed);
    }

    pub(crate) fn total(&self) -> u64 {
        let taken = self.0.iter();
        taken.map(|bytes| bytes.load(Ordering::Relaxed)).sum()
    }
}

/// Сколько памяти занято сейчас.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryReport {
    used: [u64; Purpose::ALL.len()],
    /// Сколько памяти система готова дать программе и сколько та уже взяла.
    /// `None`: драйвер об этом не сообщает.
    pub allowance: Option<Allowance>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowance {
    pub budget: u64,
    pub used: u64,
}

impl MemoryReport {
    pub fn used(&self, purpose: Purpose) -> u64 {
        self.used[purpose as usize]
    }

    pub fn total(&self) -> u64 {
        self.used.iter().sum()
    }
}

impl Allowance {
    /// Какая доля дозволенного занята. `None` — драйвер назвал нулевой бюджет, и сказать нечего.
    pub fn share(self) -> Option<f64> {
        (self.budget > 0).then(|| self.used as f64 / self.budget as f64)
    }
}

/// На сколько должно измениться занятое, чтобы о заполнении сказали снова: на сотую долю бюджета. Порог беды выбирает человек целыми
/// процентами, и чаще записи ему ничего не прибавят.
const TOLD_EVERY: u64 = 100;

/// Когда в последний раз смотрели, сколько видеопамяти занято. Спрашивать драйвер при каждом выделении дорого, поэтому сначала
/// смотрят на свой счёт.
#[derive(Default)]
pub(crate) struct Fullness {
    /// Сколько было занято нами в прошлый раз.
    seen: AtomicU64,
    /// Насколько оно должно измениться, чтобы посмотреть снова. Ноль — ещё не смотрели.
    step: AtomicU64,
}

impl Device {
    /// Занятого стало больше: если намного, журнал узнаёт, какая доля дозволенного занята. Порог беды стоит у того, кто читает
    /// журнал.
    pub(crate) fn note_fullness(&self) {
        if !self.reports_budget || !trace::is_recorded(&journal::FILLED) {
            return;
        }
        let taken = self.ledger.total();
        let Fullness { seen, step } = &self.fullness;
        let changed = taken.abs_diff(seen.load(Ordering::Relaxed));
        if changed < step.load(Ordering::Relaxed) {
            return;
        }
        let allowance = read_allowance(self);
        // Двое разом скажут одно и то же дважды: замка ради этого не держат.
        seen.store(taken, Ordering::Relaxed);
        let next = (allowance.budget / TOLD_EVERY).max(1);
        step.store(next, Ordering::Relaxed);
        journal::filled(allowance);
    }
}

/// Запись о памяти, которую выделил не Vulkan. Исчезает вместе со значением.
pub struct Reservation {
    purpose: Purpose,
    bytes: u64,
    device: Arc<Device>,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.device.ledger.remove(self.purpose, self.bytes);
    }
}

impl Gpu {
    /// Учитывает чужую память в общем бюджете.
    pub fn reserve(&self, purpose: Purpose, bytes: u64) -> Reservation {
        self.device().ledger.add(purpose, bytes);
        self.device().note_fullness();
        Reservation {
            purpose,
            bytes,
            device: self.device().clone(),
        }
    }

    pub fn memory(&self) -> MemoryReport {
        let device = self.device();
        MemoryReport {
            used: Purpose::ALL
                .map(|purpose| device.ledger.0[purpose as usize].load(Ordering::Relaxed)),
            allowance: device.reports_budget.then(|| read_allowance(device)),
        }
    }
}

/// Запас, который можно освободить, если память нужнее другим: например, веса моделей,
/// которыми сейчас никто не пользуется.
pub trait Evictable: Send + Sync {
    /// Освобождает не меньше `wanted` байт, если есть что, и говорит, сколько вышло. То, что
    /// сейчас в работе, трогать нельзя. Зовут из любого потока, в том числе из середины
    /// выделения памяти, поэтому ждать чужие замки здесь тоже нельзя.
    fn release_unused(&self, wanted: u64) -> u64;
}

/// Все, кого можно попросить освободить память.
#[derive(Default)]
pub(crate) struct Evictors(Mutex<Vec<Weak<dyn Evictable>>>);

impl Evictors {
    fn add(&self, evictable: Weak<dyn Evictable>) {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.retain(|other| other.strong_count() > 0);
        known.push(evictable);
    }

    /// Просит по очереди, пока не наберётся `wanted`. Говорит, сколько освободилось.
    pub(crate) fn release(&self, wanted: u64) -> u64 {
        // Замок отпускаем до просьбы: освобождение само доходит до учёта памяти.
        let known: Vec<_> = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        let mut released = 0;
        for evictable in known {
            if released >= wanted {
                break;
            }
            released += evictable.release_unused(wanted - released);
        }
        released
    }
}

/// Какую долю дозволенной памяти фоновая работа оставляет кадру и декодерам: одна восьмая.
const PICTURE_SHARE: u64 = 8;

/// Сколько байт не хватает фоновой работе, чтобы занять `wanted` и не потеснить кадр.
fn shortage(allowance: Allowance, wanted: u64) -> u64 {
    let ceiling = allowance.budget - allowance.budget / PICTURE_SHARE;
    (allowance.used + wanted).saturating_sub(ceiling)
}

impl Gpu {
    /// Запоминает запас, который можно вытеснить. Держит слабую ссылку.
    pub fn add_evictable(&self, evictable: Weak<dyn Evictable>) {
        self.device().evictors.add(evictable);
    }

    /// Готовит место для фоновой работы в общем бюджете. Если свободного мало, вытесняет
    /// ненужные запасы; если не вышло, отказывает заранее, не доводя до нехватки кадр.
    pub fn make_room(&self, wanted: u64) -> Result<()> {
        // Законченная работа могла ещё держать то, что собираемся вытеснить.
        self.collect()?;
        let Some(allowance) = self.memory().allowance else {
            // Драйвер о бюджете молчит: нехватку покажет само выделение.
            return Ok(());
        };
        let missing = shortage(allowance, wanted);
        if missing == 0 {
            return Ok(());
        }
        let released = self.device().evictors.release(missing);
        journal::evicted(missing, released);
        if released >= missing {
            return Ok(());
        }
        // Назначение памяти здесь ещё не названо: место готовят под работу целиком.
        journal::exhausted(None, wanted, allowance.used);
        Err(GpuError::OutOfMemory(format!(
            "нужно ещё {} МБ, а остаток занят кадром и декодерами",
            (missing - released).div_ceil(1 << 20)
        )))
    }
}

/// Складывает только память самой видеокарты. У отдельной карты рядом есть ещё обычная память
/// компьютера: свободная, она скрыла бы, что собственная уже забита.
fn own_memory(
    properties: &vk::PhysicalDeviceMemoryProperties,
    budget: &vk::PhysicalDeviceMemoryBudgetPropertiesEXT<'_>,
) -> Allowance {
    let heaps = properties.memory_heaps_as_slice().iter();
    heaps
        .zip(budget.heap_budget.iter().zip(&budget.heap_usage))
        .filter(|(heap, _)| heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
        .fold(
            Allowance { budget: 0, used: 0 },
            |sum, (_, (budget, used))| Allowance {
                budget: sum.budget + budget,
                used: sum.used + used,
            },
        )
}

fn read_allowance(device: &Device) -> Allowance {
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
    // SAFETY: видеокарта принадлежит живому экземпляру; расширение включено.
    unsafe {
        device
            .instance
            .get_physical_device_memory_properties2(device.physical, &mut properties);
    }
    let known = properties.memory_properties;
    let allowance = own_memory(&known, &budget);
    Allowance {
        // Освобождённое место остаётся у нашего распределителя: драйвер считает его занятым,
        // а новой работе оно доступно сразу.
        used: allowance.used.saturating_sub(device.spare_bytes()),
        ..allowance
    }
}

pub(crate) const BUDGET_EXTENSION: &std::ffi::CStr = ext::memory_budget::NAME;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Validation, journal::tests::listen};
    use std::sync::atomic::AtomicU64;
    use trace::{Level, Number};

    /// Запас известного размера.
    struct Shelf(AtomicU64);

    impl Evictable for Shelf {
        fn release_unused(&self, wanted: u64) -> u64 {
            let taken = self.0.load(Ordering::Relaxed).min(wanted);
            self.0.fetch_sub(taken, Ordering::Relaxed);
            taken
        }
    }

    fn weak(shelf: &Arc<Shelf>) -> Weak<dyn Evictable> {
        let shared: Arc<dyn Evictable> = shelf.clone();
        Arc::downgrade(&shared)
    }

    /// Первое же выделение называет занятую долю, и она та же, что в отчёте о памяти. Мелочь вслед за ним журнал не засоряет, а заметная
    /// прибавка говорит снова.
    #[test]
    fn the_journal_is_told_how_full_the_card_is() {
        let journal = listen(Level::Events);
        let card = Gpu::headless(Validation::Off).unwrap();
        let shares = || -> Vec<f64> {
            let told = journal.told(&journal::FILLED);
            let shares = told.iter().map(|one| one.value("share").unwrap().number);
            shares
                .map(|share| match share {
                    Number::Real(share) => share,
                    Number::Whole(_) => panic!("доля не целая"),
                })
                .collect()
        };
        let first = card.create_storage(Purpose::Simulation, 4096).unwrap();
        let allowance = card.memory().allowance.unwrap();
        let [share] = shares()[..] else {
            panic!("{:?}", shares());
        };
        assert!((share - allowance.share().unwrap()).abs() < 0.01);
        let second = card.create_storage(Purpose::Simulation, 4096).unwrap();
        assert_eq!(shares().len(), 1, "мелочь");
        let decoder = card.reserve(Purpose::Decoder, allowance.budget / 50);
        assert_eq!(shares().len(), 2);
        drop((first, second, decoder));
        // Освободили и снова заняли: занятое падало, и сказать о нём снова есть что.
        let _again = card.create_storage(Purpose::Simulation, 4096).unwrap();
        assert_eq!(shares().len(), 3);
    }

    #[test]
    fn background_work_leaves_room_for_the_picture() {
        let allowance = Allowance {
            budget: 800,
            used: 600,
        };
        assert_eq!(shortage(allowance, 100), 0);
        assert_eq!(shortage(allowance, 150), 50);
    }

    #[test]
    fn free_system_memory_does_not_hide_a_full_card() {
        let mut properties = vk::PhysicalDeviceMemoryProperties {
            memory_heap_count: 2,
            ..Default::default()
        };
        properties.memory_heaps[0].flags = vk::MemoryHeapFlags::DEVICE_LOCAL;
        let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
        budget.heap_budget[..2].copy_from_slice(&[800, 9000]);
        budget.heap_usage[..2].copy_from_slice(&[790, 5]);
        let full = Allowance {
            budget: 800,
            used: 790,
        };
        assert_eq!(own_memory(&properties, &budget), full);
    }

    #[test]
    fn eviction_asks_only_as_many_as_needed() {
        let (first, second) = (
            Arc::new(Shelf(AtomicU64::new(100))),
            Arc::new(Shelf(AtomicU64::new(100))),
        );
        let evictors = Evictors::default();
        evictors.add(weak(&first));
        evictors.add(weak(&second));
        assert_eq!(evictors.release(60), 60);
        assert_eq!(second.0.load(Ordering::Relaxed), 100);
        assert_eq!(evictors.release(100), 100);
        assert_eq!(second.0.load(Ordering::Relaxed), 40);
        assert_eq!(evictors.release(1000), 40);
    }

    #[test]
    fn gone_shelves_are_forgotten() {
        let evictors = Evictors::default();
        evictors.add(weak(&Arc::new(Shelf(AtomicU64::new(100)))));
        assert_eq!(evictors.release(10), 0);
    }
}
