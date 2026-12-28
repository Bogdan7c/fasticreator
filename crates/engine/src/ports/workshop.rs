//! Чем считать для клиентов ядра.
use crate::{
    shelves::{FootageLooks, Shelves},
    sound_graphs::{SoundChoices, SoundGraphs},
};
use gpu::{GpuError, GpuFault};
use kernel::reasons;
use media_engine::{Gpu, Validation, films::FilmStyle};
use protocol::{Refusal, RefusalCode};
use std::sync::{Arc, Mutex, PoisonError};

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

/// Мастерская, которая перед каждой работой узнаёт, как человек просит улучшать кадры. Настройку мог сменить и тот, кто просит
/// кадр, причём мгновением раньше: ждать, пока о ней вспомнит окно, ему незачем.
pub struct AsAsked<Shop> {
    shop: Arc<Shop>,
    looks: Box<dyn Fn() -> FootageLooks + Send + Sync>,
}

impl<Shop: Workshop> AsAsked<Shop> {
    pub fn new(shop: Arc<Shop>, looks: impl Fn() -> FootageLooks + Send + Sync + 'static) -> Self {
        Self {
            shop,
            looks: Box::new(looks),
        }
    }
}

impl<Shop: Workshop> Workshop for AsAsked<Shop> {
    fn kit(&self) -> Result<Kit, Refusal> {
        let kit = self.shop.kit()?;
        Ok(Kit {
            shelves: kit.shelves.improving((self.looks)()),
            ..kit
        })
    }

    fn ready(&self) -> Result<(), Refusal> {
        self.shop.ready()
    }
}

/// Своя видеокарта службы без окна. Открывается первой просьбой: правкам и сценариям без кадров она не нужна.
pub struct OwnCard {
    looks: FootageLooks,
    sound: SoundChoices,
    /// Чем писать недостающие кадры: лучший способ у каждой карты свой, а выбор человека меняется на ходу.
    style: Box<dyn Fn(&Gpu) -> FilmStyle + Send + Sync>,
    opened: Mutex<Option<Kit>>,
}

impl OwnCard {
    /// `looks` и `sound` — как человек просил улучшать кадры и считать звук к этому мигу. Перемены в первом учтёт [`AsAsked`], а
    /// второе читают один раз.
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
            return Ok(Kit {
                prepared: (self.style)(&kit.gpu),
                ..kit.clone()
            });
        }
        let gpu = Gpu::headless(Validation::from_environment());
        let gpu = gpu.map_err(|error| not_opened(&error))?;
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

/// Клиенту — причина и вид беды. Слова драйвера, в которых бывают пути и имена устройств, остаются владельцу.
fn not_opened(error: &GpuError) -> Refusal {
    eprintln!("Видеокарта для клиентов не открылась: {error}");
    let kind = match error.fault() {
        GpuFault::Unavailable => "no_card",
        GpuFault::Lost => "lost",
        GpuFault::OutOfMemory => "out_of_memory",
        GpuFault::Timeout => "timeout",
        GpuFault::Shader => "shader",
        GpuFault::Other => "other",
    };
    Refusal::new(RefusalCode::Unavailable)
        .because(reasons::CARD_NOT_OPENED)
        .with("why", kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_that_did_not_open_is_named_and_not_quoted() {
        let words = "cannot load /home/anna/drivers/libvulkan.so".to_owned();
        let refusal = not_opened(&GpuError::Unavailable(words));
        assert_eq!(refusal.reason.as_deref(), Some(reasons::CARD_NOT_OPENED));
        assert_eq!(refusal.details["why"], "no_card");
        assert!(!format!("{refusal:?}").contains("anna"));
    }
}
