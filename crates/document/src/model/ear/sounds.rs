//! Всё, что услышано в файлах и инструментах проекта, и уровни, посчитанные из этого.
use super::{Hears, Levels};
use crate::model::{
    knowledge::{Joining, Told},
    media::MediaContentKey,
    project::PlayedKey,
};
use std::{
    collections::HashMap,
    fmt::Debug,
    sync::{Arc, Mutex, PoisonError},
};

/// Прослушанный файл. Как он разложен по частотам, знает только движок.
pub trait SoundSpectrum: Debug + Send + Sync {
    fn steps_per_second(&self) -> u32;
    /// Мощность звука между двумя частотами в каждом замере, от начала файла.
    fn power_between(&self, low: f32, high: f32) -> Vec<f32>;
}

/// Чей это звук.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundKey {
    /// Файл. Ключ — его содержимое: после перепривязки прежний звук не годится.
    File(MediaContentKey),
    /// Клип с инструментом, который так играет.
    Played(PlayedKey),
}

impl SoundKey {
    /// Ведёт звук файла и звук инструмента разными дорогами к одному ответу.
    pub fn split<Answer>(
        self,
        file: impl FnOnce(MediaContentKey) -> Answer,
        played: impl FnOnce(PlayedKey) -> Answer,
    ) -> Answer {
        match self {
            Self::File(own) => file(own),
            Self::Played(own) => played(own),
        }
    }
}

impl From<MediaContentKey> for SoundKey {
    fn from(file: MediaContentKey) -> Self {
        Self::File(file)
    }
}

impl From<PlayedKey> for SoundKey {
    fn from(played: PlayedKey) -> Self {
        Self::Played(played)
    }
}

/// Чей уровень, между какими частотами и на что откликается. Частоты — битами: так их можно
/// искать.
type LevelsKey = (SoundKey, [u32; 2], Hears);

/// Столько посчитанных уровней помнится. Больше бывает, только пока человек тянет границу частот:
/// тогда счёт просто начинается заново.
const MOST_LEVELS: usize = 64;

#[derive(Debug, Default)]
struct Shelf {
    /// `None` — звук не читается: просить его снова незачем.
    sounds: HashMap<SoundKey, Option<Arc<dyn SoundSpectrum>>>,
    levels: Mutex<HashMap<LevelsKey, Arc<Levels>>>,
}

/// Услышанное. Копия дешёвая.
#[derive(Debug, Clone, Default)]
pub struct HeardSounds(Arc<Shelf>);

/// Равны только копии одного и того же.
impl PartialEq for HeardSounds {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl HeardSounds {
    /// То же и ещё один звук. `None` вместо него — он не читается.
    #[must_use]
    pub fn with(&self, key: impl Into<SoundKey>, sound: Option<Arc<dyn SoundSpectrum>>) -> Self {
        let mut sounds = self.0.sounds.clone();
        sounds.insert(key.into(), sound);
        Self(Arc::new(Shelf {
            sounds,
            levels: Mutex::default(),
        }))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::model) fn in_words(&self) -> impl Iterator<Item = String> {
        let sounds = self.0.sounds.iter();
        sounds.map(|(key, sound)| format!("{key:?}: {sound:?}"))
    }

    /// Услышанное здесь вместе с тем, что выяснила служба, глядя на `seen`: принесла она `told`. `None` — нового ничего.
    pub(in crate::model) fn joined_by(&self, seen: &Self, told: &Self) -> Option<Self> {
        let listed = |own: &Self| -> Vec<(SoundKey, Option<Arc<dyn SoundSpectrum>>)> {
            let sounds = own.0.sounds.iter();
            sounds.map(|(key, sound)| (*key, sound.clone())).collect()
        };
        let [now, seen, told] = [self, seen, told].map(listed);
        let joining = Joining {
            now: &now,
            seen: &seen,
            told: &told,
        };
        let is_same = |one: &Option<_>, other: &Option<_>| match (one, other) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        };
        let sounds = joining.joined(is_same)?.into_iter().collect();
        Some(Self(Arc::new(Shelf {
            sounds,
            levels: Mutex::default(),
        })))
    }

    /// Пробовали ли это уже прослушать.
    pub fn knows(&self, key: impl Into<SoundKey>) -> bool {
        self.0.sounds.contains_key(&key.into())
    }

    /// Уровни звука между двумя частотами.
    pub(in crate::model) fn levels(
        &self,
        sound: SoundKey,
        (low, high): (f32, f32),
        hears: Hears,
    ) -> Told<Arc<Levels>> {
        let key = (sound, [low.to_bits(), high.to_bits()], hears);
        let sound = match self.0.sounds.get(&sound) {
            None => return Told::NotReady,
            // Звук не читается: другого ответа о нём не будет.
            Some(None) => return Told::Exact(None),
            Some(Some(sound)) => sound,
        };
        // Уровни пересчитываемы: чужая паника их не портит.
        let mut known = self.0.levels.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= MOST_LEVELS && !known.contains_key(&key) {
            known.clear();
        }
        let levels = known.entry(key).or_insert_with(|| {
            let power = sound.power_between(low, high);
            Arc::new(Levels::new(&power, sound.steps_per_second(), hears))
        });
        Told::Exact(Some(levels.clone()))
    }
}
