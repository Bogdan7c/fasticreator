//! Ручки: что это за ручка, где она стоит сейчас и откуда берётся её значение.
use crate::wire::{
    Wire,
    ids::Key,
    keys::KnobRef,
    knobs::{KnobValue, unit_word},
};
use document::model::{
    copies::{CopiesKnob, ZoneKnob},
    ids::EffectId,
    keyframe::{KeyframeParameter, StyleParameter},
    lead::LeadSource,
    mask::MaskParameter,
    physics::{PhysicsKnob, PhysicsRole},
    pins::{PinKnob, PinNumber},
    project::{Clip, ClipContent},
    shape::ShapeKind,
    simulation::{ForceKnob, ParticleKnob},
    text::TextParameter,
    time::Time,
};
use effect_catalog::{Effect, EffectTarget, Role};
use property::{
    FormKnob, Interpolation, Knob, KnobKind, KnobValue as ModelValue, Precision, Span, Unit,
};
use schemars::JsonSchema;
use serde::Serialize;

/// Пределы: ближайшее значение в них ручка и примет.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
pub struct SpanView {
    pub least: f32,
    pub most: f32,
}

impl SpanView {
    const fn of(span: Span) -> Self {
        Self {
            least: span.least,
            most: span.most,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ChoiceView {
    pub name: Key,
    pub title: String,
}

fn choices(choice: &property::Choice) -> Vec<ChoiceView> {
    let options = choice.options().iter();
    let options = options.map(|option| ChoiceView {
        name: Key::write(&option.id),
        title: option.name.clone(),
    });
    options.collect()
}

/// Какое значение ждёт ручка.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KnobShape {
    Number {
        limits: SpanView,
        /// Удобный ход ползунка: дальше него ручку пускают только числом.
        slider: SpanView,
        #[serde(skip_serializing_if = "Option::is_none")]
        unit: Option<&'static str>,
        /// Целое число. У зерна соседние числа ничего общего не имеют.
        is_whole: bool,
    },
    Flag,
    Choice {
        options: Vec<ChoiceView>,
    },
    Color,
    Vector {
        /// Сколько в ней чисел.
        size: usize,
        limits: SpanView,
        #[serde(skip_serializing_if = "Option::is_none")]
        unit: Option<&'static str>,
    },
    Curve {
        limits: SpanView,
    },
    Gradient,
    Grid {
        limits: SpanView,
    },
    /// Круг цвета: к синему, к красному и ступени яркости.
    Wheel {
        brightness: SpanView,
    },
    /// Границы теней и светов, в ступенях от среднего серого.
    Tones {
        limits: SpanView,
    },
    /// Один оттенок: его место на круге, сдвиг, насыщенность и яркость.
    HueRange {
        places: SpanView,
    },
    /// Сетка на круге цвета.
    Warper {
        /// Сколько оттенков и колец насыщенности.
        size: [usize; 2],
    },
    /// Вид фигуры по имени.
    Form {
        options: Vec<ChoiceView>,
    },
    /// Путь пера.
    DrawnForm,
}

impl KnobShape {
    fn of(knob: &Knob) -> Self {
        let default = knob.default();
        match knob.kind() {
            KnobKind::Number(number) => Self::Number {
                limits: SpanView::of(number.limits()),
                slider: SpanView::of(number.slider()),
                unit: unit_word(number.unit()),
                is_whole: number.precision() != Precision::Fractional,
            },
            KnobKind::Flag { .. } => Self::Flag,
            KnobKind::Choice(choice) => Self::Choice {
                options: choices(choice),
            },
            KnobKind::Color(_) => Self::Color,
            KnobKind::Vector(vector) => Self::Vector {
                size: default.vector().map_or(0, <[f32]>::len),
                limits: SpanView::of(vector.limits()),
                unit: unit_word(vector.unit()),
            },
            KnobKind::Curve(curve) => Self::Curve {
                limits: SpanView::of(curve.limits()),
            },
            KnobKind::Gradient(_) => Self::Gradient,
            KnobKind::Grid(grid) => Self::Grid {
                limits: SpanView::of(grid.limits()),
            },
            KnobKind::Wheel(wheel) => Self::Wheel {
                brightness: SpanView::of(wheel.brightness()),
            },
            KnobKind::Tones(tones) => Self::Tones {
                limits: SpanView::of(tones.limits()),
            },
            KnobKind::Range(range) => Self::HueRange {
                places: SpanView::of(range.places()),
            },
            KnobKind::Warper(warper) => Self::Warper {
                size: warper.size(),
            },
            KnobKind::Form(FormKnob::Named(choice)) => Self::Form {
                options: choices(choice),
            },
            KnobKind::Form(FormKnob::Drawn(_)) => Self::DrawnForm,
        }
    }
}

/// Описание ручки: пределы, единица, варианты, заводское значение.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct KnobDescription {
    pub name: Key,
    /// Как ручка подписана в редакторе.
    pub title: String,
    pub about: String,
    pub shape: KnobShape,
    pub default: KnobValue,
    /// Ставят ли на неё ключи.
    pub is_animatable: bool,
}

impl KnobDescription {
    pub(crate) fn of(knob: &Knob) -> Self {
        Self {
            name: Key::write(&knob.id()),
            title: knob.name().to_owned(),
            about: knob.about().to_owned(),
            shape: KnobShape::of(knob),
            default: KnobValue::write(&knob.default()),
            is_animatable: knob.interpolation() != Interpolation::Never,
        }
    }
}

/// Ручки одной части клипа или одной фигуры.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct KnobFamily {
    /// Часть, под именем которой ручки зовут в командах: «text» — для «text.size». Ручки вида клипа и масок зовут без
    /// неё.
    pub family: String,
    pub knobs: Vec<KnobDescription>,
}

fn family<'a>(name: &str, knobs: impl IntoIterator<Item = &'a Knob>) -> KnobFamily {
    KnobFamily {
        family: name.to_owned(),
        knobs: knobs.into_iter().map(KnobDescription::of).collect(),
    }
}

/// Все ручки, которые бывают у клипов и масок. Ручки эффектов описывает каталог эффектов.
pub(crate) fn catalogue() -> Vec<KnobFamily> {
    let position = KeyframeParameter::Position.knob().into_iter();
    let style = StyleParameter::ALL.map(|parameter| parameter.described().knob());
    let text = TextParameter::ALL.map(|parameter| parameter.described().knob());
    let masks = MaskParameter::ALL.into_iter();
    let masks = masks.filter(|parameter| *parameter != MaskParameter::Path);
    // Номер булавки описания не меняет: у всех они одни и те же.
    let pins = PinNumber::new(1).into_iter().flat_map(pin_knobs);
    let pins = pins.chain([PinKnob::Stiffness, PinKnob::Mesh]);
    let mut families = vec![
        family("clip", position.chain(style)),
        family("text", text),
        family("mask", masks.map(|parameter| parameter.described().knob())),
        family("physics", PhysicsKnob::all()),
        family("copies", CopiesKnob::all()),
        family("copies.zone", ZoneKnob::ALL.map(ZoneKnob::knob)),
        family("particles", ParticleKnob::all()),
        family("particles.force", ForceKnob::ALL.map(ForceKnob::knob)),
        family("pins", pins.map(PinKnob::knob)),
    ];
    let shapes = ShapeKind::ALL.into_iter().chain([ShapeKind::Drawing]);
    if let Some(place) = families[0].knobs.first_mut() {
        place.shape = measured_in_frame(place.shape.clone());
    }
    families.extend(shapes.map(|kind| family(&format!("shape.{}", kind.key()), kind.knobs())));
    families
}

/// Куда эффект кладут.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EffectRole {
    /// На картинку клипа или на слой.
    Picture,
    /// На звук клипа или дорожки.
    Sound,
    /// На склейку.
    Transition,
}

/// Эффект каталога программы и его ручки.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct EffectDescription {
    pub name: Key,
    pub title: String,
    pub about: String,
    pub role: EffectRole,
    pub print: String,
    pub knobs: Vec<KnobDescription>,
}

impl EffectDescription {
    pub(crate) fn of(effect: &Effect) -> Self {
        Self {
            name: Key::write(&effect.id()),
            title: effect.name().to_owned(),
            about: effect.about().to_owned(),
            role: match (effect.role(), effect.target()) {
                (Role::Cut, _) => EffectRole::Transition,
                (Role::Clip, EffectTarget::Picture) => EffectRole::Picture,
                (Role::Clip, EffectTarget::Sound) => EffectRole::Sound,
            },
            print: effect.fingerprint().to_string(),
            knobs: effect.knobs().iter().map(KnobDescription::of).collect(),
        }
    }
}

/// Откуда берётся значение ручки в этот момент.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ValueSource {
    /// Постоянное: ни ключей, ни ведущего.
    Constant,
    Keys,
    /// Ведёт другая ручка.
    Knob,
    Sound,
    Formula,
    /// Копия графики этой ручки не трогала: значение стоит внутри самой графики.
    Graphic,
    /// Копия графики поставила своё: рукой или из строки таблицы. Из какой строки, проект не помнит.
    OwnOfCopy,
}

/// Ручка клипа в один момент.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct KnobView {
    pub knob: KnobRef,
    /// Как ручка подписана в редакторе, вместе с именем эффекта или маски, которое дал человек.
    #[schemars(extend("x-content" = true))]
    pub title: String,
    pub shape: KnobShape,
    /// Значение в спрошенный момент.
    pub now: KnobValue,
    /// Значение без ключей и ведущих.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub constant: Option<KnobValue>,
    pub source: ValueSource,
    pub is_animatable: bool,
}

/// Все ручки клипа по порядку показа.
fn parameters(clip: &Clip) -> Vec<KeyframeParameter> {
    use KeyframeParameter as P;
    let style = StyleParameter::ALL.into_iter().filter(|parameter| {
        let is_sound = *parameter == StyleParameter::Volume;
        clip.has_knob(P::Style(*parameter)) || (is_sound && has_sound(clip))
    });
    let place = clip.has_knob(P::Position).then_some(P::Position);
    let mut all: Vec<_> = place.into_iter().chain(style.map(P::Style)).collect();
    if clip.text_presentation().is_some() {
        all.extend(TextParameter::ALL.map(P::Text));
    }
    if let Some(shape) = clip.shape() {
        all.extend(shape.kind().knobs().iter().map(|knob| P::Shape(knob.id())));
    }
    for effect in clip.effects().instances() {
        all.extend(effect_parameters(effect.id(), effect.kind().knobs()));
    }
    for (owner, mask) in clip.all_masks() {
        let own = mask.parameters().filter(|parameter| {
            // Форма контура хранится точками, а не числом.
            *parameter != MaskParameter::Path && parameter.works_for(owner)
        });
        all.extend(own.map(|parameter| P::Mask {
            mask: mask.id(),
            parameter,
        }));
    }
    if let Some(pins) = clip.pins().filter(|pins| !pins.is_empty()) {
        let own = pins.numbers().flat_map(pin_knobs);
        let own = own.chain([PinKnob::Stiffness, PinKnob::Mesh]);
        all.extend(own.map(|knob| P::Pin(knob.id())));
    }
    let copies = clip.copies().into_iter();
    all.extend(copies.flat_map(|copies| copies.knob_ids()).map(P::Copies));
    let particles = clip.simulation().into_iter();
    all.extend(particles.flat_map(|own| own.knob_ids()).map(P::Simulation));
    if clip.physics().is_some() {
        all.extend(PhysicsKnob::all().iter().map(|knob| P::Physics(knob.id())));
    }
    if let Some(repaint) = clip.repaint() {
        let painted = repaint.values().keys().copied();
        all.extend(painted.chain(repaint.keyframes().moving()).map(P::Paint));
    }
    if let Some(outside) = clip.outside() {
        let knobs = outside.face().iter().filter(|knob| knob.knob.is_some());
        all.extend(knobs.map(|knob| P::Outside(knob.id)));
    }
    all.dedup();
    all
}

/// Ручки одной булавки.
fn pin_knobs(pin: PinNumber) -> [PinKnob; 3] {
    [PinKnob::Shift(pin), PinKnob::Turn(pin), PinKnob::Size(pin)]
}

fn effect_parameters(
    effect: EffectId,
    knobs: &[Knob],
) -> impl Iterator<Item = KeyframeParameter> + '_ {
    knobs.iter().map(move |knob| KeyframeParameter::Effect {
        effect,
        key: knob.id(),
    })
}

fn has_sound(clip: &Clip) -> bool {
    clip.has_own_voice() || matches!(clip.content(), ClipContent::Compound(_))
}

/// Значение ручки без ключей и ведущих.
fn constant(clip: &Clip, parameter: KeyframeParameter) -> Option<ModelValue> {
    use KeyframeParameter as P;
    match parameter {
        P::Position => {
            let style = clip.style();
            let place = document::model::mask::MaskVector::new(style.pos_x, style.pos_y);
            Some(place.into())
        }
        P::Style(parameter) => Some(ModelValue::Number(parameter.read(clip.style()))),
        P::Text(parameter) => {
            let style = clip.text_presentation()?.style();
            Some(ModelValue::Number(parameter.read(style)))
        }
        P::Effect { effect, key } => {
            let effect = clip.effects().instance(effect)?;
            let own = effect.kind().settings()?.values().get(&key).cloned();
            own.or_else(|| effect.knob(key).map(Knob::default))
        }
        P::Mask { mask, parameter } => {
            Some(ModelValue::Number(clip.mask(mask)?.values().get(parameter)))
        }
        P::Shape(key) => clip.shape()?.constant(key).cloned(),
        P::Paint(key) => clip.repaint()?.constant(key),
        P::Pin(key) => clip.pins()?.constant(key),
        P::Copies(key) => clip.copies()?.constant(key),
        P::Simulation(key) => clip.simulation()?.constant(key),
        P::Physics(key) => clip.physics()?.constant(key),
        P::Outside(key) => clip.outside()?.constant(key),
    }
}

fn source(clip: &Clip, parameter: KeyframeParameter) -> ValueSource {
    if let Some(lead) = clip.lead(parameter).filter(|lead| lead.is_on) {
        return match lead.source {
            LeadSource::Knob { .. } => ValueSource::Knob,
            LeadSource::Sound(_) => ValueSource::Sound,
            LeadSource::Formula(_) => ValueSource::Formula,
        };
    }
    if clip.keyframe_track(parameter).is_some() {
        return ValueSource::Keys;
    }
    match (parameter, clip.outside()) {
        (KeyframeParameter::Outside(key), Some(outside)) if outside.is_changed(key) => {
            ValueSource::OwnOfCopy
        }
        (KeyframeParameter::Outside(_), _) => ValueSource::Graphic,
        _ => ValueSource::Constant,
    }
}

/// Место клипа меряют пикселями проекта. Описание ручки единицы не называет: в окне её подписывают сами оси.
fn measured_in_frame(shape: KnobShape) -> KnobShape {
    match shape {
        KnobShape::Vector { size, limits, .. } => KnobShape::Vector {
            size,
            limits,
            unit: unit_word(Unit::Pixels),
        },
        other => other,
    }
}

/// Что ручка примет у этого клипа: из ролей в физике ему подходят не все.
fn shape_here(clip: &Clip, parameter: KeyframeParameter, knob: &Knob) -> KnobShape {
    let mut shape = KnobShape::of(knob);
    if parameter == KeyframeParameter::Position {
        shape = measured_in_frame(shape);
    }
    if let (KeyframeParameter::Physics(key), KnobShape::Choice { options }) =
        (parameter, &mut shape)
        && key == PhysicsKnob::Acts.id()
    {
        options.retain(|role| clip.suits(PhysicsRole::named(&role.name.0)));
    }
    shape
}

/// Ручки клипа в момент монтажа `at`.
pub(crate) fn knobs_of(clip: &Clip, at: Time) -> Vec<KnobView> {
    let views = parameters(clip).into_iter().filter_map(|parameter| {
        let knob = clip.knob_of(parameter)?;
        let now = clip.parameter_at(parameter, at)?;
        Some(KnobView {
            knob: KnobRef::write(&parameter),
            title: clip
                .parameter_label(parameter)
                .unwrap_or_else(|| knob.name().to_owned()),
            shape: shape_here(clip, parameter, knob),
            now: KnobValue::write(&now),
            constant: constant(clip, parameter).map(|value| KnobValue::write(&value)),
            source: source(clip, parameter),
            is_animatable: knob.interpolation() != Interpolation::Never,
        })
    });
    views.collect()
}
