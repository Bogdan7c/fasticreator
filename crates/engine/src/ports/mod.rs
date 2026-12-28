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
//! | [`exports`] | Действие `export.video`: работа ядра поверх общей очереди экспорта |
//! | [`diagnostics`] | Чтения журнала, происшествий, памяти и кеша |
//!
//! **Путь просмотра сюда не заходит.** Окно рисует своим проигрывателем и своим рисовальщиком, без просьб и очередей. Порт
//! заводит второго, и делят они только видеокарту.
pub mod diagnostics;
pub mod exports;
mod frames;
mod input;
mod montages;
mod sounds;
mod studio;
#[cfg(test)]
mod tests;
mod workshop;

pub use frames::SharedFrame;
pub use workshop::{Kit, LentCard, OwnCard, Workshop};

use frames::FrameCraft;
use kernel::{Resources, Supply, Wanted, reasons};
use protocol::{Capability, Refusal, RefusalCode, Right};
use sounds::SoundCraft;
use std::{num::NonZeroU32, sync::Arc, time::Duration};
use studio::Studio;

/// Сколько порт отдаёт за одну просьбу и сколько держит тяжёлое без дела.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServingLimits {
    /// Длинная сторона картинки, которую отдают байтами чужому процессу.
    pub picture_side: NonZeroU32,
    /// Самый длинный участок звука.
    pub sound: Duration,
    /// Через сколько после последней просьбы закрыть файлы и отдать память.
    pub rest_after: Duration,
}

/// Кадры и звук проекта для клиентов ядра.
pub struct MediaResources {
    workshop: Arc<dyn Workshop>,
    limits: ServingLimits,
    frames: Studio<FrameCraft>,
    sounds: Studio<SoundCraft>,
}

impl MediaResources {
    /// Потоки заводятся первой просьбой: пока чужих нет, нет и их.
    pub fn new(workshop: Arc<dyn Workshop>, limits: ServingLimits) -> Self {
        Self {
            workshop,
            limits,
            frames: Studio::new("client-frames", limits.rest_after, FrameCraft::new),
            sounds: Studio::new("client-sound", limits.rest_after, SoundCraft::new),
        }
    }

    /// Доделывает начатое и отпускает видеокарту. Дальше на любую просьбу — отказ. Зовут до того, как закрыть видеокарту.
    pub fn close(&self) {
        self.frames.close();
        self.sounds.close();
    }
}

impl Resources for MediaResources {
    fn list(&self) -> Vec<Capability> {
        vec![
            frames::described(&self.limits),
            sounds::described(&self.limits),
        ]
    }

    fn ready(&self, _: &str) -> Result<(), Refusal> {
        self.workshop.ready()
    }

    fn right(&self, resource: &str) -> Right {
        match resource {
            sounds::SOUND => Right::ReadSound,
            _ => Right::ReadFrames,
        }
    }

    fn supply(&self, wanted: &Wanted<'_>) -> Result<Supply, Refusal> {
        match wanted.resource {
            frames::FRAME => {
                let order = frames::order(wanted, &self.limits)?;
                self.frames.make(order, self.workshop.kit()?)
            }
            sounds::SOUND => {
                let order = sounds::order(wanted, &self.limits)?;
                self.sounds.make(order, self.workshop.kit()?)
            }
            other => Err(Refusal::new(RefusalCode::UnknownOperation)
                .because(reasons::RESOURCE_NOT_AVAILABLE)
                .with("resource", other)),
        }
    }
}
