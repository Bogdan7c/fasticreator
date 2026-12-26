//! Насколько подробно писать и о чём: у каждой подсистемы уровень свой.
use crate::codes::{by_code, named_codes};
use std::sync::atomic::{AtomicU8, Ordering};

named_codes! {
    /// Подробность записи. Каждый уровень включает все предыдущие.
    pub enum Level {
        /// Ничего не пишется, и новые кольца не занимаются.
        Off = "off",
        /// Действия, результаты, ошибки, пропуски кадров.
        Events = "events",
        /// Рабочая телеметрия: счётчики, длительности, кеш, очереди.
        Telemetry = "telemetry",
        /// Подробности каждого кадра: проходы, ожидания, расчёты.
        FrameSnapshot = "frame_snapshot",
        /// Всё, что умеет подсистема, пока ищут причину.
        Trace = "trace",
    }
}

named_codes! {
    /// Часть программы, запись которой включают отдельно.
    pub enum Subsystem {
        Interface = "interface",
        Commands = "commands",
        Timeline = "timeline",
        Files = "files",
        Decoding = "decoding",
        Playback = "playback",
        Sound = "sound",
        Synchronization = "synchronization",
        Memory = "memory",
        /// Видеокарта: отправки, проходы, барьеры.
        Card = "card",
        Color = "color",
        Physics = "physics",
        Networks = "networks",
        Cache = "cache",
        Jobs = "jobs",
        Export = "export",
        Tools = "tools",
        Clients = "clients",
    }
}

/// Уровни всех подсистем. Читаются на каждой записи, меняются по воле владельца.
pub(crate) struct Levels([AtomicU8; Subsystem::ALL.len()]);

impl Levels {
    pub fn all_off() -> Self {
        Self(std::array::from_fn(|_| AtomicU8::new(Level::Off as u8)))
    }

    /// Порядок с другими потоками не нужен: опоздавшая на миг запись никому не вредит.
    #[inline]
    pub fn admits(&self, subsystem: Subsystem, level: Level) -> bool {
        self.0[subsystem as usize].load(Ordering::Relaxed) >= level as u8
    }

    pub fn of(&self, subsystem: Subsystem) -> Level {
        let code = self.0[subsystem as usize].load(Ordering::Relaxed);
        by_code(Level::ALL, code).unwrap_or(Level::Off)
    }

    pub fn set(&self, subsystem: Subsystem, level: Level) {
        self.0[subsystem as usize].store(level as u8, Ordering::Relaxed);
    }
}
