//! Чем считать для клиентов ядра.
use crate::{
    shelves::{FootageLooks, Shelves},
    sound_graphs::{SoundChoices, SoundGraphs},
};
use kernel::reasons;
use media_engine::{Gpu, Validation, films::FilmStyle};
use protocol::{Refusal, RefusalCode};
use std::sync::{Mutex, PoisonError};

/// Видеокарта, полки готового и чем писать недостающие кадры. Копия стоит нескольких указателей.
#[derive(Clone)]
pub struct Kit {
    pub gpu: Gpu,
    pub shelves: Shelves,
    /// Чем писать кадры, которых монтажу не хватает впрок.
    pub prepared: FilmStyle,
}

/// Кто знает, чем сейчас считать. Настройки человек меняет на ходу, поэтому спрашивают перед каждой работой.
pub trait Workshop: Send + Sync {
    /// Зовут из потока клиента: открыть видеокарту здесь можно.
    fn kit(&self) -> Result<Kit, Refusal>;

    /// Есть ли надежда, что [`kit`](Self::kit) ответит. Ничего не открывает.
    fn ready(&self) -> Result<(), Refusal> {
        Ok(())
    }
}

/// Видеокарта и полки окна. Кладёт их сюда само окно: что на них лежит и как человек просил считать, знает только оно.
#[derive(Default)]
pub struct LentCard(Mutex<Option<Kit>>);

impl LentCard {
    /// Графы звука у порта свои. Окно не ждёт сборки шейдеров и подменяет её, а здесь ждут, зато отсчёты те же, что в файле.
    pub fn lend(&self, gpu: &Gpu, shelves: &Shelves, prepared: FilmStyle) {
        let mut lent = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let choices = *shelves.sounds.choices();
        let former = lent.take().map(|former| former.shelves.sounds);
        let sounds = former.filter(|sounds| *sounds.choices() == choices);
        *lent = Some(Kit {
            gpu: gpu.clone(),
            shelves: Shelves {
                sounds: sounds.unwrap_or_else(|| SoundGraphs::of_helper(gpu.clone(), choices)),
                ..shelves.clone()
            },
            prepared,
        });
    }

    /// Окно закрывается и забирает своё.
    pub fn take_back(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

impl Workshop for LentCard {
    fn kit(&self) -> Result<Kit, Refusal> {
        let lent = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lent.clone()
            .ok_or_else(|| Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE))
    }

    fn ready(&self) -> Result<(), Refusal> {
        self.kit().map(drop)
    }
}

/// Своя видеокарта службы без окна. Открывается первой просьбой: правкам и сценариям без кадров она не нужна.
pub struct OwnCard {
    looks: FootageLooks,
    sound: SoundChoices,
    /// Чем писать недостающие кадры: лучший способ у каждой карты свой.
    style: Box<dyn Fn(&Gpu) -> FilmStyle + Send + Sync>,
    opened: Mutex<Option<Kit>>,
}

impl OwnCard {
    /// `looks` и `sound` — как человек просил улучшать кадры и считать звук.
    pub fn new(
        looks: FootageLooks,
        sound: SoundChoices,
        style: impl Fn(&Gpu) -> FilmStyle + Send + Sync + 'static,
    ) -> Self {
        Self {
            looks,
            sound,
            style: Box::new(style),
            opened: Mutex::default(),
        }
    }
}

impl Workshop for OwnCard {
    /// Не открылась — в следующий раз пробуют снова: драйвер могли поставить, а видеокарту освободить.
    fn kit(&self) -> Result<Kit, Refusal> {
        let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kit) = &*opened {
            return Ok(kit.clone());
        }
        let gpu = Gpu::headless(Validation::from_environment()).map_err(|error| {
            Refusal::new(RefusalCode::Unavailable)
                .because(reasons::CARD_NOT_OPENED)
                .with("why", error.to_string())
        })?;
        let shelves = Shelves {
            sounds: SoundGraphs::of_helper(gpu.clone(), self.sound),
            ..Shelves::of_system(self.looks)
        };
        let prepared = (self.style)(&gpu);
        Ok(opened
            .insert(Kit {
                gpu,
                shelves,
                prepared,
            })
            .clone())
    }
}
