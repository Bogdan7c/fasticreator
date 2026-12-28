//! Как зовут то, что поменяли: клип, вещь на нём, ручка.
use super::{
    Group, Loose, Reader,
    index::{Home, Index},
};
use crate::{
    model::{
        dispute::Part,
        ids::ClipId,
        keyframe::{KeyframeParameter, StyleParameter},
        knobs,
        mask::MaskParameter,
        media::MediaKind,
        project::Project,
        text::TextParameter,
    },
    ui::variants::words::{self, Subject},
};
use property::{Id, Knob};
use protocol::{Difference, ObjectId, ObjectKind, Side, Unit};

impl Reader<'_> {
    /// Даёт словам описания ручек этого объекта.
    pub(super) fn about<T>(&self, one: &Loose<'_>, tell: impl FnOnce(Subject<'_>) -> T) -> T {
        let part = one.part.unwrap_or(Part::Whole);
        let knobs = |id: Id| self.knob(one.object(), part, id);
        tell(Subject {
            part,
            knobs: &knobs,
        })
    }

    fn knob(&self, object: &ObjectId, part: Part, id: Id) -> Option<&Knob> {
        if let ObjectId::Effect(own) = object {
            let effect = self.theirs.effects.get(own);
            let (effect, _) = effect.or_else(|| self.ours.effects.get(own))?;
            return effect.knob(id);
        }
        if let ObjectId::Mask(_) = object {
            let parameter = MaskParameter::from_key(id.as_str())?;
            return Some(parameter.described().knob());
        }
        let Some(Home::Clip(clip)) = self.home(object) else {
            return None;
        };
        let family = match (object, part) {
            (ObjectId::Pin { .. }, _) => "pins",
            (ObjectId::Zone { .. }, _) => "copies",
            (ObjectId::Force { .. }, _) => "particles",
            (ObjectId::Instrument(_), _) => "instrument",
            (_, Part::Knob(family, _) | Part::Key(family, ..)) => family,
            (_, Part::Named(name)) if name.starts_with("text.") => "text",
            _ => "",
        };
        self.seated(clip)?.clip.knob_of(parameter(family, id)?)
    }

    /// Имя вещи, которая лежит на клипе или дорожке.
    pub(super) fn inner_name(&self, object: &ObjectId) -> Option<String> {
        match object {
            ObjectId::Effect(id) => {
                let effect = self.theirs.effects.get(id);
                let (effect, _) = effect.or_else(|| self.ours.effects.get(id))?;
                Some(effect.title().to_owned())
            }
            ObjectId::Mask(id) => {
                let mask = self.theirs.masks.get(id);
                let (mask, _) = mask.or_else(|| self.ours.masks.get(id))?;
                Some(format!("{} mask", mask.shape().label()))
            }
            ObjectId::Pin { .. } => Some("Pin".to_owned()),
            ObjectId::Zone { .. } => Some("Copy zone".to_owned()),
            ObjectId::Force { .. } => Some("Force".to_owned()),
            ObjectId::Instrument(_) => Some("Instrument".to_owned()),
            ObjectId::Pattern(_) => Some("Melody".to_owned()),
            ObjectId::Look { .. } => Some("Look".to_owned()),
            _ => None,
        }
    }

    pub(super) fn title(&self, group: &Group, loose: &[Loose<'_>]) -> String {
        let named = || loose.iter().find_map(|one| one.difference.title.clone());
        match group {
            Group::Captions(..) => "Captions".to_owned(),
            Group::Clip(clip) => self.clip_title(*clip),
            Group::Track(track) => {
                let name = self.theirs.track_name(*track);
                let name = name.or_else(|| self.ours.track_name(*track));
                format!("Track {}", name.unwrap_or_default())
            }
            Group::Marker(marker) => {
                named().map_or_else(|| self.unnamed_marker(*marker), |own| words::quote(&own))
            }
            Group::Music => "Project music".to_owned(),
            Group::Settings => "Project settings".to_owned(),
            Group::Media(media) => {
                let source = self.theirs.document.media_source(*media);
                let source = source.or_else(|| self.ours.document.media_source(*media));
                source.map_or_else(|| "File".to_owned(), |own| own.name().to_owned())
            }
            Group::Other(_) => {
                let object = loose.first().map(Loose::object);
                let own = object.and_then(|object| self.transition_name(object));
                own.or_else(named).unwrap_or_else(|| {
                    let kind = object.map(ObjectId::kind);
                    kind.map_or("Project", kind_name).to_owned()
                })
            }
        }
    }

    fn transition_name(&self, object: &ObjectId) -> Option<String> {
        let ObjectId::Transition(id) = object else {
            return None;
        };
        let known = self.theirs.transition(*id);
        let (_, own, _) = known.or_else(|| self.ours.transition(*id))?;
        Some(own.kind().label().to_owned())
    }

    /// Меток без имени на линейке бывает много: различают их по месту.
    fn unnamed_marker(&self, id: u64) -> String {
        let known = self.theirs.marker(id).or_else(|| self.ours.marker(id));
        known.map_or_else(
            || "Marker".to_owned(),
            |(_, marker)| format!("Marker at {}", words::clock(marker.at().as_secs_f64())),
        )
    }

    pub(super) fn clip_title(&self, clip: ClipId) -> String {
        let Some(seated) = self.seated(clip) else {
            return "Clip".to_owned();
        };
        let title = seated.clip.title();
        // У картинки и её звука имя одно.
        let is_sound_of_video =
            seated.clip.stream() == MediaKind::Audio && seated.clip.link().is_some();
        if is_sound_of_video {
            format!("{title} · sound")
        } else {
            title.to_owned()
        }
    }
}

/// Ручка клипа по части, у которой она лежит, и её имени.
fn parameter(family: &str, id: Id) -> Option<KeyframeParameter> {
    use KeyframeParameter as P;
    Some(match family {
        "" if id == knobs::POSITION.id() => P::Position,
        "" => {
            let mut style = StyleParameter::ALL.into_iter();
            P::Style(style.find(|own| own.described().knob().id() == id)?)
        }
        "text" => P::Text(TextParameter::from_key(id.as_str())?),
        "shape" => P::Shape(id),
        "particles" => P::Simulation(id),
        "pins" => P::Pin(id),
        "copies" => P::Copies(id),
        "physics" => P::Physics(id),
        "repaint" => P::Paint(id),
        "outside" => P::Outside(id),
        "instrument" => P::Instrument(id),
        _ => return None,
    })
}

/// Как зовут вещь, у которой своего имени нет.
const fn kind_name(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Transition => "Transition",
        ObjectKind::Compound => "Graphic",
        ObjectKind::Look => "Look",
        ObjectKind::Format => "Frame format",
        ObjectKind::Table => "Table",
        ObjectKind::TrackedObject => "Tracked object",
        ObjectKind::Instrument => "Instrument",
        ObjectKind::Pattern | ObjectKind::Note => "Melody",
        ObjectKind::Effect | ObjectKind::SharedEffect | ObjectKind::EffectFolder => "Effect",
        ObjectKind::Mask => "Mask",
        _ => "Project",
    }
}

/// Имена частей для перечня: «Interview.mp4 (opacity)». Объект, названный целиком, по частям уже не перечисляют.
pub(in crate::app) fn names_of(units: &[Unit], documents: [&Project; 2]) -> Vec<String> {
    let sides = documents.map(Index::of);
    let [first, second] = &sides;
    let named = units.iter().map(|unit| name_of(unit, [first, second]));
    let named: Vec<_> = named.collect();
    let is_whole = |title: &str| {
        let mut whole = named.iter().filter(|(_, part)| part.is_none());
        whole.any(|(known, _)| known == title)
    };
    let mut names: Vec<String> = Vec::new();
    for (title, part) in &named {
        let name = match part {
            Some(_) if is_whole(title) => continue,
            Some(part) => format!("{title} ({part})"),
            None => title.clone(),
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// Имя объекта и, если речь не о нём целиком, его части.
fn name_of(unit: &Unit, [first, second]: [&Index<'_>; 2]) -> (String, Option<String>) {
    let reader = Reader {
        theirs: first,
        ours: second,
    };
    let difference = Difference {
        side: Side::Theirs,
        unit: unit.clone(),
        title: operations::title_of(first.document, &unit.object)
            .or_else(|| operations::title_of(second.document, &unit.object)),
        base: None,
        ours: None,
        theirs: None,
        rule: None,
        because_of: None,
    };
    let one = reader.loose(&difference);
    let title = reader.title(&reader.group(&one), std::slice::from_ref(&one));
    let title = match reader.home(one.object()) {
        Some(Home::Clip(clip)) => reader.clip_title(clip),
        _ => title,
    };
    let part = reader.about(&one, words::part_name);
    let inner = reader.inner_name(one.object());
    let inner = inner.map(|own| words::lowered(&own));
    let about: Vec<_> = inner.into_iter().chain(part).collect();
    (title, (!about.is_empty()).then(|| about.join(", ")))
}
