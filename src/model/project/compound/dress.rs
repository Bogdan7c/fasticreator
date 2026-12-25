//! Содержимое графики, каким его видит одна копия: на вынесенных ручках стоят её значения.
//!
//! Сама графика при этом не меняется. Одетый монтаж — обычный монтаж, поэтому показу, рамкам и
//! подложкам под титрами незачем знать, что значение пришло снаружи.
use super::{Clip, Compounds, Project, SequenceId};
use crate::model::{
    ids::{CompoundId, IdAllocator},
    outside::OutsideValue,
};
use property::Id;

/// Содержимое одной графики отдельно от остального проекта: из него быстро получаются одетые копии.
#[derive(Debug, Clone)]
pub struct Stage {
    content: Project,
    compound: CompoundId,
}

impl Stage {
    /// Содержимое графики со значениями `changes`, открытое для чтения.
    pub fn dressed(&self, changes: &[(Id, OutsideValue)]) -> Project {
        let mut content = self.content.clone();
        content.dress(self.compound, changes);
        content
    }
}

impl Project {
    pub fn stage_of(&self, compound: CompoundId) -> Option<Stage> {
        let sequence = SequenceId::Compound(compound);
        let montage = self.montage(sequence)?.to_montage();
        Some(Stage {
            compound,
            content: Self {
                settings: self.settings,
                media: self.media.clone(),
                tracks: montage.tracks,
                markers: montage.markers,
                transitions: montage.transitions,
                compounds: Compounds {
                    open: sequence,
                    ..self.compounds.clone()
                },
                speech_fixes: self.speech_fixes.clone(),
                objects: self.objects.clone(),
                steady_pictures: self.steady_pictures.clone(),
                heard: self.heard.clone(),
                ids: IdAllocator::default(),
            },
        })
    }

    /// Ставит значения одной копии на открытое содержимое графики.
    pub(super) fn dress(&mut self, compound: CompoundId, changes: &[(Id, OutsideValue)]) {
        let list = self
            .compound(compound)
            .map(|entry| entry.outside().to_vec());
        for (id, value) in changes {
            let mut list = list.iter().flatten();
            let Some(knob) = list.find(|knob| knob.id == *id && knob.is_shown) else {
                continue;
            };
            for socket in &knob.sockets {
                let mut clips = self.tracks.iter_mut().flat_map(|track| &mut track.clips);
                if let Some(clip) = clips.find(|clip| clip.id == socket.clip) {
                    clip.wear(socket.what, value);
                }
            }
        }
        for track in &mut self.tracks {
            track.invalidate_clip_intervals();
        }
        // Ручку, которую сменили снаружи, могла слушать другая.
        self.tie_leads_in(SequenceId::Compound(compound));
    }
}

impl Clip {
    /// Стоит ли в этой копии графики хоть что-то своё, и движется ли оно. `None` — копия как все.
    pub fn dressing(&self) -> Option<Dressing> {
        let outside = self.outside()?;
        if outside.changed() == 0 {
            None
        } else if outside.moves() {
            Some(Dressing::Moving)
        } else {
            Some(Dressing::Still)
        }
    }
}

/// Меняется ли то, что копия поставила у себя, по ходу клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dressing {
    Still,
    Moving,
}
