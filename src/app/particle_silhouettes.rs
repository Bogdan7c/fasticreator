//! Края вырезанных людей и вещей, с которыми встречаются частицы: линия на кадре говорит, на кого сядет снег.
use super::EditorApp;
use crate::{
    engine::to_media_time,
    model::{
        ids::{ClipId, MaskId},
        mask::MaskVector,
        project::PictureSpot,
    },
    state::particle_desk::Silhouettes,
};
use media_engine::{
    cutouts::{outline_of, tidied},
    timeline::Takes,
};

impl EditorApp {
    /// Раз в кадр окна. Во время показа линий нет, и плёнку с диска не читают.
    pub(super) fn follow_particle_silhouettes(&mut self) {
        let wanted = if self.state.player.is_playing() {
            Vec::new()
        } else {
            self.masks_in_meeting()
        };
        let spots = wanted
            .iter()
            .map(|(_, mask, spot, _)| (*mask, spot.clone()));
        let edition = self.playback.masks().cutouts.grown();
        let key = (!wanted.is_empty()).then(|| (spots.collect(), edition));
        if key == self.state.particles.silhouettes.key {
            return;
        }
        let lines = wanted.iter().flat_map(|(clip, _, spot, takes)| {
            let seen = self
                .playback
                .masks()
                .frames
                .edge_at(takes, to_media_time(spot.moment));
            let rings = seen.map_or_else(Vec::new, |seen| outline_of(&tidied(&seen.silhouette())));
            let on_frame = |ring: Vec<[f32; 2]>| ring.into_iter().map(|at| spot.place_of(at));
            let lines: Vec<(ClipId, Vec<MaskVector>)> = rings
                .into_iter()
                .map(|ring| (*clip, on_frame(ring).collect()))
                .collect();
            lines
        });
        self.state.particles.silhouettes = Silhouettes {
            lines: lines.collect(),
            key,
        };
    }

    /// Вырезанные предметы под курсором, с которыми встречаются частицы выделенного клипа.
    fn masks_in_meeting(&self) -> Vec<(ClipId, MaskId, PictureSpot, Takes)> {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let Some(selected) = selected else {
            return Vec::new();
        };
        let at = self.shown_moment();
        let mut found = Vec::new();
        for object in document.forms_around(selected) {
            let is_here = object.timeline().contains(at);
            let Some(spot) = is_here
                .then(|| document.own_picture(object.id(), at, self.controller.knowledge()))
                .flatten()
            else {
                continue;
            };
            let form = object.form_masks();
            let own = self.cutouts_of(object.id()).into_iter();
            let own = own.filter(|(mask, _)| form.masks().iter().any(|known| known.id() == *mask));
            found.extend(own.map(|(mask, takes)| (object.id(), mask, spot.clone(), takes)));
        }
        found
    }
}
