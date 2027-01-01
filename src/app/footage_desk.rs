//! Улучшенные кадры файлов в окне: без шума, с деталями, плавные и с краями из соседних. Что показать человеку, пока их нет, и как их делать.
//!
//! Чего не хватает монтажу, считает [`KnownFootage`](crate::engine::ahead::KnownFootage), а делает служба `cache.prepare`: окно лишь показывает ей монтаж и свои полки.
pub(super) mod detail_wait;

use super::EditorApp;
use crate::{
    engine::ahead::footage::FootageKind,
    model::ids::ClipId,
    session::services::ahead::{KnownAhead, turns::Running},
    state::prepared::PreparedView,
};
use media_engine::{films::FilmStyle, steady::EdgePart};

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
        let montage = self.playback.document_montage();
        let seen = montage.map(|(montage, _)| (montage, self.controller.document()));
        let known = &self.engine_ports.ahead().footage;
        known.seek(seen, shelves, style.format);
    }

    /// Что сказать о краях под стабилизацией выделенного клипа.
    pub(super) fn show_edges(&mut self) {
        let asked = self.selected_steady();
        // Все куски, которые ему нужны, а не только недостающие.
        let filled = asked.as_ref().and_then(|ask| ask.need().fill.as_ref());
        let wanted = filled.map(EdgePart::covering);
        self.state.steady_edges = wanted.map_or(PreparedView::Settled, |own| self.edges_of(&own));
    }

    fn edges_of(&self, wanted: &[EdgePart]) -> PreparedView {
        let known = self.known_ahead();
        let lacking = self.engine_ports.objects().steady().lacking_edges();
        let tally = known.edges.tally(wanted, &lacking);
        // Формат, которым писали, ещё пробуют — дело могло быть в нём.
        if tally.failed > 0 && !known.films.is_in_doubt() {
            return PreparedView::Failed;
        }
        if tally.ready == wanted.len() {
            return PreparedView::Settled;
        }
        let running = known.preparing.running();
        if self.leaves_it_to_export(running.as_ref()) {
            return PreparedView::OnExport;
        }
        let working = running.filter(|running| {
            let part = running.piece.edges();
            part.is_some_and(|part| tally.waiting.contains(part))
        });
        let working = working.map_or(0.0, |running| running.progress);
        PreparedView::Working((tally.ready as f32 + working) / wanted.len() as f32)
    }

    /// Без просьбы ничего не готовят, и сейчас никто ни о чём не просил.
    fn leaves_it_to_export(&self, running: Option<&Running>) -> bool {
        running.is_none() && !self.workspace.settings().render_cache.in_background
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
            return if state.share > 0.0 {
                PreparedView::PartlyFailed
            } else {
                PreparedView::Failed
            };
        }
        let running = known.preparing.running();
        if self.leaves_it_to_export(running.as_ref()) {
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
