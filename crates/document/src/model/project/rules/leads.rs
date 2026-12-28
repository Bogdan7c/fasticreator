//! Связи ручек, которых не довела бы до такого ни одна своя правка: круг и ведущий, которого больше нет.
use super::{Breaches, Rule};
use crate::model::{
    difference::DocumentObject,
    ids::ClipId,
    lead::KnobAddress,
    project::{Project, SequenceId, place::Place},
};
use property::Links;
use std::collections::BTreeSet;

impl Project {
    /// Ручки, которые ждут друг друга по кругу, и те, чей ведущий пропал. Своя правка до этого не доводит: связь она превращает
    /// в ключи сразу. А две порознь верные — доводят, и снимать связь за людей нельзя.
    pub(super) fn check_leads(&self, sequence: SequenceId, found: &mut Breaches) {
        let place = Place::of(sequence);
        for circle in self.lead_circles(sequence) {
            let clips = circle.into_iter().map(DocumentObject::Clip);
            found.note(Rule::TieCircle, place, clips);
        }
        for (reader, leaders) in self.lost_leaders(sequence) {
            let clips = std::iter::once(reader).chain(leaders);
            found.note(Rule::TieLost, place, clips.map(DocumentObject::Clip));
        }
    }

    /// Клипы, чьи ручки ждут друг друга по кругу, — по списку на каждый круг. Рукой такого не сделать, а две правки, верные
    /// порознь, вместе могут.
    fn lead_circles(&self, sequence: SequenceId) -> Vec<Vec<ClipId>> {
        let (_, circles) = Links::restored(self.lead_pairs(sequence));
        let clips = circles.into_iter().map(|circle| {
            let clips: BTreeSet<ClipId> = circle.path.into_iter().map(|(clip, _)| clip).collect();
            clips.into_iter().collect()
        });
        clips.collect()
    }

    /// Клипы, чью ручку больше никто не ведёт, и те, кто её вёл: ведущий ушёл из монтажа или потерял эту ручку. Дальше движение
    /// стало бы ключами, а человек просил связь.
    fn lost_leaders(&self, sequence: SequenceId) -> Vec<(ClipId, Vec<ClipId>)> {
        let mut lost = Vec::new();
        for (_, reader) in self.led_knobs(sequence) {
            let clip = self.clip_in(sequence, reader.clip);
            let Some(lead) = clip.and_then(|clip| clip.lead(reader.knob)) else {
                continue;
            };
            let is_lost = |pieces: &&Vec<KnobAddress>| {
                !pieces.is_empty() && !pieces.iter().any(|piece| self.is_leading(sequence, *piece))
            };
            let leaders = lead.groups().filter(is_lost).flatten();
            let leaders: BTreeSet<ClipId> = leaders.map(|piece| piece.clip).collect();
            if !leaders.is_empty() {
                lost.push((reader.clip, leaders.into_iter().collect()));
            }
        }
        lost
    }
}
