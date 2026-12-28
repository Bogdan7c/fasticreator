//! Кого объект документа называет по номеру: без названного он не живёт, и взять его в одиночку нельзя.
use super::super::{Clip, ClipContent, Project, place::Place};
use crate::model::{
    difference::DocumentObject, ear::EarSource, ids::ClipId, lead::LeadSource, pattern::Pattern,
    simulation::ParticlePicture, steadiness::SteadyMode,
};

impl Project {
    /// Кого называет объект, каким он стоит на этом месте. Пусто — никого, или самого объекта здесь нет.
    pub(super) fn mentioned_by(&self, object: DocumentObject, place: Place) -> Vec<DocumentObject> {
        match object {
            DocumentObject::Clip(clip) => {
                let mut looks = self.looks_of(place.sequence).iter();
                let look = looks.find(|look| Some(look.id()) == place.look);
                let own = look.and_then(|look| look.clip(clip));
                let clip = own.or_else(|| self.clip_in(place.sequence, clip));
                clip.map_or_else(Vec::new, Clip::mentions)
            }
            DocumentObject::Transition(transition) => {
                let montage = self.montage(place.sequence).into_iter();
                let mut known = montage.flat_map(|montage| montage.transitions());
                let known = known.find(|known| known.id() == transition).into_iter();
                let clips = known.flat_map(|known| known.joint().clips());
                clips.map(DocumentObject::Clip).collect()
            }
            DocumentObject::Tracked(object) => {
                let object = self.objects.get(object).into_iter();
                object
                    .map(|one| DocumentObject::Media(one.source()))
                    .collect()
            }
            DocumentObject::Note(note) => {
                let mut patterns = self.band.patterns().iter();
                let played = patterns.find_map(|(_, pattern)| Pattern::note(pattern, note));
                let played = played.map(|(instrument, _)| instrument);
                played.map(DocumentObject::Instrument).into_iter().collect()
            }
            DocumentObject::Compound(compound) => {
                let chart = self
                    .compound(compound)
                    .and_then(super::super::Compound::chart);
                let table = chart.and_then(|chart| chart.spec.table);
                table.map(DocumentObject::Table).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }
}

impl Clip {
    /// Файлы, графика, музыка, предметы и соседи, которых клип называет.
    fn mentions(&self) -> Vec<DocumentObject> {
        let mut named: Vec<DocumentObject> = Vec::new();
        let mut clips: Vec<ClipId> = self.holds_on_to();
        match &self.content {
            ClipContent::Media(media) => named.push(DocumentObject::Media(*media)),
            ClipContent::Compound(compound) => named.push(DocumentObject::Compound(*compound)),
            ClipContent::Instrument(performance) => {
                named.push(DocumentObject::Instrument(performance.instrument()));
                named.extend(performance.patterns().map(DocumentObject::Pattern));
                clips.extend(performance.hits().iter().flat_map(|hits| &hits.of));
            }
            ClipContent::Shape(shape) => {
                clips.extend(shape.wraps().iter().flatten());
                let ties = shape.ties().iter().flatten();
                named.extend(ties.map(|tie| DocumentObject::Tracked(tie.object)));
            }
            ClipContent::Simulation(particles) => {
                clips.extend(particles.source());
                let met = crate::model::simulation::MeetingKind::BOTH;
                clips.extend(met.iter().flat_map(|kind| particles.met(*kind)));
                match particles.picture() {
                    Some(ParticlePicture::Media(media)) => {
                        named.push(DocumentObject::Media(*media));
                    }
                    Some(ParticlePicture::Clips(pieces)) => clips.extend(pieces),
                    None => {}
                }
            }
            ClipContent::Text { .. }
            | ClipContent::Matter
            | ClipContent::Force
            | ClipContent::Adjustment
            | ClipContent::Group { .. } => {}
        }
        if let Some(copies) = self.copies() {
            clips.extend(copies.guide());
        }
        if let Some(physics) = self.physics() {
            clips.extend(physics.named());
            let grips = physics.grips().iter().flatten();
            clips.extend(grips.flat_map(|grip| &grip.pieces));
            named.extend(physics.sound().map(DocumentObject::Media));
        }
        let steady = self.steadiness.as_ref().map(|steadiness| steadiness.mode());
        if let Some(SteadyMode::Object(object)) = steady {
            named.push(DocumentObject::Tracked(object));
        }
        let follows = self.all_masks().filter_map(|(_, mask)| mask.follow());
        let follows = follows.chain(self.follow.as_ref());
        named.extend(follows.map(|follow| DocumentObject::Tracked(follow.object)));
        for (_, lead) in self.leads() {
            match &lead.source {
                LeadSource::Knob { pieces, .. } => {
                    clips.extend(pieces.iter().map(|piece| piece.clip));
                }
                LeadSource::Formula(formula) => {
                    let pieces = formula.links().iter().flat_map(|link| &link.pieces);
                    clips.extend(pieces.map(|piece| piece.clip));
                }
                LeadSource::Sound(ear) => {
                    if let EarSource::Track(track) = ear.from {
                        named.push(DocumentObject::Track(track));
                    }
                }
            }
        }
        named.extend(clips.into_iter().map(DocumentObject::Clip));
        named.sort_unstable();
        named.dedup();
        named
    }
}
