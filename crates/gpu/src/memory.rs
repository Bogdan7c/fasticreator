//! Учёт видеопамяти по назначению. Декодеры, холсты и кеши делят одну память, поэтому и
//! считаются в одном месте: только так можно решить, что освободить первым.
use crate::{device::Device, queue::Gpu};
use ash::{ext, vk};
use std::sync::{
    Arc,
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
    /// Поверхности декодеров. Их выделяет не Vulkan, поэтому размер сообщает владелец.
    Decoder,
}

impl Purpose {
    pub const ALL: [Self; 7] = [
        Self::Canvas,
        Self::Picture,
        Self::Source,
        Self::Table,
        Self::Interface,
        Self::Transfer,
        Self::Decoder,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Canvas => "Canvases",
            Self::Picture => "Pictures",
            Self::Source => "Sources",
            Self::Table => "Tables",
            Self::Interface => "Interface",
            Self::Transfer => "Transfers",
            Self::Decoder => "Decoders",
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

fn read_allowance(device: &Device) -> Allowance {
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
    // SAFETY: видеокарта принадлежит живому экземпляру; расширение включено.
    unsafe {
        device
            .instance
            .get_physical_device_memory_properties2(device.physical, &mut properties);
    }
    let heaps = properties.memory_properties.memory_heap_count as usize;
    Allowance {
        budget: budget.heap_budget[..heaps].iter().sum(),
        used: budget.heap_usage[..heaps].iter().sum(),
    }
}

pub(crate) const BUDGET_EXTENSION: &std::ffi::CStr = ext::memory_budget::NAME;
