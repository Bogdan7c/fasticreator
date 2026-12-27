//! Каталог ручек: какие они бывают и с чего начинают у нового клипа.
//!
//! Начало у ручки не одно: размер титра зависит от кадра проекта, цвет песка — от роли в физике, скорость частиц — от
//! набора. Здесь те же значения, которые поставит команда, если ручку не назвать.
use super::knobs::{KnobDescription, measured_in_frame, pin_knobs};
use crate::{
    printing::value_of,
    wire::{
        Wire, ids::Key, knobs::KnobValue, masks::MaskShape, physics::starts_of, text::TextKind,
    },
};
use document::model::{
    copies::{CopiesKnob, ZoneKnob},
    keyframe::{KeyframeParameter, StyleParameter},
    mask::{MaskParameter, MaskShape as ModelMaskShape, MaskTemplate, MaskValues},
    physics::{PhysicsKnob, PhysicsRole},
    pins::{PinKnob, PinNumber},
    settings::FrameSize,
    shape::{Shape, ShapeKind},
    simulation::{ForceKnob, ParticleKnob, ParticlePreset, Simulation, frame_ratio},
    text::{TextParameter, TextPresentation, TextStyle},
};
use property::{Knob, KnobKind, KnobValue as ModelValue};
use schemars::JsonSchema;
use serde::Serialize;

/// Ручки одной части клипа или одной фигуры.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct KnobFamily {
    /// Часть, под именем которой ручки зовут в командах: «text» — для «text.size». Ручки вида клипа и масок зовут без
    /// неё.
    pub family: String,
    pub knobs: Vec<KnobDescription>,
}

impl KnobFamily {
    fn new<'a>(name: &str, knobs: impl IntoIterator<Item = &'a Knob>) -> Self {
        Self {
            family: name.to_owned(),
            knobs: knobs.into_iter().map(KnobDescription::of).collect(),
        }
    }

    /// Новый начинает не с общего для всех кадров, а с этого.
    fn starting(mut self, start: impl Fn(&Key) -> Option<ModelValue>) -> Self {
        for knob in &mut self.knobs {
            if let Some(own) = start(&knob.name) {
                knob.default = KnobValue::write(&own);
            }
        }
        self
    }

    /// Тот, кого зовут `name`, начинает по-своему.
    fn starting_at(mut self, name: &str, start: impl Fn(&Key) -> Option<ModelValue>) -> Self {
        for knob in &mut self.knobs {
            let own = start(&knob.name).map(|own| KnobValue::write(&own));
            if let Some(own) = own.filter(|own| *own != knob.default) {
                knob.starts.insert(name.to_owned(), own);
            }
        }
        self
    }
}

/// Все ручки, которые бывают у клипов и масок, в проекте с таким кадром. Ручки эффектов описывает каталог эффектов.
pub(crate) fn catalogue(frame: FrameSize) -> Vec<KnobFamily> {
    let shapes = ShapeKind::ALL.into_iter().chain([ShapeKind::Drawing]);
    let mut families = vec![
        of_clip(),
        of_text(frame),
        of_masks(frame),
        of_physics(frame),
        // Первые копии раздвигают по самому клипу, поэтому общего начала у промежутков нет.
        KnobFamily::new("copies", CopiesKnob::all()),
        KnobFamily::new("copies.zone", ZoneKnob::ALL.map(ZoneKnob::knob)),
        of_particles(frame),
        KnobFamily::new("particles.force", ForceKnob::ALL.map(ForceKnob::knob)).starting(|knob| {
            let is_reach = knob.id() == Some(ForceKnob::Radius.knob().id());
            is_reach.then(|| ModelValue::Number(Simulation::usual_reach(frame)))
        }),
        of_pins(),
    ];
    families.extend(shapes.map(|kind| {
        let fresh = Shape::fitting(kind, frame);
        let name = format!("shape.{}", kind.key());
        KnobFamily::new(&name, kind.knobs()).starting(|knob| fresh.constant(knob.id()?).cloned())
    }));
    families
}

fn of_clip() -> KnobFamily {
    let position = KeyframeParameter::Position.knob().into_iter();
    let style = StyleParameter::ALL.map(|parameter| parameter.described().knob());
    let mut family = KnobFamily::new("clip", position.chain(style));
    if let Some(place) = family.knobs.first_mut() {
        place.shape = measured_in_frame(place.shape.clone());
    }
    family
}

fn of_text(frame: FrameSize) -> KnobFamily {
    let start = |kind: TextKind| {
        let fresh = TextPresentation::new(kind.model(), TextStyle::default()).fitted_to(frame);
        move |knob: &Key| {
            let parameter = TextParameter::from_key(knob.0.as_str())?;
            Some(ModelValue::Number(parameter.read(fresh.style())))
        }
    };
    let knobs = TextParameter::ALL.map(|parameter| parameter.described().knob());
    let family = KnobFamily::new("text", knobs).starting(start(TextKind::default()));
    let kinds = [TextKind::Subtitle, TextKind::AutomaticSubtitle].into_iter();
    kinds.fold(family, |family, kind| {
        family.starting_at(&name_of(&kind), start(kind))
    })
}

fn of_masks(frame: FrameSize) -> KnobFamily {
    let start = |values: MaskValues| {
        move |knob: &Key| {
            let parameter = MaskParameter::from_key(knob.0.as_str())?;
            Some(ModelValue::Number(values.get(parameter)))
        }
    };
    let all = MaskParameter::ALL.into_iter();
    // Форма контура — не число: её пишут точками.
    let knobs = all.filter(|parameter| *parameter != MaskParameter::Path);
    let knobs = knobs.map(|parameter| parameter.described().knob());
    let family = KnobFamily::new("mask", knobs).starting(start(MaskValues::default()));
    let frame = (frame.width() as f32, frame.height() as f32);
    ModelMaskShape::ALL
        .into_iter()
        .fold(family, |family, shape| {
            let own = start(MaskTemplate::centered(shape, frame).values);
            let own = |knob: &Key| {
                let parameter = MaskParameter::from_key(knob.0.as_str())?;
                own(knob).filter(|_| parameter.belongs_to(shape))
            };
            family.starting_at(&name_of(&MaskShape::write(&shape)), own)
        })
}

fn of_physics(frame: FrameSize) -> KnobFamily {
    let roles = match PhysicsKnob::Acts.knob().kind() {
        KnobKind::Choice(choice) => choice.options(),
        _ => &[],
    };
    let family = KnobFamily::new("physics", PhysicsKnob::all());
    roles.iter().fold(family, |family, role| {
        let role = role.id.as_str();
        let own = starts_of(PhysicsRole::named(role), frame_ratio(frame));
        family.starting_at(role, |knob| own.get(&knob.id()?).cloned())
    })
}

fn of_particles(frame: FrameSize) -> KnobFamily {
    let family = KnobFamily::new("particles", ParticleKnob::all());
    ParticlePreset::all().iter().fold(family, |family, preset| {
        let fresh = preset.simulation(frame);
        family.starting_at(preset.id().as_str(), |knob| fresh.constant(knob.id()?))
    })
}

fn of_pins() -> KnobFamily {
    // Номер булавки описания не меняет: у всех они одни и те же.
    let pins = PinNumber::new(1).into_iter().flat_map(pin_knobs);
    let pins = pins.chain([PinKnob::Stiffness, PinKnob::Mesh]);
    KnobFamily::new("pins", pins.map(PinKnob::knob))
}

/// Как вариант зовётся на проводе.
fn name_of(variant: &impl Serialize) -> String {
    let name = value_of(variant);
    name.as_str().unwrap_or_default().to_owned()
}
