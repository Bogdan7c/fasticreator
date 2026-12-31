//! Кеши движка глазами журнала: сколько раз за кадр ответ был готов, а сколько раз его пришлось считать.
use trace::{FrameTrace, Label, Level, Subsystem, Value};

/// Один кеш за один кадр. Кеш, в который не заглядывали, не упоминается.
pub static LOOKED: Label = Label::new(Subsystem::Cache, Level::Telemetry, "cache.looked")
    .with_values(&["cache", "hits", "misses"]);

/// Какой именно кеш. Числа не переставляют: по ним читают и старые записи. Дальше пяти — у движка редактора
/// (`crates/engine/src/journal.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cache {
    /// Кадр файла, уже лежащий в видеопамяти.
    DecodedFrame = 1,
    /// Картинка неподвижного титра.
    Title = 2,
    /// Картинка неподвижной маски.
    Mask = 3,
    /// Готовая склейка дорожек с диска.
    ReadyFrame = 4,
    /// Таблица цвета, уже лежащая в видеопамяти.
    ColorTable = 5,
}

/// Счёт обращений к одному кешу с прошлого кадра.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lookups {
    hits: u32,
    misses: u32,
}

impl Lookups {
    pub(crate) const fn hit(&mut self) {
        self.hits += 1;
    }

    pub(crate) const fn miss(&mut self) {
        self.misses += 1;
    }

    /// Пишет накопленное о кадре и начинает счёт заново.
    pub(crate) fn tell(&mut self, cache: Cache, frame: FrameTrace) {
        let Self { hits, misses } = std::mem::take(self);
        if hits + misses > 0 {
            trace::event(&LOOKED)
                .about(frame.work)
                .value(Value::code(cache as i64))
                .value(Value::count(hits.into()))
                .value(Value::count(misses.into()))
                .sample();
        }
    }
}
