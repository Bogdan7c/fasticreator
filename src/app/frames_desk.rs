//! Готовые кадры монтажа в окне: показать их проигрывателю и человеку и рассказать тому, кто их готовит, что на экране и как оно идёт.
//!
//! Какие куски стоит нарисовать, считает [`KnownFrames`](crate::engine::ahead::KnownFrames), а рисует служба `cache.prepare`.
use super::EditorApp;
use crate::{
    engine::ahead::{
        OnScreen,
        frames::{FramesShelf, SeenVersion, Shown},
    },
    session::services::ahead::told::rendering,
    state::ready_strip::ReadyStrip,
    workspace::FrameChoice,
};
use media_engine::{
    films::FilmStyle,
    playback::{PaceNews, ReadyFrames},
};
use protocol::Revision;
use std::sync::Arc;

/// Что окно помнит о прошлом кадре.
#[derive(Default)]
pub(super) struct FramesDesk {
    /// Играл ли монтаж.
    was_playing: bool,
}

impl EditorApp {
    /// Чем плеер пользуется вместо исходных файлов.
    pub(super) fn ready_frames(&self) -> ReadyFrames {
        let shelves = self.engine_ports.ahead().frames.shelves();
        if self.checks_originals() {
            return ReadyFrames::WhilePlaying(shelves.originals);
        }
        if self.workspace.settings().render_cache.frames == FrameChoice::Off {
            ReadyFrames::Ignored
        } else {
            ReadyFrames::Shown(shelves.playback)
        }
    }

    /// Раз в кадр: показывает монтаж и рассказывает, как шли его кадры.
    pub(super) fn follow_frames(&mut self, style: FilmStyle) {
        let is_playing = self.playback.is_running();
        let pace = self.playback.take_pace();
        let has_stopped = self.count_dropped(&pace, is_playing);
        let known = self.engine_ports.ahead().frames.clone();
        let footage = self.proxies.footage();
        let document = self.controller.document();
        let version = self.version_of_frames();
        let montage = self.playback.document_montage();
        let seen = montage.map(|(montage, size)| OnScreen {
            montage,
            document,
            version,
            shown: Shown {
                size,
                footage: footage.unwrap_or_default(),
            },
        });
        let shown = seen.as_ref().map(|seen| (seen.montage, seen.shown));
        let has_news = pace != PaceNews::default();
        // Пока копии то есть, то нет, судить о скорости рано.
        if let Some((montage, shown)) = shown.filter(|_| has_news && footage.is_some()) {
            known.learn(montage, pace, shown.seen());
        }
        let rules = self.workspace.settings().render_cache.rules();
        known.seek(seen, &rules, style);
        if has_stopped || has_news && !is_playing {
            known.rests();
        }
    }

    /// О каком монтаже какой версии должен быть план, чтобы верить ему о том, что на экране.
    pub(super) fn version_of_frames(&self) -> SeenVersion {
        SeenVersion {
            variant: self.controller.variant(),
            revision: Revision(self.controller.revision().value()),
            place: self.controller.document().place(),
        }
    }

    /// Считает пропавшие кадры. Число живёт до следующего пуска: его успевают прочесть. Ответ — кончился ли показ только что.
    fn count_dropped(&mut self, pace: &PaceNews, is_playing: bool) -> bool {
        let was_playing = std::mem::replace(&mut self.frames_desk.was_playing, is_playing);
        if is_playing && !was_playing {
            self.state.dropped_frames = 0;
        }
        self.state.dropped_frames += pace.missed.iter().map(|missed| missed.frames).sum::<u64>();
        was_playing && !is_playing
    }

    /// Обновляет полосу готового и сведения о проверке по исходникам.
    pub(super) fn show_readiness(&mut self) {
        if let Some(strip) = self.follow_originals() {
            self.state.ready_strip = strip;
            return;
        }
        // Правка под мышью полосу не гасит: прежняя вернётся через мгновение.
        if self.playback.document_montage().is_none() {
            return;
        }
        let known = self.engine_ports.ahead();
        let plan = known.frames.plan();
        let now = rendering(&known.preparing, FramesShelf::Playback);
        let now = now.and_then(|(order, share)| Some((plan.place_of(&order)?, share)));
        self.state.ready_strip = ReadyStrip {
            settled: Arc::clone(plan.strip()),
            rendering: now,
            is_stuck: self.is_cache_full(),
        };
    }
}

#[cfg(test)]
#[path = "frames_desk_tests.rs"]
pub(super) mod tests;
