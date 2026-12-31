//! Улучшенные кадры файлов в окне: без шума, с деталями и плавные. Что показать человеку, пока их нет, и как их делать.
//!
//! Чего не хватает монтажу, считает [`KnownFootage`](crate::engine::ahead::KnownFootage), а делает служба `cache.prepare`: окно лишь показывает ей монтаж и свои полки.
pub(super) mod detail_wait;

use super::EditorApp;
use crate::{
    engine::ahead::footage::FootageKind, model::ids::ClipId, session::services::ahead::KnownAhead,
    state::prepared::PreparedView,
};
use media_engine::films::FilmStyle;

/// Какими полки были в прошлом кадре: с тех пор на них могло лечь новое.
#[derive(Default, PartialEq)]
pub(super) struct ShelvesSeen([u64; 3]);

impl EditorApp {
    fn known_ahead(&self) -> &KnownAhead {
        self.engine_ports.ahead()
    }

    /// Раз в кадр: показывает монтаж и полки тому, кто решает, каких кадров не хватает.
    pub(super) fn follow_footage(&mut self, style: FilmStyle) {
        let settings = self.workspace.settings();
        let (noise, detail, smooth) = (settings.noise, settings.detail, settings.smooth_motion);
        self.state.enhance.noise_strength = noise.strength();
        self.state.enhance.detail_start = detail;
        self.playback.set_noise_look(noise.look());
        self.playback.set_detail_look(detail.look());
        self.playback.set_smooth_look(smooth);
        let shelves = self.playback.shelves();
        let montage = self.playback.document_montage().map(|(montage, _)| montage);
        let known = &self.engine_ports.ahead().footage;
        known.seek(montage, shelves, style.format);
        let seen = ShelvesSeen([
            shelves.clean.edition(),
            shelves.detail.edition(),
            shelves.smooth.edition(),
        ]);
        if std::mem::replace(&mut self.shelves_seen, seen) != self.shelves_seen {
            // Диск от готовых роликов заполняется быстро, поэтому предел проверяется после каждого.
            self.tidy_cache_soon();
        }
    }

    /// Готовит ли служба то, что нужно раньше любых кадров монтажа. Пока это считают, думают, что готовит.
    pub(super) fn awaits_footage(&self) -> bool {
        let in_background = self.workspace.settings().render_cache.in_background;
        let is_allowed = (in_background || self.checks_originals()) && !self.is_cache_full();
        let plan = self.known_ahead().footage.settled();
        is_allowed && plan.is_none_or(|plan| plan.has_work())
    }

    /// Что сказать под настройками выделенного клипа.
    pub(super) fn show_footage(&mut self) {
        self.state.smooth_frames = self.footage_of_selected(FootageKind::Smooth);
        self.state.enhance.noise = self.footage_of_selected(FootageKind::Clean);
        self.state.enhance.detail = self.footage_of_selected(FootageKind::Detail);
        self.state.enhance.detail_waits = self.detail_waits();
    }

    fn footage_of_selected(&self, kind: FootageKind) -> PreparedView {
        let known = self.known_ahead();
        let plan = known.footage.plan();
        let clip = self.selected_clip();
        let state = clip.and_then(|clip| plan.state_of(kind, clip.value()));
        let Some(state) = state.filter(|state| state.share < 1.0) else {
            return PreparedView::Settled;
        };
        if state.is_hopeless {
            return PreparedView::Failed;
        }
        let running = known.preparing.running();
        let in_background = self.workspace.settings().render_cache.in_background;
        if !in_background && running.is_none() && self.cache_desk.is_free() {
            return PreparedView::OnExport;
        }
        let working = running.and_then(|running| {
            let size = running.piece.improves(kind, state.source)?;
            Some(running.progress * size as f32 / state.count.max(1) as f32)
        });
        PreparedView::Working((state.share + working.unwrap_or(0.0)).min(1.0))
    }

    pub(super) fn selected_clip(&self) -> Option<ClipId> {
        let selected = self.state.selection();
        let subject = self.controller.document().sole_subject(selected.clips());
        subject.map(|clip| clip.id())
    }
}

#[cfg(test)]
mod clean_tests;
#[cfg(test)]
mod detail_tests;
#[cfg(test)]
pub(super) mod smooth_tests;
