//! То, что движок даёт клиентам ядра: кадр, звук, видео в файл и чтение чёрного ящика.
//!
//! Одни и те же порты служат окну и службе без окна. Разница между ними одна — откуда берут видеокарту и полки: её знает
//! [`Workshop`].
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `workshop` | Чем считать: видеокарта и полки готового. У окна — его собственные, служба открывает свои по первой просьбе |
//! | `studio` | Поток, который держит тяжёлое между просьбами и отпускает, когда просить перестали |
//! | `montages` | Монтаж одной версии, собранный так, как для файла, и чего ему не хватает |
//! | `frames`, `sounds` | Ресурсы `project.frame` и `project.sound` |
//! | `measures` | Чтения о картинке и звуке числами: `color.path`, `color.scopes`, `sound.measure`, `sound.events`, `sound.route` |
//! | `findings` | Что в проекте не в порядке (`project.problems`) и что слышат движения (`motion.heard`) |
//! | `noted` | Путь цвета последнего кадра: тот же вопрос второй раз не рисуют |
//! | `pictures`, `sound_works` | Чего просят у мастера кадров и у мастера звука: ресурс или числа |
//! | [`exports`] | Действие `export.video`: работа ядра поверх общей очереди экспорта |
//! | [`diagnostics`] | Чтения журнала, происшествий, памяти и кеша |
//! | `chains` | Путь от просьбы до показа |
//! | `reports` | Отчёт о происшествии: состав и запись |
//! | `captures` | Глубокий захват: снять кадры изнутри и отдать снятое |
//!
//! **Путь просмотра сюда не заходит.** Окно рисует своим проигрывателем и своим рисовальщиком, без просьб и очередей. Порт
//! заводит второго, и делят они только видеокарту.
mod asker;
mod captures;
mod chains;
pub mod diagnostics;
pub mod exports;
mod findings;
mod frames;
pub mod input;
mod journal;
mod measures;
mod montages;
mod noted;
mod pictures;
mod reports;
mod sound_works;
mod sounds;
mod studio;
#[cfg(test)]
pub(crate) mod tests;
mod workshop;

pub use findings::Findings;
pub use frames::SharedFrame;
pub use montages::awaited_by;
pub use workshop::{AsAsked, Asked, Card, Kit, LentCard, OnHand, OwnCard, Workshop};

use crate::black_box::{BlackBox, NoAnswer, Witness};
use frames::FrameCraft;
use kernel::{Prepared, Resources, Wanted, reasons};
use pictures::{PictureMade, PictureWork};
use protocol::{Capability, Refusal, RefusalCode, Right};
use sound_works::{SoundMade, SoundWork};
use sounds::SoundCraft;
use std::{
    num::{NonZeroU32, NonZeroUsize},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use studio::{Studio, Terms};

/// Сколько порт отдаёт за одну просьбу и сколько держит тяжёлое без дела.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServingLimits {
    /// Длинная сторона картинки, которую отдают байтами чужому процессу.
    pub picture_side: NonZeroU32,
    /// Самый длинный участок звука.
    pub sound: Duration,
    /// Через сколько после последней просьбы закрыть файлы и отдать память.
    pub rest_after: Duration,
    /// Сколько просьб о кадрах ждут своей очереди, и столько же — о звуке.
    pub waiting: NonZeroUsize,
}

/// Кадры и звук проекта для клиентов ядра.
pub struct MediaResources {
    workshop: Arc<dyn Workshop>,
    limits: ServingLimits,
    frames: Studio<FrameCraft>,
    sounds: Studio<SoundCraft>,
    /// Свидетель чёрного ящика: снимки берут у него, а кадры клиентов снимают для него. Появляется он позже порта.
    witness: Mutex<Option<Witness>>,
}

impl MediaResources {
    /// Потоки заводятся первой просьбой: пока чужих нет, нет и их.
    pub fn new(workshop: Arc<dyn Workshop>, limits: ServingLimits) -> Self {
        let terms = Terms {
            waiting: limits.waiting,
            rest_after: limits.rest_after,
        };
        Self {
            workshop,
            limits,
            frames: Studio::new("client-frames", terms, FrameCraft::new),
            sounds: Studio::new("client-sound", terms, SoundCraft::new),
            witness: Mutex::default(),
        }
    }

    /// Чей чёрный ящик снимает кадры, которые здесь рисуют. Держать его порт не станет.
    pub fn follow(&self, black_box: &BlackBox) {
        *self.known() = Some(black_box.witness());
    }

    fn known(&self) -> MutexGuard<'_, Option<Witness>> {
        self.witness.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn witness(&self) -> Result<Witness, Refusal> {
        let known = self.known().clone();
        known.ok_or_else(|| diagnostics::told(NoAnswer::IsOff))
    }

    /// Программа, может быть, закрывается. Ждущим и новым отказ сразу, начатое бросают; никого при этом не ждут.
    pub fn pause(&self) {
        self.frames.pause();
        self.sounds.pause();
    }

    /// Программа осталась открытой.
    pub fn resume(&self) {
        self.frames.resume();
        self.sounds.resume();
    }

    /// Бросает начатое и отпускает видеокарту: ждущим отказ сразу, и дальше на любую просьбу тоже. Зовут до того, как закрыть
    /// видеокарту.
    pub fn close(&self) {
        self.frames.close();
        self.sounds.close();
    }
}

impl Resources for MediaResources {
    fn list(&self) -> Vec<Capability> {
        let mut own = vec![
            frames::described(&self.limits),
            sounds::described(&self.limits),
        ];
        own.extend(captures::resources());
        own
    }

    fn ready(&self, resource: &str) -> Result<(), Refusal> {
        // Снятое уже лежит в памяти: видеокарта для него не нужна.
        if captures::right_of(resource).is_some() {
            return self.witness().map(drop);
        }
        self.workshop.ready()
    }

    fn right(&self, resource: &str) -> Right {
        if let Some(right) = captures::right_of(resource) {
            return right;
        }
        match resource {
            sounds::SOUND => Right::ReadSound,
            _ => Right::ReadFrames,
        }
    }

    fn prepare<'a>(&'a self, wanted: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        // Видеокарту открывает уже само дело: просьбе, которой нет места, она не нужна.
        match wanted.resource {
            own if captures::right_of(own).is_some() => captures::prepare(&self.witness()?, wanted),
            frames::FRAME => {
                let witness = self.known().clone().unwrap_or_default();
                let (bytes, order) = frames::order(wanted, &self.limits, witness)?;
                Ok(Prepared::new(bytes, move |stop| {
                    let order = PictureWork::Frame(Box::new(order));
                    match self.frames.make(order, self.workshop.kit()?, stop)? {
                        PictureMade::Lent(supply) => Ok(supply),
                        PictureMade::Told(_) => Err(Refusal::new(RefusalCode::Failed)),
                    }
                }))
            }
            sounds::SOUND => {
                let (bytes, order) = sounds::order(wanted, &self.limits)?;
                Ok(Prepared::new(bytes, move |stop| {
                    let order = SoundWork::Sound(order);
                    match self.sounds.make(order, self.workshop.kit()?, stop)? {
                        SoundMade::Lent(supply) => Ok(supply),
                        SoundMade::Told(_) => Err(Refusal::new(RefusalCode::Failed)),
                    }
                }))
            }
            other => Err(Refusal::new(RefusalCode::UnknownOperation)
                .because(reasons::RESOURCE_NOT_AVAILABLE)
                .with("resource", other)),
        }
    }
}
