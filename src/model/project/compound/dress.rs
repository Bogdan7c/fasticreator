//! Содержимое графики, каким его видит одна копия: на вынесенных ручках стоят её значения.
//!
//! Сама графика при этом не меняется. Одетый монтаж — обычный монтаж, поэтому показу, рамкам и
//! подложкам под титрами незачем знать, что значение пришло снаружи.
use super::{Clip, Compounds, Project, SequenceId, looks::chosen_look};
use crate::model::{
    ids::{CompoundId, IdAllocator},
    outside::{OutsideValue, OutsideWhat},
    time::Time,
};
use property::Id;

/// Содержимое одной графики отдельно от остального проекта: из него быстро получаются одетые копии.
#[derive(Debug, Clone)]
pub struct Stage {
    content: Project,
    compound: CompoundId,
}

impl Stage {
    /// Содержимое графики со значениями `changes`, открытое для чтения. `length` — его длина у растянутой
    /// копии, см. [`Clip::content_length`].
    pub fn dressed(&self, changes: &[(Id, OutsideValue)], length: Option<Time>) -> Project {
        let mut content = self.content.clone();
        content.dress(self.compound, changes);
        if let Some(length) = length {
            content.refit(self.compound, length);
        }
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
                settings: self.settings.of_nested(),
                media: self.media.clone(),
                tracks: montage.tracks,
                markers: montage.markers,
                transitions: montage.transitions,
                formats: Default::default(),
                compounds: Compounds {
                    open: sequence,
                    worn: None,
                    is_one_look: false,
                    beneath: None,
                    ..self.compounds.clone()
                },
                speech_fixes: self.speech_fixes.clone(),
                objects: self.objects.clone(),
                tables: self.tables.clone(),
                steady_pictures: self.steady_pictures.clone(),
                heard: self.heard.clone(),
                // Чужие тела — в чужом монтаже.
                bodies: Default::default(),
                ids: IdAllocator::default(),
            },
        })
    }

    /// Собственное содержимое копии графики в момент `at` монтажа, где она лежит. `None` — оно такое же,
    /// как у всех.
    pub fn content_of(&self, clip: &Clip, at: Time) -> Option<Self> {
        clip.dressing()?;
        let changes = clip.outside()?.changes_at(clip.local_time(at));
        Some(
            self.stage_of(clip.compound()?)?
                .dressed(&changes, clip.content_length()),
        )
    }

    /// Ставит значения одной копии на открытое содержимое графики.
    pub(super) fn dress(&mut self, compound: CompoundId, changes: &[(Id, OutsideValue)]) {
        // Сначала вид, а своё копия кладёт уже поверх него.
        if let Some(look) = chosen_look(changes) {
            self.put_on(look);
        }
        let list = self
            .compound(compound)
            .map(|entry| entry.outside().to_vec());
        for (id, value) in changes {
            let mut list = list.iter().flatten();
            let Some(knob) = list.find(|knob| knob.id == *id && knob.is_shown) else {
                continue;
            };
            for socket in &knob.sockets {
                // Картинке нужен файл: его размер и длина.
                if let (OutsideWhat::Picture, OutsideValue::Picture(media)) = (socket.what, value) {
                    self.swap_picture(socket.clip, *media);
                    continue;
                }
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
    /// Есть ли у этой копии графики хоть что-то своё, и движется ли оно. `None` — копия как все.
    pub fn dressing(&self) -> Option<Dressing> {
        let outside = self.outside()?;
        if outside.changed() == 0 {
            // Содержимое другой длины — тоже своё.
            self.content_length().map(|_| Dressing::Still)
        } else if outside.moves() {
            Some(Dressing::Moving)
        } else {
            Some(Dressing::Still)
        }
    }

    /// Поменяла ли копия внутри хоть одну картинку.
    pub fn has_own_pictures(&self) -> bool {
        let changes = self.outside().map(|outside| outside.changes_at(Time::ZERO));
        let mut changes = changes.into_iter().flatten();
        changes.any(|(_, value)| matches!(value, OutsideValue::Picture(_)))
    }
}

/// Меняется ли то, что копия поставила у себя, по ходу клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dressing {
    Still,
    Moving,
}
