//! Чем считать для клиентов ядра.
use crate::{
    cutouts::CutoutRecipe,
    format_trials::FormatTrials,
    refusal::EngineRefusal,
    shelves::{FootageLooks, Shelves},
    solids::{SolidsWorks, folder_beside},
    sound_graphs::{SoundChoices, SoundGraphs},
};
use gpu::{GpuError, GpuFault};
use kernel::{Learned, reasons};
use media_engine::{Gpu, Neural, Validation, films::FilmStyle};
use protocol::{Refusal, RefusalCode};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

/// Видеокарта, полки готового и чем писать недостающие кадры. Копия стоит нескольких указателей.
#[derive(Clone)]
pub struct Kit {
    pub gpu: Gpu,
    /// Очередь нейросетей. Она одна на программу: только так срочное обгоняет фоновое, а память моделей считается вместе.
    pub neural: Neural,
    pub shelves: Shelves,
    /// Чем писать кадры, которых монтажу не хватает впрок.
    pub prepared: FilmStyle,
    /// С какими форматами кадров эта видеокарта справилась. Таблица у всех одна.
    pub trials: FormatTrials,
    /// Куда записать то, что пришлось прослушать по дороге.
    pub overheard: Overheard,
    /// Физика показа. `None` — показа здесь нет.
    pub solids: Option<SolidsWorks>,
}

impl Kit {
    /// Расчёт, который показывает монтаж: второй занял бы ещё столько же видеопамяти и посчитал бы то же самое. Нет показа — новый, и живёт он, пока жив ответ.
    pub fn physics(&self) -> Result<SolidsWorks, Refusal> {
        match &self.solids {
            Some(shown) => Ok(shown.clone()),
            None => self.own_physics(),
        }
    }

    /// Расчёт сам по себе: миров, которые показ помнит на случай отмены, он не теснит.
    pub(super) fn own_physics(&self) -> Result<SolidsWorks, Refusal> {
        SolidsWorks::new(self.gpu.clone(), Arc::new(|| {})).map_err(|error| {
            // Слова драйвера — владельцу, а клиенту вид беды.
            eprintln!("Физика для клиентов не завелась: {error}");
            let refusal = Refusal::new(RefusalCode::Failed).because(reasons::ENGINE_FAILED);
            refusal.with("why", EngineRefusal::Physics.name())
        })
    }
}

/// Услышанное за одну просьбу. Мастер работает в своём потоке и сессии не знает: отдаёт её документу тот, кто просил.
#[derive(Clone, Default)]
pub struct Overheard(Arc<Mutex<Option<Learned>>>);

impl Overheard {
    pub(super) fn note(&self, learned: Learned) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(learned);
    }

    pub(super) fn take(&self) -> Option<Learned> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

#[cfg(test)]
impl Kit {
    /// Видеокарта проверок и полки в этой папке.
    pub(super) fn of_tests(folder: &std::path::Path) -> Self {
        let gpu = media_engine::test_support::gpu();
        let neural = Neural::start(gpu.clone(), || {});
        Self {
            neural: neural.expect("поток нейросетей обязан запуститься"),
            gpu,
            shelves: Shelves::within(folder),
            prepared: FilmStyle::default(),
            trials: FormatTrials::within(folder.join("trials"), "test card"),
            overheard: Overheard::default(),
            solids: None,
        }
    }
}

/// Чем улучшать кадры готового видео. Самой видеокарты здесь нет: пишет его помощник, и карту он открывает себе сам.
pub struct ForFile {
    pub shelves: Shelves,
    /// Чем писать кадры, которых монтажу не хватает впрок.
    pub prepared: FilmStyle,
    /// С какими форматами кадров видеокарта справилась.
    pub trials: FormatTrials,
}

/// Кто знает, чем сейчас считать. Настройки человек меняет на ходу, поэтому спрашивают перед каждой работой.
pub trait Workshop: Send + Sync {
    /// Зовут из потока клиента: открыть видеокарту здесь можно.
    fn kit(&self) -> Result<Kit, Refusal>;

    /// Одни полки: тому, кто сводит звук процессором, видеокарта не нужна. Нет её — графы инструментов считает процессорный эталон, и
    /// звучат они так же.
    fn shelves(&self) -> Result<Shelves, Refusal>;

    /// То, что нужно видео в файл.
    fn for_file(&self) -> Result<ForFile, Refusal> {
        self.kit().map(|kit| ForFile {
            shelves: kit.shelves,
            prepared: kit.prepared,
            trials: kit.trials,
        })
    }

    /// Есть ли надежда, что [`kit`](Self::kit) ответит. Ничего не открывает.
    fn ready(&self) -> Result<(), Refusal> {
        Ok(())
    }

    /// То же о [`for_file`](Self::for_file).
    fn ready_for_file(&self) -> Result<(), Refusal> {
        self.ready()
    }
}

/// Видеокарта, полки и что на ней проверено: всё, чего настройки не меняют.
#[derive(Clone)]
pub struct OnHand {
    pub gpu: Gpu,
    pub neural: Neural,
    pub shelves: Shelves,
    /// С какими форматами кадров эта видеокарта справилась.
    pub trials: FormatTrials,
    /// Физика показа. `None` — показа здесь нет.
    pub solids: Option<SolidsWorks>,
}

/// Чья видеокарта: своя или окна.
pub trait Card: Send + Sync {
    /// Зовут из потока клиента: открыть видеокарту здесь можно.
    fn on_hand(&self) -> Result<OnHand, Refusal>;

    /// Полки, есть видеокарта или нет.
    fn shelves(&self) -> Result<Shelves, Refusal>;

    /// Полки и то, с какими форматами карта справилась. Держать её саму для этого не нужно.
    fn for_file(&self) -> Result<(Shelves, FormatTrials), Refusal> {
        self.on_hand().map(|own| (own.shelves, own.trials))
    }

    /// Есть ли надежда, что [`on_hand`](Self::on_hand) ответит. Ничего не открывает.
    fn ready(&self) -> Result<(), Refusal> {
        Ok(())
    }

    /// То же о [`for_file`](Self::for_file).
    fn ready_for_file(&self) -> Result<(), Refusal> {
        self.ready()
    }
}

/// Видеокарта и полки окна. Кладёт их сюда само окно: что на них лежит, знает только оно.
#[derive(Default)]
pub struct LentCard(Mutex<Option<Lent>>);

/// То, чем окно делится.
struct Lent {
    /// `None` — окно открыто без видеокарты: так его проверяют.
    card: Option<(Gpu, Neural)>,
    solids: Option<SolidsWorks>,
    shelves: Shelves,
    trials: FormatTrials,
}

/// Чем считает окно.
#[derive(Clone, Copy)]
pub struct WindowCard<'a> {
    pub gpu: &'a Gpu,
    pub neural: &'a Neural,
    /// Физика, которую оно показывает.
    pub solids: Option<&'a SolidsWorks>,
}

impl LentCard {
    /// Графы звука у порта свои. Окно не ждёт сборки шейдеров и подменяет её, а здесь ждут, зато отсчёты те же, что в файле. Ответ — появилась ли видеокарта: до этого мига её не было.
    pub fn lend(
        &self,
        card: Option<WindowCard<'_>>,
        shelves: &Shelves,
        trials: &FormatTrials,
    ) -> bool {
        let mut lent = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let had_card = lent.as_ref().is_some_and(|former| former.card.is_some());
        let choices = *shelves.sounds.choices();
        // Прежние графы собраны на прежней карте. Дали другую, дали впервые или забрали — собирают заново.
        let gpu = card.map(|own| own.gpu);
        let former = lent.take().map(|former| former.shelves.sounds);
        let sounds = former.filter(|sounds| sounds.is_for(gpu) && *sounds.choices() == choices);
        let sounds = sounds.unwrap_or_else(|| match card {
            Some(own) => SoundGraphs::of_helper(own.gpu.clone(), choices),
            None => SoundGraphs::on_processor(choices),
        });
        *lent = Some(Lent {
            card: card.map(|own| (own.gpu.clone(), own.neural.clone())),
            solids: card.and_then(|own| own.solids.cloned()),
            shelves: Shelves {
                sounds,
                ..shelves.clone()
            },
            trials: trials.clone(),
        });
        card.is_some() && !had_card
    }

    /// Окно закрывается и забирает своё.
    pub fn take_back(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn lent<T>(&self, take: impl FnOnce(&Lent) -> Option<T>) -> Result<T, Refusal> {
        let lent = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lent.as_ref()
            .and_then(take)
            .ok_or_else(|| Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE))
    }
}

impl Card for LentCard {
    fn on_hand(&self) -> Result<OnHand, Refusal> {
        self.lent(|lent| {
            let (gpu, neural) = lent.card.clone()?;
            Some(OnHand {
                gpu,
                neural,
                shelves: lent.shelves.clone(),
                trials: lent.trials.clone(),
                solids: lent.solids.clone(),
            })
        })
    }

    fn shelves(&self) -> Result<Shelves, Refusal> {
        self.lent(|lent| Some(lent.shelves.clone()))
    }

    fn for_file(&self) -> Result<(Shelves, FormatTrials), Refusal> {
        self.lent(|lent| Some((lent.shelves.clone(), lent.trials.clone())))
    }

    fn ready(&self) -> Result<(), Refusal> {
        self.on_hand().map(drop)
    }

    fn ready_for_file(&self) -> Result<(), Refusal> {
        self.shelves().map(drop)
    }
}

/// Как человек просит считать прямо сейчас.
#[derive(Debug, Clone)]
pub struct Asked {
    pub looks: FootageLooks,
    /// Чем вырезаны предметы: с другим рецептом их масок на полке не найти.
    pub recipe: CutoutRecipe,
    /// Чем писать недостающие кадры.
    pub prepared: FilmStyle,
    /// Файл открытого проекта: рядом с ним лежит закреплённая физика. Полки собирают один раз, а проект открывают какой угодно.
    pub project: Option<PathBuf>,
}

impl Asked {
    /// Полки, какими их просят сейчас.
    fn applied_to(&self, shelves: Shelves) -> Shelves {
        let mut shelves = shelves
            .improving(self.looks)
            .cutting_by(self.recipe.clone());
        shelves.physics.beside_project = self.project.as_deref().map(folder_beside);
        shelves
    }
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
            neural,
            shelves,
            trials,
            solids,
        } = self.shop.on_hand()?;
        let asked = (self.asked)(&trials);
        Ok(Kit {
            gpu,
            neural,
            shelves: asked.applied_to(shelves),
            prepared: asked.prepared,
            trials,
            overheard: Overheard::default(),
            solids,
        })
    }

    fn shelves(&self) -> Result<Shelves, Refusal> {
        self.shop.shelves()
    }

    fn for_file(&self) -> Result<ForFile, Refusal> {
        let (shelves, trials) = self.shop.for_file()?;
        let asked = (self.asked)(&trials);
        Ok(ForFile {
            shelves: asked.applied_to(shelves),
            prepared: asked.prepared,
            trials,
        })
    }

    fn ready(&self) -> Result<(), Refusal> {
        self.shop.ready()
    }

    fn ready_for_file(&self) -> Result<(), Refusal> {
        self.shop.ready_for_file()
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
        // О каждом шаге очереди службе знать незачем: ответ ждёт тот, кто его просил.
        let neural = Neural::start(gpu.clone(), || {}).map_err(|error| {
            eprintln!("Очередь нейросетей не завелась: {error}");
            Refusal::new(RefusalCode::Failed).because(reasons::ENGINE_FAILED)
        })?;
        let shelves = Shelves {
            sounds: SoundGraphs::of_helper(gpu.clone(), self.sound),
            ..Shelves::of_system(self.looks)
        };
        // Что умеет эта видеокарта, записано на диске, а новые пробы меняют эту же таблицу.
        let trials = FormatTrials::of_card(&gpu.card());
        Ok(opened
            .insert(OnHand {
                gpu,
                neural,
                shelves,
                trials,
                solids: None,
            })
            .clone())
    }

    /// Не открылась видеокарта — об этом уже сказано, а инструменты посчитает процессор.
    fn shelves(&self) -> Result<Shelves, Refusal> {
        Ok(self.on_hand().map_or_else(
            |_| Shelves {
                sounds: SoundGraphs::on_processor(self.sound),
                ..Shelves::of_system(self.looks)
            },
            |own| own.shelves,
        ))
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
    use crate::music_tests::{heard, loudest, opened, song, timeline_on};
    use gpu::TransferDirection;
    use media_engine::test_support::{gpu, own_gpu};

    /// Сколько раз карта отдавала процессору посчитанное: по этому видно, на которой из двух считали.
    fn given_back(gpu: &Gpu) -> u64 {
        gpu.transfers().total(TransferDirection::FromCard).count
    }

    /// Графы звука собраны на той карте, что была под рукой. Окно показало другую — звук считают уже на ней и слышат то же;
    /// забрало — граф карты не остаётся. Без карты, и до неё, и после, звук считает процессор и тоже слышат то же.
    #[test]
    fn sound_graphs_follow_the_card() {
        let window = LentCard::default();
        let shelves = Shelves::within("/nonexistent");
        let trials = FormatTrials::within("/nonexistent".into(), "test card");
        let neural = Neural::start(gpu(), || {}).unwrap();
        let song = opened(song());
        let lent = || window.lent(|lent| Some(lent.shelves.clone())).unwrap();
        // Два отдельно открытых устройства: на одном и том же перемену карты не увидеть.
        let (first, second) = (own_gpu(), own_gpu());
        assert!(!first.is_same_device(&second));
        let without_card = || {
            window.lend(None, &shelves, &trials);
            assert!(lent().sounds.is_for(None));
            let before = [given_back(&first), given_back(&second)];
            let sound = heard(&timeline_on(&song, &lent()), 2.0);
            let after = [given_back(&first), given_back(&second)];
            assert_eq!(after, before, "без карты считала карта");
            assert!(!lent().sounds.has_workshop());
            sound
        };
        let before_any_card = without_card();
        let mut sounds = Vec::new();
        for card in [&first, &second] {
            let own = WindowCard {
                gpu: card,
                neural: &neural,
                solids: None,
            };
            window.lend(Some(own), &shelves, &trials);
            assert!(lent().sounds.is_for(Some(card)));
            let before = [given_back(&first), given_back(&second)];
            sounds.push(heard(&timeline_on(&song, &lent()), 2.0));
            let after = [given_back(&first), given_back(&second)];
            let counted = [after[0] > before[0], after[1] > before[1]];
            let own = [card.is_same_device(&first), card.is_same_device(&second)];
            assert_eq!(counted, own, "считала не та карта");
        }
        assert!(loudest(&sounds[0]) > 0.01);
        assert_eq!(sounds[0], sounds[1]);
        let after_the_cards = without_card();
        assert_eq!(before_any_card, after_the_cards);
        // Процессор и видеокарта округляют по-своему, а слышно одно и то же.
        assert_eq!(before_any_card.len(), sounds[0].len());
        let mut pairs = before_any_card.iter().zip(&sounds[0]);
        assert!(pairs.all(|(own, card)| (own - card).abs() < 1e-6));
    }

    /// Видео в файл собирает помощник на своей карте: окну для этого показывать свою не нужно. Закреплённую физику он ищет рядом с тем проектом,
    /// который открыт сейчас, а не когда собирали полки.
    #[test]
    fn a_film_needs_the_shelves_and_not_the_card() {
        let window = Arc::new(LentCard::default());
        let project = Arc::new(Mutex::new(Some(PathBuf::from("/films/one.fcreator"))));
        let opened = Arc::clone(&project);
        let shop = AsAsked::new(Arc::clone(&window), move |_| Asked {
            looks: FootageLooks::usual(),
            recipe: CutoutRecipe::default(),
            prepared: FilmStyle::default(),
            project: opened.lock().unwrap().clone(),
        });
        assert!(shop.ready_for_file().is_err() && shop.for_file().is_err());
        let trials = FormatTrials::within("/nonexistent".into(), "test card");
        window.lend(None, &Shelves::within("/nonexistent"), &trials);
        shop.ready_for_file().unwrap();
        assert!(shop.kit().is_err());
        let beside = || shop.for_file().unwrap().shelves.physics.beside_project;
        assert_eq!(beside(), Some("/films/one Physics".into()));
        *project.lock().unwrap() = Some("/films/two.fcreator".into());
        assert_eq!(beside(), Some("/films/two Physics".into()));
        *project.lock().unwrap() = None;
        assert_eq!(beside(), None);
    }

    #[test]
    fn a_card_that_did_not_open_is_named_and_not_quoted() {
        let words = "cannot load /home/anna/drivers/libvulkan.so".to_owned();
        let refusal = not_opened(&GpuError::Unavailable(words));
        assert_eq!(refusal.reason.as_deref(), Some(reasons::CARD_NOT_OPENED));
        assert_eq!(refusal.details["why"], "no_card");
        assert!(!format!("{refusal:?}").contains("anna"));
    }
}
