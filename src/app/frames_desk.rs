//! Готовые кадры монтажа в окне: показать их проигрывателю и человеку и рассказать тому, кто их готовит, что на экране и как оно идёт.
//!
//! Какие куски стоит нарисовать, считает [`KnownFrames`](crate::engine::ahead::KnownFrames), а рисует служба `cache.prepare`.
use super::EditorApp;
use crate::{
    engine::{
        ahead::{
            KnownFrames, OnScreen,
            frames::{FramesShelf, SeenVersion, Shown},
        },
        shelves::Shelves,
        to_project_time,
    },
    model::time::TimeRange,
    session::services::ahead::told::rendering,
    state::ready_strip::ReadyStrip,
    workspace::FrameChoice,
};
use media_engine::{
    films::FilmStyle,
    playback::{PaceNews, ReadyFrames},
    time::MediaRange,
};
use protocol::Revision;

/// Что окно помнит о прошлом кадре.
#[derive(Default)]
pub(super) struct FramesDesk {
    /// Играл ли монтаж.
    was_playing: bool,
    /// Какими были полки готового: с тех пор на них могло лечь новое.
    shelves: [u64; 5],
}

fn editions_of(shelves: &Shelves, frames: &KnownFrames) -> [u64; 5] {
    let frames = frames.shelves();
    [
        shelves.clean.edition(),
        shelves.detail.edition(),
        shelves.smooth.edition(),
        frames.playback.edition(),
        frames.originals.edition(),
    ]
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
        let version = SeenVersion {
            variant: self.controller.variant(),
            revision: Revision(self.controller.revision().value()),
            place: document.place(),
        };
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
        let now = rendering(&known.preparing, FramesShelf::Playback);
        let mut strip = ReadyStrip::default();
        for (range, readiness) in known.frames.plan().readiness(now) {
            strip.add(project_range(range), readiness);
        }
        strip.is_stuck = self.is_cache_full();
        self.state.ready_strip = strip;
    }

    /// Диск от готовых роликов заполняется быстро, поэтому предел проверяется, как только на полках прибавилось.
    pub(super) fn tidy_after_new_films(&mut self) {
        let seen = editions_of(self.playback.shelves(), &self.engine_ports.ahead().frames);
        if std::mem::replace(&mut self.frames_desk.shelves, seen) != seen {
            self.tidy_cache_soon();
        }
    }
}

pub(super) fn project_range(range: MediaRange) -> TimeRange {
    TimeRange::assume(to_project_time(range.start), to_project_time(range.end))
}

#[cfg(test)]
#[path = "frames_desk_tests.rs"]
pub(super) mod tests;
