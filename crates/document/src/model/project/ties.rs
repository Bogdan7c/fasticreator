//! Что клипы берут у соседей: место у родителя, звук у музыки, значения у чужих ручек.
//!
//! После каждой правки всё это приводят в порядок. Таких клипов мало, а обойти пришлось бы все, поэтому о каждом
//! клипе и о каждой дорожке один раз запоминают, спрашивают ли они что-нибудь у других.
use super::{Clip, MontageView, Project, Track};
use crate::model::{knowledge::Knowledge, labour};
use std::sync::OnceLock;

/// Заметка о неизменном содержимом: берёт ли оно что-нибудь у соседей.
#[derive(Debug, Default)]
pub struct AsksOthers(OnceLock<bool>);

impl Clip {
    pub(super) fn asks_others(&self) -> bool {
        *self.0.notes().0.get_or_init(|| {
            let mut motions = self.motions().as_slice().iter();
            self.leans_on_others()
                || self.leads().next().is_some()
                || self.performance().is_some()
                || motions.any(|motion| motion.kind().ear().is_some())
        })
    }
}

impl Track {
    fn asks_others(&self) -> bool {
        let look = || self.clips.iter().any(Clip::asks_others);
        *self.0.notes().0.get_or_init(look)
    }
}

impl<'a> MontageView<'a> {
    /// Клипы, у которых есть родитель, сосед, маска, ведущая ручка, инструмент или звук, под который они движутся.
    pub(super) fn asking_clips(&self) -> impl Iterator<Item = &'a Clip> + use<'a> {
        let tracks = self.tracks().iter().filter(|track| track.asks_others());
        let clips = tracks.flat_map(Track::clips);
        clips.filter(|clip| clip.asks_others())
    }
}

impl Project {
    /// Доводит до порядка всё, что клипы берут у других: звук, под который они идут, и ручки, которые
    /// их ведут. Вызывается после любой правки. Это производное: файл и сравнение о нём не знают.
    pub(crate) fn tie_together(&mut self, knowledge: &Knowledge) {
        labour::note();
        self.drop_lost_parents_everywhere();
        self.tie_instruments();
        self.tie_outside();
        let shown_outside = self.clone();
        self.tie_ears(knowledge);
        self.tie_leads();
        // Ручку внутри могла вести другая: снаружи показывают то, что она отдала. Если ни звук, ни ведущие ничего не
        // поменяли, снаружи всё уже верно, а обходить все составные клипы второй раз дорого: так идёт каждый кадр жеста.
        if !self.is_same(&shown_outside) {
            self.tie_outside();
        }
    }
}
