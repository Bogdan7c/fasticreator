//! Чем считать для клиентов ядра.
use crate::{
    format_trials::FormatTrials,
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

/// Видеокарта, полки и что на ней проверено: всё, чего настройки не меняют.
#[derive(Clone)]
pub struct OnHand {
    pub gpu: Gpu,
    pub shelves: Shelves,
    /// С какими форматами кадров эта видеокарта справилась.
    pub trials: FormatTrials,
}

/// Чья видеокарта: своя или окна.
pub trait Card: Send + Sync {
    /// Зовут из потока клиента: открыть видеокарту здесь можно.
    fn on_hand(&self) -> Result<OnHand, Refusal>;

    /// Есть ли надежда, что [`on_hand`](Self::on_hand) ответит. Ничего не открывает.
    fn ready(&self) -> Result<(), Refusal> {
        Ok(())
    }
}

/// Видеокарта и полки окна. Кладёт их сюда само окно: что на них лежит, знает только оно.
#[derive(Default)]
pub struct LentCard(Mutex<Option<OnHand>>);

impl LentCard {
    /// Графы звука у порта свои. Окно не ждёт сборки шейдеров и подменяет её, а здесь ждут, зато отсчёты те же, что в файле.
    pub fn lend(&self, gpu: &Gpu, shelves: &Shelves, trials: &FormatTrials) {
        let mut lent = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let choices = *shelves.sounds.choices();
        let former = lent.take().map(|former| former.shelves.sounds);
        let sounds = former.filter(|sounds| *sounds.choices() == choices);
        *lent = Some(OnHand {
            gpu: gpu.clone(),
            shelves: Shelves {
                sounds: sounds.unwrap_or_else(|| SoundGraphs::of_helper(gpu.clone(), choices)),
                ..shelves.clone()
            },
            trials: trials.clone(),
        });
    }

    /// Окно закрывается и забирает своё.
    pub fn take_back(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

impl Card for LentCard {
    fn on_hand(&self) -> Result<OnHand, Refusal> {
        let lent = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lent.clone()
            .ok_or_else(|| Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE))
    }

    fn ready(&self) -> Result<(), Refusal> {
        self.on_hand().map(drop)
    }
}

/// Как человек просит считать прямо сейчас.
#[derive(Debug, Clone, Copy)]
pub struct Asked {
    pub looks: FootageLooks,
    /// Чем писать недостающие кадры.
    pub prepared: FilmStyle,
}

/// Мастерская, которая перед каждой работой узнаёт, как человек просит считать. Настройку мог сменить и тот, кто просит кадр,
/// причём мгновением раньше: ждать, пока о ней вспомнит окно, ему незачем.
pub struct AsAsked<Shop> {
    shop: Arc<Shop>,
    asked: Box<dyn Fn(&FormatTrials) -> Asked + Send + Sync>,
}

impl<Shop: Card> AsAsked<Shop> {
    pub fn new(
        shop: Arc<Shop>,
        asked: impl Fn(&FormatTrials) -> Asked + Send + Sync + 'static,
    ) -> Self {
        Self {
            shop,
            asked: Box::new(asked),
        }
    }
}

impl<Shop: Card> Workshop for AsAsked<Shop> {
    fn kit(&self) -> Result<Kit, Refusal> {
        let OnHand {
            gpu,
            shelves,
            trials,
        } = self.shop.on_hand()?;
        let Asked { looks, prepared } = (self.asked)(&trials);
        Ok(Kit {
            gpu,
            shelves: shelves.improving(looks),
            prepared,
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
    opened: Mutex<Option<OnHand>>,
}

impl OwnCard {
    /// `looks` и `sound` — как человек просил улучшать кадры и считать звук к этому мигу. Перемены в первом учтёт [`AsAsked`], а
    /// второе читают один раз.
    pub fn new(looks: FootageLooks, sound: SoundChoices) -> Self {
        Self {
            looks,
            sound,
            opened: Mutex::default(),
        }
    }
}

impl Card for OwnCard {
    /// Не открылась — в следующий раз пробуют снова: драйвер могли поставить, а видеокарту освободить.
    fn on_hand(&self) -> Result<OnHand, Refusal> {
        let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(own) = &*opened {
            return Ok(own.clone());
        }
        let gpu = Gpu::headless(Validation::from_environment());
        let gpu = gpu.map_err(|error| not_opened(&error))?;
        let shelves = Shelves {
            sounds: SoundGraphs::of_helper(gpu.clone(), self.sound),
            ..Shelves::of_system(self.looks)
        };
        // Что умеет эта видеокарта, записано на диске и само не меняется.
        let trials = FormatTrials::of_card(&gpu.card());
        Ok(opened
            .insert(OnHand {
                gpu,
                shelves,
                trials,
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
