//! Всё, что услышано в файлах проекта, и уровни, посчитанные из этого.
use super::{Hears, Levels};
use crate::model::{
    knowledge::{Joining, Told},
    media::MediaContentKey,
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

/// Чей уровень, между какими частотами и на что откликается. Частоты — битами: так их можно
/// искать.
type LevelsKey = (MediaContentKey, [u32; 2], Hears);

/// Столько посчитанных уровней помнится. Больше бывает, только пока человек тянет границу частот:
/// тогда счёт просто начинается заново.
const MOST_LEVELS: usize = 64;

#[derive(Debug, Default)]
struct Shelf {
    /// `None` — файл не читается: просить его снова незачем.
    files: HashMap<MediaContentKey, Option<Arc<dyn SoundSpectrum>>>,
    levels: Mutex<HashMap<LevelsKey, Arc<Levels>>>,
}

/// Услышанное. Копия дешёвая. Ключ — содержимое файла: после перепривязки прежний звук не годится.
#[derive(Debug, Clone, Default)]
pub struct HeardSounds(Arc<Shelf>);

/// Равны только копии одного и того же.
impl PartialEq for HeardSounds {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl HeardSounds {
    /// То же и ещё один файл. `None` вместо звука — файл не читается.
    #[must_use]
    pub fn with(&self, file: MediaContentKey, sound: Option<Arc<dyn SoundSpectrum>>) -> Self {
        let mut files = self.0.files.clone();
        files.insert(file, sound);
        Self(Arc::new(Shelf {
            files,
            levels: Mutex::default(),
        }))
    }

    /// Услышанное здесь вместе с тем, что выяснила служба, глядя на `seen`: принесла она `told`. `None` — нового ничего.
    pub(in crate::model) fn joined_by(&self, seen: &Self, told: &Self) -> Option<Self> {
        let listed = |own: &Self| -> Vec<(MediaContentKey, Option<Arc<dyn SoundSpectrum>>)> {
            let files = own.0.files.iter();
            files.map(|(file, sound)| (*file, sound.clone())).collect()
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
        let files = joining.joined(is_same)?.into_iter().collect();
        Some(Self(Arc::new(Shelf {
            files,
            levels: Mutex::default(),
        })))
    }

    /// Пробовали ли уже этот файл прослушать.
    pub fn knows(&self, file: MediaContentKey) -> bool {
        self.0.files.contains_key(&file)
    }

    /// Уровни файла между двумя частотами.
    pub(in crate::model) fn levels(
        &self,
        file: MediaContentKey,
        (low, high): (f32, f32),
        hears: Hears,
    ) -> Told<Arc<Levels>> {
        let sound = match self.0.files.get(&file) {
            None => return Told::NotReady,
            // Файл не читается: другого ответа о нём не будет.
            Some(None) => return Told::Exact(None),
            Some(Some(sound)) => sound,
        };
        let key = (file, [low.to_bits(), high.to_bits()], hears);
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
