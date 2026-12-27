//! Состояние записи для индикатора: идёт ли, куда, сколько занято, чего стоит, что пропущено и почему
//! какого-то числа нет.
use crate::{
    disk::DiskStatus,
    forms::named_kinds,
    fragments::{FragmentInfo, PinRefused},
};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Status {
    pub memory: MemoryStatus,
    pub disk: DiskStatus,
    pub fragments: Vec<FragmentInfo>,
    /// Сколько срабатываний осталось без фрагмента и почему — у последнего.
    pub refused_fragments: u64,
    pub last_refusal: Option<PinRefused>,
    /// Сколько фрагментов рекордер завёл сам и сам же отпустил, чтобы нашлось место новым.
    pub replaced_fragments: u64,
    /// Просьбы закрепить, слившиеся с такой же ещё не обслуженной.
    pub merged_requests: u64,
    pub cost: Cost,
    /// Включено что-то дороже обычной телеметрии: подробности кадров или захват.
    pub is_deep: bool,
    /// Чего здесь нет и почему.
    pub unavailable: Vec<Unavailable>,
}

impl Status {
    /// Пишется ли хоть куда-нибудь.
    pub fn is_recording(&self) -> bool {
        self.memory.is_on || self.disk.state.is_active()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MemoryStatus {
    pub is_on: bool,
    pub rings_bytes: u64,
    pub rings_limit: u64,
    /// Сколько последних миллисекунд помнится целиком. `None` — с самого начала: ещё ничего не вытеснено.
    pub remembers_ms: Option<u64>,
    pub records: u64,
    /// Вытеснено новыми записями. Для памяти это обычный ход дел, а не поломка.
    pub displaced: u64,
    /// Не записано вовсе: потокам не хватило колец.
    pub unplaced: u64,
    pub threads: usize,
    pub threads_limit: usize,
    pub pinned_bytes: u64,
    pub pinned_limit: u64,
    pub captured_bytes: u64,
    pub captured_limit: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Cost {
    pub records_per_second: u64,
    /// Какую долю одного ядра занимает собирающий поток, в тысячных.
    pub collector_permille: u32,
    /// То же у пишущего на диск.
    pub disk_permille: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Unavailable {
    pub metric: Metric,
    pub why: WhyUnavailable,
}

named_kinds! {
    pub enum Metric {
        /// Свободное место на носителе.
        FreeSpace = "free_space",
        /// Сколько времени запись отнимает у самих пишущих потоков.
        CostOnWriters = "cost_on_writers",
        /// Время устройства на часах процессора.
        DeviceTime = "device_time",
        /// Скорость и загрузка за последнюю секунду.
        Rates = "rates",
        /// Занятое журналом место на диске.
        DiskUse = "disk_use",
    }
}

named_kinds! {
    pub enum WhyUnavailable {
        /// Хранилище этого не сообщает.
        StorageDoesNotSay = "storage_does_not_say",
        /// Замер стоил бы дороже самой записи.
        MeasuringCostsMore = "measuring_costs_more",
        /// Часы устройства ни разу не сверяли.
        ClocksNotCompared = "clocks_not_compared",
        /// Запись только началась.
        NotMeasuredYet = "not_measured_yet",
        /// Приёмник выключен или ещё ничего не писал.
        NothingWritten = "nothing_written",
    }
}
