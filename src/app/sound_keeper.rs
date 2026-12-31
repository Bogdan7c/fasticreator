//! Владелец автоматики звука: держит готовые кривые и список того, что окну нужно услышать.
//!
//! Слушает файлы и инструменты служба [`sound.hear`](crate::session::services::media::hear), и услышанное у неё с окном общее. Здесь решается только, чего ещё не хватает
//! и пора ли пересчитать кривые.
use super::{EditorApp, window_controller::DoneWork};
use crate::{
    engine::{
        automation::{Hearing, SoundAutomation},
        plan::PlaybackPlan,
    },
    model::{
        knowledge::KnowledgeRevision,
        media::{MediaContentKey, MediaKind, PictureKey},
    },
    session::{services::media::hear::drawn, works::attention::SoundsSought},
    ui::inspector::LivePreview,
};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct SoundKeeper {
    hearing: Hearing,
    /// Сколько было известно, когда считались кривые.
    considered: u64,
    automation: Arc<SoundAutomation>,
    /// Файлы открытого монтажа, которых ещё никто не слышал.
    unheard: Arc<[MediaContentKey]>,
    /// Что окно просит услышать и по чему этот список собран.
    sought: Arc<SoundsSought>,
    seen: SeenSounds,
}

/// То, от чего зависит список нужных звуков. Осталось прежним — список не собирают: кадр за это не платит.
#[derive(Default, PartialEq)]
struct SeenSounds {
    cards: Vec<PictureKey>,
    clips: Vec<MediaContentKey>,
    unheard: Arc<[MediaContentKey]>,
    /// Движение, которое примеряют, документ под ним и то, что уже услышано.
    tried: Option<(LivePreview, u64, KnowledgeRevision)>,
    /// Скольких файлов служба не расслышала: их больше не просят.
    deaf: usize,
}

impl SoundKeeper {
    /// Другой проект: номера материалов в нём свои, прежние выводы к ним не относятся.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }

    /// Услышано ли что-то новое с прошлого расчёта.
    pub(super) fn has_news(&self) -> bool {
        self.hearing.version() != self.considered
    }

    /// Пересчитывает кривые под монтаж `plan`. Отвечает, стали ли они другими.
    pub(super) fn consider(&mut self, plan: &PlaybackPlan) -> bool {
        self.considered = self.hearing.version();
        self.unheard = self.hearing.unheard(plan).into();
        let automation = SoundAutomation::of(plan, &self.hearing);
        let changed = *self.automation != automation;
        if changed {
            self.automation = Arc::new(automation);
        }
        changed
    }

    pub(super) fn automation(&self) -> &Arc<SoundAutomation> {
        &self.automation
    }
}

impl EditorApp {
    /// Ждёт, пока служба дослушает всё, что сейчас на экране: кадр, который рисуют следом, покажет каждую волну.
    #[cfg(test)]
    pub(in crate::app) fn waits_for_waves(&self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let deaf = self.library_media.unheard();
        for content in &self.sound.sought.waves {
            let is_heard = || {
                let hearing = self.engine_ports.heard();
                let hearing = hearing.in_project(self.controller.project_turn());
                hearing.wave(*content).is_some() || deaf.contains(content)
            };
            while !is_heard() {
                assert!(std::time::Instant::now() < deadline, "волны так и нет");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }

    /// Служба кончила слушать. Рисунок и громкость она положила в общую память, а о файле, которого не расслышала, скажет карточка.
    pub(super) fn follow_heard(&mut self, done: &DoneWork) {
        let Some((media, version, is_heard)) = drawn(&done.told) else {
            return;
        };
        let source = self.controller.document().media_source(media);
        let content = source.map(|source| source.content_key());
        // Файл с тех пор могли убрать или заменить.
        let content = content.filter(|content| content.revision().value() == version);
        if let Some(content) = content.filter(|_| !is_heard) {
            self.library_media.is_unheard(content);
        }
    }

    /// Раз в кадр: услышанное к этому мигу. Копия дешёвая, и держат её до конца кадра.
    pub(super) fn follow_hearing(&mut self) {
        let heard = self.engine_ports.heard();
        let hearing = heard.in_project(self.controller.project_turn());
        self.library_media.hears(&hearing);
        self.sound.hearing = hearing;
    }

    /// Называет службе звук, который нужен этому кадру. Зовут после панелей: какие карточки и клипы на экране, знают они.
    pub(super) fn seek_sounds(&mut self) {
        let clips = self.filmstrips.take_wanted_waveforms();
        let tried = self.preview.as_ref().filter(|preview| preview.listens());
        let tried = tried.map(|preview| {
            let version = self.controller.seen_version().number();
            let known = self.controller.knowledge().revision();
            (preview.clone(), version, known)
        });
        let deaf = self.library_media.unheard();
        let is_same = {
            let seen = &self.sound.seen;
            seen.cards == self.visible_library_media
                && seen.clips == clips
                && Arc::ptr_eq(&seen.unheard, &self.sound.unheard)
                && seen.tried == tried
                && seen.deaf == deaf.len()
        };
        if !is_same {
            let document = self.controller.document();
            let shown = self.visible_library_media.iter().filter_map(|picture| {
                let source = document.media_source(picture.media())?;
                // У видео на карточке кадр, а не волна.
                (source.kind() == MediaKind::Audio).then_some(picture.content())
            });
            let mut waves = Vec::new();
            for content in shown.chain(clips.iter().copied()) {
                if !deaf.contains(&content) && !waves.contains(&content) {
                    waves.push(content);
                }
            }
            let loudness = self.sound.unheard.iter().copied();
            let sought = SoundsSought {
                waves,
                loudness: loudness.filter(|own| !deaf.contains(own)).collect(),
                tried: tried.as_ref().map_or_else(Vec::new, |(preview, ..)| {
                    preview.unheard_sounds(document, self.controller.knowledge())
                }),
            };
            self.sound.seen = SeenSounds {
                cards: self.visible_library_media.clone(),
                clips,
                unheard: Arc::clone(&self.sound.unheard),
                tried,
                deaf: deaf.len(),
            };
            self.sound.sought = Arc::new(sought);
        }
        self.engine_ports
            .attention()
            .seeks_sounds(&self.sound.sought);
    }
}
