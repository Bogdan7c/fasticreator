//! Связи между ручками: проект находит ведущую ручку, следит, чтобы никто не вёл сам себя, и не
//! оставляет связь без источника.
//!
//! Ведущую ищут в том же монтаже: у чужого монтажа свои часы. Если её удалили или связанный клип
//! унесли в другой монтаж, движение становится обычными ключами — картинка от этого не меняется.
use super::{
    Clip, ClipOpError, EditOutcome, Project, SequenceId,
    formulas::asleep,
    recording::{Rest, Shot},
};
use crate::model::physics::PhysicsKnob;
use crate::model::simulation::Simulation;
use crate::model::weight::{SharedPart, Weight};
use crate::model::{
    copies::Copies,
    ids::{ClipId, MaskId},
    keyframe::{KeyframeError, KeyframeParameter, StyleParameter, TimeShift},
    lead::{KnobAddress, Lead, LeadScale, LeadSource, LeadWay, kind_of, part_of},
    mask::MaskParameter,
    motion::{ClipMotions, Subject},
    performance::Performance,
    text::TextParameter,
    time::{TICKS_PER_SECOND, Time},
};
use formula::Kind;
use property::{Interpolation, Knob, KnobKind, KnobValue, Links};
use std::sync::{Arc, OnceLock};

/// Какую часть пути до дальнего края ползунка проходит ручка, которую только что связали: движение
/// видно, а кадр не разваливается. Числа стоят тут же в строке, поэтому настройки у доли нет.
const USUAL_REACH: f32 = 0.5;
/// В скольких местах клипа смотрят, куда доходит ведущая.
const COURSE_LOOKS: i64 = 600;

/// Ведущая ручка, найденная для одной связи.
#[derive(Debug)]
pub struct TiedKnob {
    /// Начало клипа, чью ручку ведут.
    start: Time,
    /// Клипы с ведущей ручкой по порядку времени. Оставлено только то, что нужно её значению.
    pieces: Vec<(Clip, KeyframeParameter)>,
    /// Записанное движение: считается один раз на документ, а нужно в каждом кадре.
    course: OnceLock<TiedCourse>,
}

essence::essence! {
    struct TiedKnob { start, pieces }
    apart {
        course: "память о посчитанном",
    }
}

impl Weight for TiedKnob {
    fn heap(&self) -> usize {
        let pieces = self.pieces.capacity() * size_of::<(Clip, KeyframeParameter)>();
        let parts = self
            .course
            .get()
            .into_iter()
            .flat_map(|course| &course.parts);
        pieces + parts.map(|part| size_of_val(&**part)).sum::<usize>()
    }

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        self.pieces
            .iter()
            .for_each(|(clip, _)| clip.note_shared(found));
    }
}

/// Движение ведущей ручки, записанное через равные промежутки.
#[derive(Debug)]
pub struct TiedCourse {
    /// Секунда первой записи от начала ведомого клипа и шаг.
    pub from: f32,
    pub step: f32,
    /// Записи каждой части значения отдельно.
    pub parts: Vec<Arc<[f32]>>,
}

/// Чаще движение не записывают: за такое время экран не успеет обновиться дважды.
const FINEST_COURSE_STEP: f64 = 1.0 / 120.0;
/// Больше записей видеопамяти не отдают: у часового клипа промежутки станут длиннее.
const MOST_COURSE_SAMPLES: f64 = 16_384.0;

/// Связи внутри клипов при обычном сравнении не раскрываются, а здесь важны и они: ведущую могла
/// сдвинуть её собственная ведущая.
impl PartialEq for TiedKnob {
    fn eq(&self, other: &Self) -> bool {
        self.start == other.start
            && self.pieces.len() == other.pieces.len()
            && self
                .pieces
                .iter()
                .zip(&other.pieces)
                .all(|(one, another)| one == another && one.0.is_led_like(&another.0))
    }
}

impl TiedKnob {
    /// Значение ведущей в момент `local` от начала ведомого клипа. До своего клипа она стоит на его
    /// первом значении, после — на последнем.
    pub fn value_at(&self, local: Time) -> Option<KnobValue> {
        let at = Time::from_ticks(self.start.ticks().saturating_add(local.ticks()));
        let started = |piece: &&(Clip, KeyframeParameter)| piece.0.start() <= at;
        let current = self.pieces.iter().rev().find(started);
        let (clip, knob) = current.or(self.pieces.first())?;
        clip.parameter_at(*knob, at)
    }

    /// Движение ведущей вокруг ведомого клипа длиной `length`: с запасом в такую же длину до и после него.
    pub(in crate::model) fn course(&self, length: Time) -> &TiedCourse {
        self.course.get_or_init(|| {
            let length = length.as_secs_f64().max(FINEST_COURSE_STEP);
            let whole = length * 3.0;
            let step = FINEST_COURSE_STEP.max(whole / (MOST_COURSE_SAMPLES - 1.0));
            let count = (whole / step).ceil() as i64 + 1;
            let looks: Vec<Option<KnobValue>> = (0..count)
                .map(|number| {
                    let seconds = number as f64 * step - length;
                    self.value_at(Time::from_ticks((seconds * TICKS_PER_SECOND as f64) as i64))
                })
                .collect();
            let first = looks.iter().flatten().next();
            let parts = first.and_then(kind_of).map_or(0, Kind::parts);
            let recorded = |part| {
                let looks = looks.iter();
                let numbers = looks.map(|look| look.as_ref().map_or(0.0, |it| part_of(it, part)));
                numbers.collect()
            };
            TiedCourse {
                from: -length as f32,
                step: step as f32,
                parts: (0..parts).map(recorded).collect(),
            }
        })
    }

    /// Клипы с ведущей ручкой, какими их нашли.
    pub(in crate::model) fn clips(&self) -> impl Iterator<Item = &Clip> {
        self.pieces.iter().map(|(clip, _)| clip)
    }

    /// Та же ведущая, но клипы у неё поправлены. Записанное движение посчитают по ним заново.
    pub(in crate::model) fn with_clips(&self, change: impl Fn(&mut Clip)) -> Self {
        let mut pieces = self.pieces.clone();
        for (clip, _) in &mut pieces {
            change(clip);
        }
        Self {
            start: self.start,
            pieces,
            course: OnceLock::new(),
        }
    }

    /// Откуда ведущая начинала.
    pub fn origin(&self) -> Option<KnobValue> {
        let (clip, knob) = self.pieces.first()?;
        clip.parameter_at(*knob, clip.start())
    }
}

/// Одно и то же действие с набором ручек, к которому относится `$parameter`.
macro_rules! with_knobs {
    ($clip:expr, $parameter:expr, ($knobs:ident, $key:ident) => $action:expr) => {
        match $parameter {
            KeyframeParameter::Style($key) => Some(&$clip.keyframes).map(|$knobs| $action),
            KeyframeParameter::Effect { effect, key: $key } => $clip
                .effects
                .instance(effect)
                .map(|it| it.keyframes())
                .map(|$knobs| $action),
            KeyframeParameter::Mask {
                mask,
                parameter: $key,
            } => $clip
                .mask(mask)
                .map(|it| it.keyframes())
                .map(|$knobs| $action),
            KeyframeParameter::Text($key) => $clip
                .text_presentation()
                .map(|it| it.keyframes())
                .map(|$knobs| $action),
            KeyframeParameter::Shape($key) => {
                $clip.shape().map(|it| it.keyframes()).map(|$knobs| $action)
            }
            KeyframeParameter::Paint($key) => $clip
                .repaint()
                .map(|it| it.keyframes())
                .map(|$knobs| $action),
            KeyframeParameter::Pin($key) => {
                $clip.pins().map(|it| it.keyframes()).map(|$knobs| $action)
            }
            KeyframeParameter::Copies($key) => $clip
                .copies()
                .map(|it| it.keyframes())
                .map(|$knobs| $action),
            KeyframeParameter::Simulation($key) => $clip
                .simulation()
                .map(|it| it.keyframes())
                .map(|$knobs| $action),
            KeyframeParameter::Physics($key) => $clip
                .physics()
                .map(|it| it.keyframes())
                .map(|$knobs| $action),
            KeyframeParameter::Outside($key) => $clip
                .outside()
                .map(|it| it.keyframes())
                .map(|$knobs| $action),
            KeyframeParameter::Instrument($key) => $clip
                .performance()
                .map(|it| it.keyframes())
                .map(|$knobs| $action),
            KeyframeParameter::Position => None,
        }
    };
}

/// То же, что [`with_knobs`], когда ручки меняют. У места клипа ключи свои: им занимается вызывающий.
macro_rules! with_knobs_mut {
    ($clip:expr, $parameter:expr, ($knobs:ident, $key:ident) => $action:expr) => {
        match $parameter {
            KeyframeParameter::Style($key) => {
                Some($clip.keyframes.numbers_mut()).map(|$knobs| $action)
            }
            KeyframeParameter::Effect { effect, key: $key } => $clip
                .effects
                .instance_mut(effect)
                .map(|it| it.keyframes_mut())
                .map(|$knobs| $action),
            KeyframeParameter::Mask {
                mask,
                parameter: $key,
            } => $clip
                .mask_mut(mask)
                .map(|it| it.keyframes_mut())
                .map(|$knobs| $action),
            KeyframeParameter::Text($key) => $clip
                .text_presentation
                .as_deref_mut()
                .map(|it| it.keyframes_mut())
                .map(|$knobs| $action),
            KeyframeParameter::Shape($key) => $clip
                .shape_mut()
                .map(|it| it.keyframes_mut())
                .map(|$knobs| $action),
            KeyframeParameter::Paint($key) => $clip
                .repaint_mut()
                .map(|it| it.keyframes_mut())
                .map(|$knobs| $action),
            KeyframeParameter::Pin($key) => $clip
                .pins_mut()
                .map(|it| it.keyframes_mut())
                .map(|$knobs| $action),
            KeyframeParameter::Copies($key) => $clip
                .copies_mut()
                .map(|it| it.keyframes_mut())
                .map(|$knobs| $action),
            KeyframeParameter::Simulation($key) => $clip
                .simulation_mut()
                .map(|it| it.keyframes_mut())
                .map(|$knobs| $action),
            KeyframeParameter::Physics($key) => $clip
                .physics_mut()
                .map(|it| it.keyframes_mut())
                .map(|$knobs| $action),
            KeyframeParameter::Outside($key) => $clip
                .outside_mut()
                .map(|it| it.keyframes_mut())
                .map(|$knobs| $action),
            KeyframeParameter::Instrument($key) => $clip
                .performance_mut()
                .map(|it| it.keyframes_mut())
                .map(|$knobs| $action),
            KeyframeParameter::Position => None,
        }
    };
}
pub(super) use with_knobs_mut;

impl Clip {
    /// Кто ведёт ручку. `None` — никто.
    pub fn lead(&self, parameter: KeyframeParameter) -> Option<&Lead> {
        if parameter == KeyframeParameter::Position {
            return self.keyframes.place_lead();
        }
        with_knobs!(self, parameter, (knobs, key) => knobs.lead(key)).flatten()
    }

    /// Все связи клипа.
    pub fn leads(&self) -> impl Iterator<Item = (KeyframeParameter, &Lead)> {
        let place = self.keyframes.place_lead().into_iter();
        let place = place.map(|lead| (KeyframeParameter::Position, lead));
        let style = self.keyframes.leads();
        let style = style.map(|(key, lead)| (KeyframeParameter::Style(key), lead));
        let effects = self.effects.instances().iter().flat_map(|instance| {
            let effect = instance.id();
            let leads = instance.keyframes().leads();
            leads.map(move |(key, lead)| (KeyframeParameter::Effect { effect, key }, lead))
        });
        let masks = self.all_masks().flat_map(|(_, mask)| {
            let id = mask.id();
            let leads = mask.keyframes().leads();
            leads.map(move |(parameter, lead)| {
                (
                    KeyframeParameter::Mask {
                        mask: id,
                        parameter,
                    },
                    lead,
                )
            })
        });
        let text = self.text_presentation().into_iter();
        let text = text.flat_map(|text| text.keyframes().leads());
        let text = text.map(|(key, lead)| (KeyframeParameter::Text(key), lead));
        let shape = self.shape().into_iter();
        let shape = shape.flat_map(|shape| shape.keyframes().leads());
        let shape = shape.map(|(key, lead)| (KeyframeParameter::Shape(key), lead));
        let paint = self.repaint().into_iter();
        let paint = paint.flat_map(|repaint| repaint.keyframes().leads());
        let paint = paint.map(|(key, lead)| (KeyframeParameter::Paint(key), lead));
        let pins = self.pins.keyframes().leads();
        let pins = pins.map(|(key, lead)| (KeyframeParameter::Pin(key), lead));
        let copies = self.copies().into_iter();
        let copies = copies.flat_map(|copies| copies.keyframes().leads());
        let copies = copies.map(|(key, lead)| (KeyframeParameter::Copies(key), lead));
        let simulation = self.simulation().into_iter();
        let simulation = simulation.flat_map(|simulation| simulation.keyframes().leads());
        let simulation = simulation.map(|(key, lead)| (KeyframeParameter::Simulation(key), lead));
        let physics = self.physics().into_iter();
        let physics = physics.flat_map(|physics| physics.keyframes().leads());
        let physics = physics.map(|(key, lead)| (KeyframeParameter::Physics(key), lead));
        let outside = self.outside.keyframes().leads();
        let outside = outside.map(|(key, lead)| (KeyframeParameter::Outside(key), lead));
        let instrument = self.performance().into_iter();
        let instrument = instrument.flat_map(|own| own.keyframes().leads());
        let instrument = instrument.map(|(key, lead)| (KeyframeParameter::Instrument(key), lead));
        let all = place.chain(style).chain(effects).chain(masks);
        let all = all.chain(text).chain(shape).chain(paint).chain(pins);
        let all = all.chain(copies).chain(simulation);
        all.chain(physics).chain(outside).chain(instrument)
    }

    pub(super) fn lead_mut(&mut self, parameter: KeyframeParameter) -> Option<&mut Lead> {
        match parameter {
            KeyframeParameter::Position => self.keyframes.place_lead_mut().as_mut(),
            KeyframeParameter::Style(key) => self.keyframes.numbers_mut().lead_mut(key),
            KeyframeParameter::Effect { effect, key } => {
                let instance = self.effects.instance_mut(effect)?;
                instance.keyframes_mut().lead_mut(key)
            }
            KeyframeParameter::Mask { mask, parameter } => {
                self.mask_mut(mask)?.keyframes_mut().lead_mut(parameter)
            }
            KeyframeParameter::Text(key) => {
                let text = self.text_presentation.as_deref_mut()?;
                text.keyframes_mut().lead_mut(key)
            }
            KeyframeParameter::Shape(key) => self.shape_mut()?.keyframes_mut().lead_mut(key),
            KeyframeParameter::Paint(key) => self.repaint_mut()?.keyframes_mut().lead_mut(key),
            KeyframeParameter::Pin(key) => self.pins_mut()?.keyframes_mut().lead_mut(key),
            KeyframeParameter::Copies(key) => self.copies_mut()?.keyframes_mut().lead_mut(key),
            KeyframeParameter::Simulation(key) => {
                self.simulation_mut()?.keyframes_mut().lead_mut(key)
            }
            KeyframeParameter::Physics(key) => self.physics_mut()?.keyframes_mut().lead_mut(key),
            KeyframeParameter::Outside(key) => self.outside_mut()?.keyframes_mut().lead_mut(key),
            KeyframeParameter::Instrument(key) => {
                self.performance_mut()?.keyframes_mut().lead_mut(key)
            }
        }
    }

    pub(super) fn set_lead(
        &mut self,
        parameter: KeyframeParameter,
        lead: Option<Lead>,
    ) -> Result<(), KeyframeError> {
        if parameter == KeyframeParameter::Position {
            *self.keyframes.place_lead_mut() = lead;
            return Ok(());
        }
        with_knobs_mut!(self, parameter, (knobs, key) => knobs.set_lead(key, lead))
            .ok_or(KeyframeError::ParameterNotAnimated)
    }

    /// Ведут ли связи обоих клипов одинаково. Сами просьбы уже сравнили вместе с ручками.
    pub fn is_led_like(&self, other: &Self) -> bool {
        let mut others = other.leads();
        let same = self.leads().all(|(parameter, lead)| {
            others
                .next()
                .is_some_and(|(known, another)| known == parameter && lead.leads_like(another))
        });
        // Ручка графики, которой копия не касалась, стоит так, как стоит внутри.
        let is_same_instrument = match (self.performance(), other.performance()) {
            (Some(own), Some(other)) => own.sounds_like(other),
            _ => true,
        };
        same && is_same_instrument
            && others.next().is_none()
            && self.outside.face() == other.outside.face()
    }

    /// Описание ручки: своё у клипа, маски и титра или у эффекта.
    pub fn knob_of(&self, parameter: KeyframeParameter) -> Option<&Knob> {
        match parameter {
            KeyframeParameter::Effect { effect, key } => self.effects.instance(effect)?.knob(key),
            KeyframeParameter::Shape(key) => self.shape()?.knob(key),
            KeyframeParameter::Outside(key) => self.outside()?.knob(key),
            KeyframeParameter::Instrument(key) => self.performance()?.knob(key),
            _ => parameter.knob(),
        }
    }

    /// Есть ли у клипа эта ручка и может ли она вести или быть ведомой.
    pub fn takes_lead(&self, parameter: KeyframeParameter) -> bool {
        let knob = self.knob_of(parameter);
        parameter.can_be_led()
            && self.has_knob(parameter)
            && knob.is_some_and(|knob| knob.interpolation() != Interpolation::Never)
    }

    /// Показывает ли клип эту ручку человеку. Вид хранит каждый клип, но у звука нет размера, у
    /// титра — обрезки, а у слоя эффектов — ничего, кроме силы.
    pub fn has_knob(&self, parameter: KeyframeParameter) -> bool {
        use StyleParameter as Style;
        // Место — одна ручка или две, но не всё сразу.
        let is_apart = self.style.separate_axes;
        match parameter {
            KeyframeParameter::Position => {
                let subject = self.motion_subject();
                !is_apart && subject.is_some_and(|subject| subject != Subject::Layer)
            }
            KeyframeParameter::Style(knob) => match self.motion_subject() {
                None => false,
                Some(Subject::Layer) => knob == Style::Opacity,
                Some(subject) => match knob {
                    Style::PositionX | Style::PositionY => is_apart,
                    Style::ScaleY => !self.style.uniform_scale,
                    Style::CropLeft | Style::CropRight | Style::CropTop | Style::CropBottom => {
                        matches!(subject, Subject::Picture | Subject::Graphic)
                    }
                    _ => true,
                },
            },
            KeyframeParameter::Mask { mask, parameter } => self
                .all_masks()
                .any(|(owner, own)| own.id() == mask && parameter.works_for(owner)),
            KeyframeParameter::Effect { .. }
            | KeyframeParameter::Text(_)
            | KeyframeParameter::Shape(_)
            | KeyframeParameter::Paint(_)
            | KeyframeParameter::Pin(_)
            | KeyframeParameter::Copies(_)
            | KeyframeParameter::Simulation(_)
            | KeyframeParameter::Physics(_)
            | KeyframeParameter::Instrument(_)
            | KeyframeParameter::Outside(_) => self.parameter_at(parameter, self.start()).is_some(),
        }
    }

    /// Двигают ли ручку ключи или другая ручка.
    pub fn moves(&self, parameter: KeyframeParameter) -> bool {
        self.keyframe_track(parameter).is_some() || self.lead(parameter).is_some()
    }

    /// Каким должно стать своё значение ручки, чтобы в момент монтажа `at` было видно `shown`.
    /// `None` — ручку целиком решает ведущая, и крутить её незачем.
    pub fn own_for_shown(
        &self,
        parameter: KeyframeParameter,
        shown: KnobValue,
        at: Time,
    ) -> Option<KnobValue> {
        match self.lead(parameter) {
            Some(lead) => lead.own_for(&shown, self.local_time(at)),
            None => Some(shown),
        }
    }

    /// Клип, в котором осталось только нужное значению `parameter`: в копии для ведомого лишние связи
    /// тянули бы за собой чужие клипы, а те — следующие.
    fn only(&self, parameter: KeyframeParameter) -> Self {
        let mut copy = self.clone();
        copy.motions = ClipMotions::default();
        let kept = nodes(self, parameter);
        let others: Vec<_> = self
            .leads()
            .map(|(known, _)| known)
            .filter(|known| !nodes(self, *known).iter().any(|node| kept.contains(node)))
            .collect();
        for other in others {
            // Связь только что была на месте.
            let _ = copy.set_lead(other, None);
        }
        copy
    }

    /// Та же ручка у другой половины разрезанного клипа: эффекты и маски там под новыми номерами,
    /// но в том же порядке.
    pub(super) fn same_knob_in(
        &self,
        other: &Self,
        parameter: KeyframeParameter,
    ) -> Option<KeyframeParameter> {
        Some(match parameter {
            KeyframeParameter::Effect { effect, key } => {
                let mut own = self.effects.instances().iter();
                let place = own.position(|instance| instance.id() == effect)?;
                let effect = other.effects.instances().get(place)?.id();
                KeyframeParameter::Effect { effect, key }
            }
            KeyframeParameter::Mask { mask, parameter } => {
                let place = self.all_masks().position(|(_, own)| own.id() == mask)?;
                let mask: MaskId = other.all_masks().nth(place)?.1.id();
                KeyframeParameter::Mask { mask, parameter }
            }
            same => same,
        })
    }

    /// Переводит связи с оригиналов на копии: пары — оригинал и копия. Источники, которых не
    /// копировали, остаются прежними.
    pub(super) fn move_leads(&mut self, copies: &[(Self, Self)]) {
        let moved = |piece: &KnobAddress| {
            let mut copies = copies.iter();
            let (own, copy) = copies.find(|(own, _)| own.id() == piece.clip)?;
            Some(KnobAddress {
                clip: copy.id(),
                knob: own.same_knob_in(copy, piece.knob)?,
            })
        };
        let led: Vec<_> = self.leads().map(|(parameter, _)| parameter).collect();
        for parameter in led {
            let groups = self.lead_mut(parameter).into_iter();
            for piece in groups.flat_map(Lead::groups_mut).flatten() {
                *piece = moved(piece).unwrap_or(*piece);
            }
        }
    }

    /// Превращает то, что видно, в обычные ключи и снимает связь. Формула остаётся выключенной и помнит, что
    /// под ней было. `frame` — длина кадра.
    pub(super) fn bake_lead(&mut self, parameter: KeyframeParameter, frame: Time) {
        let Some(lead) = self.lead(parameter) else {
            return;
        };
        let sleeping = lead.formula().cloned();
        if !lead.can_answer() {
            // Ведущей никогда и не видели: она пропала из файла. Своё движение ручки не трогаем.
            let _ = self.set_lead(parameter, sleeping.map(asleep));
            return;
        }
        let before = sleeping.is_some().then(|| self.kept_motion(parameter));
        let length = self.duration().ticks();
        let count = length / frame.ticks().max(1);
        let mut moments: Vec<Time> = (0..=count)
            .map(|index| Time::from_ticks(index * frame.ticks()))
            .collect();
        if moments.last().is_some_and(|last| last.ticks() < length) {
            moments.push(self.duration());
        }
        let start = self.start().ticks();
        let shown =
            |local: &Time| self.parameter_at(parameter, Time::from_ticks(start + local.ticks()));
        let values: Option<Vec<KnobValue>> = moments.iter().map(shown).collect();
        // Связь стояла на этой ручке: снимается она всегда, а значения есть у каждой.
        let _ = self.set_lead(parameter, None);
        if let Some(values) = values {
            let shot = Shot {
                moments: &moments,
                values: &values,
                tolerance: self.invisible(parameter),
            };
            self.put_shot(parameter, &shot, Rest::Dropped);
        }
        if let (Some(formula), Some(before)) = (sleeping, before) {
            let lead = asleep(formula.with_before(before.map(Arc::new)));
            let _ = self.set_lead(parameter, Some(lead));
        }
    }
}

/// Узлы графа, из которых складывается ручка: место целиком — это обе оси, а высота с закрытыми
/// пропорциями повторяет ширину. X от Y при этом зависеть может: это разные узлы.
fn nodes(clip: &Clip, parameter: KeyframeParameter) -> Vec<KeyframeParameter> {
    match parameter {
        KeyframeParameter::Position => StyleParameter::PLACE.map(KeyframeParameter::Style).to_vec(),
        KeyframeParameter::Style(StyleParameter::ScaleY) if clip.style.uniform_scale => {
            vec![KeyframeParameter::Style(StyleParameter::Scale)]
        }
        other => vec![other],
    }
}

type Node = (ClipId, KeyframeParameter);
/// Ведомая ручка в своём монтаже.
type Reader = (SequenceId, KnobAddress);

impl Project {
    /// Ставит ручке ведущую, меняет связь или снимает её (`None`).
    pub(crate) fn lead_clip_knob(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        lead: Option<Lead>,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        if let Some(lead) = &lead
            && let Some(formula) = lead.formula()
        {
            self.check_formula(lead, formula, clip, parameter)?;
        }
        if let Some(lead) = &lead {
            let refused = ClipOpError::Keyframe(KeyframeError::ParameterNotAnimated);
            if !known.takes_lead(parameter) {
                return Err(refused);
            }
            if let LeadSource::Knob { pieces, .. } = &lead.source {
                let reader = KnobAddress {
                    clip,
                    knob: parameter,
                };
                if pieces.is_empty() || pieces.iter().any(|it| !self.can_lead(*it, reader)) {
                    return Err(ClipOpError::LeadRejected);
                }
            }
            if let LeadSource::Sound(_) = &lead.source {
                let reader = KnobAddress {
                    clip,
                    knob: parameter,
                };
                if !self.is_free_of_sound_circles(reader, &lead.source) {
                    return Err(ClipOpError::LeadRejected);
                }
            }
        }
        self.edit_animation(clip, |clip| {
            let lead = lead.map(|lead| clip.awake(parameter, lead));
            clip.set_lead(parameter, lead)
        })
    }

    /// Превращает движение ведомой ручки в обычные ключи.
    pub(crate) fn bake_clip_lead(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
    ) -> Result<EditOutcome, ClipOpError> {
        let frame = self.settings().frame_rate().frame_duration();
        let lead = self.clip(clip).and_then(|clip| clip.lead(parameter));
        if lead.is_some_and(Lead::differs_per_copy) {
            // Ключи у копий общие: вместо волны вышло бы движение одной первой.
            return Err(ClipOpError::FormulaRejected);
        }
        self.edit_animation(clip, |clip| {
            clip.lead(parameter).ok_or(KeyframeError::KeyNotFound)?;
            clip.bake_lead(parameter, frame);
            Ok(())
        })
    }

    /// Может ли `source` вести `reader`: ручка есть, значения одного вида, и круга не выйдет.
    pub fn can_lead(&self, source: KnobAddress, reader: KnobAddress) -> bool {
        let found = self.clip(source.clip).zip(self.clip(reader.clip));
        let Some((leading, led)) = found else {
            return false;
        };
        let value_of = |clip: &Clip, knob| clip.parameter_at(knob, clip.start());
        let same_kind = value_of(leading, source.knob)
            .zip(value_of(led, reader.knob))
            .is_some_and(|(one, another)| is_same_kind(&one, &another));
        same_kind && self.can_feed(source, reader)
    }

    /// То же для формулы: вид значений у неё может быть любым.
    pub fn can_feed(&self, source: KnobAddress, reader: KnobAddress) -> bool {
        let found = self.clip(source.clip).zip(self.clip(reader.clip));
        let Some((leading, led)) = found else {
            return false;
        };
        if !leading.takes_lead(source.knob) {
            return false;
        }
        // Прежняя связь этой ручки уйдёт, поэтому в счёт не идёт.
        let own: Vec<Node> = nodes_of(led, reader.knob);
        let pairs = self.lead_pairs(self.open_sequence());
        let (mut links, _) = Links::restored(pairs.filter(|(led, _)| !own.contains(led)));
        let sources = nodes_of(leading, source.knob);
        let is_straight = own.iter().all(|own| {
            sources
                .iter()
                .all(|from| links.connect(*own, *from).is_ok())
        });
        let source = LeadSource::Knob {
            pieces: vec![source],
            delay: TimeShift::default(),
        };
        is_straight && self.is_free_of_sound_circles(reader, &source)
    }

    /// Пары «ведомый узел, ведущий узел» одного монтажа.
    pub(super) fn lead_pairs(&self, sequence: SequenceId) -> impl Iterator<Item = (Node, Node)> {
        let montage = self.montage(sequence).into_iter();
        montage
            .flat_map(move |montage| montage.asking_clips())
            .flat_map(move |clip| {
                clip.leads().flat_map(move |(parameter, lead)| {
                    let own = nodes_of(clip, parameter);
                    let sources: Vec<Node> = lead
                        .groups()
                        .flatten()
                        .filter_map(|piece| {
                            let source = self.clip_in(sequence, piece.clip)?;
                            Some(nodes_of(source, piece.knob))
                        })
                        .flatten()
                        .collect();
                    let pairs = own.into_iter().flat_map(move |own| {
                        let sources = sources.clone();
                        sources.into_iter().map(move |source| (own, source))
                    });
                    pairs.collect::<Vec<_>>()
                })
            })
    }

    /// Стоит ли клип в этом монтаже и есть ли у него такая ручка.
    pub(super) fn is_leading(&self, sequence: SequenceId, piece: KnobAddress) -> bool {
        self.clip_in(sequence, piece.clip)
            .is_some_and(|clip| clip.parameter_at(piece.knob, clip.start()).is_some())
    }

    /// Клип разрезали: у связей, которые вела его ручка, теперь два источника.
    pub(super) fn share_leading(&mut self, left: ClipId, right: ClipId) {
        let Some((first, second)) = self.clip(left).cloned().zip(self.clip(right).cloned()) else {
            return;
        };
        for clip in self.clips_where(|clip| clip.leads().next().is_some()) {
            let led: Vec<_> = clip.leads().map(|(parameter, _)| parameter).collect();
            for parameter in led {
                let groups = clip.lead_mut(parameter).into_iter();
                for pieces in groups.flat_map(Lead::groups_mut) {
                    let cut = pieces.iter().filter(|piece| piece.clip == left);
                    let added = cut.filter_map(|piece| {
                        let knob = first.same_knob_in(&second, piece.knob)?;
                        Some(KnobAddress { clip: right, knob })
                    });
                    let added: Vec<_> = added.collect();
                    pieces.extend(added);
                }
            }
        }
    }

    /// Копии клипов вставлены вместе: связи между ними переводятся с оригиналов на копии. `copies` —
    /// оригинал, каким он был, и номер копии.
    pub(super) fn move_leads_to_copies(&mut self, copies: &[(Clip, ClipId)]) {
        let known = copies.iter();
        let pairs: Vec<(Clip, Clip)> = known
            .filter_map(|(own, copy)| Some((own.clone(), self.clip(*copy)?.clone())))
            .collect();
        for clip in self.clips_where(|clip| copies.iter().any(|(_, copy)| *copy == clip.id())) {
            clip.move_leads(&pairs);
        }
    }

    /// Отдаёт каждой связи её ведущую. Вызывается после любой правки. Связь, которой некому вести,
    /// становится ключами.
    pub(super) fn tie_leads(&mut self) {
        let sequences: Vec<SequenceId> = self.sequences().map(|(sequence, _)| sequence).collect();
        for sequence in sequences {
            self.tie_leads_in(sequence);
        }
    }

    /// То же для одного монтажа.
    pub(super) fn tie_leads_in(&mut self, sequence: SequenceId) {
        let readers = self.led_knobs(sequence);
        if readers.is_empty() {
            return;
        }
        let readers: Vec<Reader> = readers
            .into_iter()
            .filter(|reader| self.keep_living_pieces(*reader))
            .collect();
        for reader in self.leaders_first(sequence, readers) {
            self.tie_lead(reader);
        }
    }

    pub(super) fn led_knobs(&self, sequence: SequenceId) -> Vec<Reader> {
        let montage = self.montage(sequence).into_iter();
        let clips = montage.flat_map(|montage| montage.asking_clips());
        let led = clips.flat_map(|clip| {
            let by_knobs = clip
                .leads()
                .filter(|(_, lead)| lead.groups().next().is_some());
            by_knobs.map(|(knob, _)| {
                let clip = clip.id();
                (sequence, KnobAddress { clip, knob })
            })
        });
        led.collect()
    }

    /// Забывает исчезнувшие куски ведущих. `false` — у какой-то не осталось ни одного, и движение запечено.
    fn keep_living_pieces(&mut self, (sequence, reader): Reader) -> bool {
        let lead = self
            .clip_in(sequence, reader.clip)
            .and_then(|clip| clip.lead(reader.knob));
        let Some(lead) = lead else {
            return false;
        };
        let is_alive = |piece: &&KnobAddress| self.is_leading(sequence, **piece);
        let living = |pieces: &Vec<KnobAddress>| pieces.iter().filter(is_alive).copied().collect();
        let living: Vec<Vec<KnobAddress>> = lead.groups().map(living).collect();
        let is_led = living.iter().all(|pieces| !pieces.is_empty());
        let is_same = lead.groups().zip(&living).all(|(known, now)| known == now);
        // Спящая формула картинку не меняет, и запекать её второй раз нечего.
        let is_asleep = lead.formula().is_some() && !lead.is_on;
        if is_same {
            return is_led;
        }
        if !is_led && !is_asleep {
            self.release(sequence, reader);
        }
        let lead = self
            .clip_in_mut(sequence, reader.clip)
            .and_then(|clip| clip.lead_mut(reader.knob));
        for (pieces, living) in lead.into_iter().flat_map(Lead::groups_mut).zip(living) {
            *pieces = living;
        }
        is_led
    }

    /// Снимает связь, оставляя движение ключами.
    fn release(&mut self, sequence: SequenceId, reader: KnobAddress) {
        let frame = self.settings().frame_rate().frame_duration();
        let baked = self.clip_in_mut(sequence, reader.clip).map(|clip| {
            clip.bake_lead(reader.knob, frame);
            clip.clone()
        });
        if let Some(baked) = baked {
            self.adopt_instrument(&baked);
        }
    }

    /// Связи в таком порядке, что каждая ведущая уже нашла свою ведущую. Связь, которая замкнула бы
    /// круг, снимается: так бывает, когда вид ведомого клипа вставили на его же ведущую.
    fn leaders_first(&mut self, sequence: SequenceId, readers: Vec<Reader>) -> Vec<Reader> {
        let mut links = Links::default();
        let mut accepted = Vec::new();
        for reader in readers {
            let found = self.clip_in(sequence, reader.1.clip);
            let Some((clip, lead)) = found.and_then(|clip| Some((clip, clip.lead(reader.1.knob)?)))
            else {
                continue;
            };
            let own = nodes_of(clip, reader.1.knob);
            let sources: Vec<Node> = lead
                .groups()
                .flatten()
                .filter_map(|piece| {
                    let source = self.clip_in(sequence, piece.clip)?;
                    Some(nodes_of(source, piece.knob))
                })
                .flatten()
                .collect();
            let is_straight = own.iter().all(|own| {
                sources
                    .iter()
                    .all(|from| links.connect(*own, *from).is_ok())
            });
            if is_straight {
                accepted.push((reader, own));
            } else {
                for node in &own {
                    for source in &sources {
                        links.disconnect(*node, *source);
                    }
                }
                self.release(sequence, reader.1);
            }
        }
        // Чем больше узлов зависит от ручки, тем раньше её очередь: ведущая зависима у всех, кого
        // ведёт, и ещё у их ведомых.
        accepted.sort_by_key(|(_, own)| {
            let followers = own.iter().map(|node| links.affected_by(*node).len());
            std::cmp::Reverse(followers.max().unwrap_or(0))
        });
        accepted.into_iter().map(|(reader, _)| reader).collect()
    }

    fn tie_lead(&mut self, (sequence, reader): Reader) {
        let Some(clip) = self.clip_in(sequence, reader.clip) else {
            return;
        };
        let Some(lead) = clip.lead(reader.knob) else {
            return;
        };
        let tied = lead.groups().map(|pieces| {
            let pieces = pieces.iter().filter_map(|piece| {
                let source = self.clip_in(sequence, piece.clip)?;
                Some((source.only(piece.knob), piece.knob))
            });
            let mut pieces: Vec<_> = pieces.collect();
            pieces.sort_by_key(|(clip, _)| clip.start().ticks());
            TiedKnob {
                start: clip.start(),
                pieces,
                course: OnceLock::new(),
            }
        });
        let tied: Vec<TiedKnob> = tied.collect();
        let known = lead.tied().iter().map(|known| &**known);
        if known.eq(&tied) {
            return;
        }
        let clip = self.clip_in_mut(sequence, reader.clip);
        if let Some(lead) = clip.and_then(|clip| clip.lead_mut(reader.knob)) {
            lead.tie(tied);
        }
    }

    /// Связь, с которой удобно начать: ручка ведёт ручку. Ход ведущей берётся с её ключей, а у этой —
    /// весь её обычный ход.
    pub fn usual_lead(&self, source: KnobAddress, reader: KnobAddress) -> Option<Lead> {
        let (leading, led) = self.clip(source.clip).zip(self.clip(reader.clip))?;
        let pieces = LeadSource::Knob {
            pieces: vec![source],
            delay: TimeShift::default(),
        };
        let value = led.parameter_at(reader.knob, led.start())?;
        if source.knob == KeyframeParameter::Position {
            // Клип едет рядом, а не прыгает на чужое место.
            return Some(Lead::new(
                pieces,
                LeadWay::OnTop,
                LeadScale::Place { share: 100.0 },
            ));
        }
        if value.number().is_none() {
            return Some(Lead::new(pieces, LeadWay::Instead, LeadScale::Copy));
        }
        let from = number_course(leading, source.knob)?;
        let is_same = leading.parameter_unit(source.knob) == led.parameter_unit(reader.knob)
            && source.knob.is_same_knob(reader.knob);
        let to = if is_same {
            from
        } else {
            // Пока ведущая в начале своего хода, всё выглядит как раньше.
            let own = value.number()?;
            let far = farther_end(led, reader.knob, own)?;
            [own, own + (far - own) * USUAL_REACH]
        };
        Some(Lead::new(
            pieces,
            LeadWay::Instead,
            LeadScale::Numbers { from, to },
        ))
    }
}

fn nodes_of(clip: &Clip, parameter: KeyframeParameter) -> Vec<Node> {
    let nodes = nodes(clip, parameter).into_iter();
    nodes.map(|node| (clip.id(), node)).collect()
}

/// Откуда и докуда ходит числовая ручка за время клипа. Стоячая — по ползунку: её ещё не двигали.
fn number_course(clip: &Clip, parameter: KeyframeParameter) -> Option<[f32; 2]> {
    let value_at = |at: Time| clip.parameter_at(parameter, at)?.number();
    let first = value_at(clip.start())?;
    if !clip.moves(parameter) {
        return Some([first, farther_end(clip, parameter, first)?]);
    }
    let (start, length) = (clip.start().ticks(), clip.duration().ticks());
    let looks = (0..=COURSE_LOOKS).map(|step| start + length / COURSE_LOOKS * step);
    let keys = clip.keyframe_track(parameter).map(|track| track.keys());
    let keys = keys.into_iter().flatten().map(|key| start + key.at.ticks());
    let values = looks.chain(keys).map(Time::from_ticks).filter_map(value_at);
    let (least, most) = values.fold((first, first), |(least, most), value| {
        (least.min(value), most.max(value))
    });
    if least >= most {
        return Some([first, farther_end(clip, parameter, first)?]);
    }
    // Ход начинается там, где ведущая стоит в начале клипа.
    Some(if most - first < first - least {
        [most, least]
    } else {
        [least, most]
    })
}

/// Тот край ползунка, до которого от `value` дальше.
fn farther_end(clip: &Clip, parameter: KeyframeParameter, value: f32) -> Option<f32> {
    let KnobKind::Number(number) = clip.knob_of(parameter)?.kind() else {
        return None;
    };
    let slider = number.slider();
    let is_high = value - slider.least > slider.most - value;
    Some(if is_high { slider.least } else { slider.most })
}

fn is_same_kind(one: &KnobValue, another: &KnobValue) -> bool {
    std::mem::discriminant(one) == std::mem::discriminant(another)
}

impl KeyframeParameter {
    /// Та же это ручка у другого клипа. Номера эффектов и масок у клипов разные всегда.
    fn is_same_knob(self, other: Self) -> bool {
        match (self, other) {
            (Self::Effect { key: one, .. }, Self::Effect { key: another, .. }) => one == another,
            (
                Self::Mask { parameter: one, .. },
                Self::Mask {
                    parameter: another, ..
                },
            ) => one == another,
            (one, another) => one == another,
        }
    }
}

/// Все ручки, которые могут вести, в порядке показа.
impl Clip {
    pub fn leading_knobs(&self) -> Vec<KeyframeParameter> {
        let place = [KeyframeParameter::Position].into_iter();
        let style = StyleParameter::ALL
            .map(KeyframeParameter::Style)
            .into_iter();
        let is_text = self.text_presentation().is_some();
        let text = TextParameter::ALL.map(KeyframeParameter::Text).into_iter();
        let text = text.filter(|_| is_text);
        let effects = self.effects.instances().iter().flat_map(|instance| {
            let effect = instance.id();
            let knobs = instance.kind().knobs().iter();
            knobs.map(move |knob| KeyframeParameter::Effect {
                effect,
                key: knob.id(),
            })
        });
        let masks = self.all_masks().flat_map(|(_, mask)| {
            let id = mask.id();
            let own: Vec<MaskParameter> = mask.parameters().collect();
            own.into_iter()
                .map(move |parameter| KeyframeParameter::Mask {
                    mask: id,
                    parameter,
                })
        });
        let shape = self.shape().into_iter();
        let shape = shape.flat_map(|shape| shape.kind().knobs());
        let shape = shape.map(|knob| KeyframeParameter::Shape(knob.id()));
        let all = place.chain(style).chain(text).chain(shape);
        let copies = self.copies().into_iter();
        let copies = copies.flat_map(Copies::knob_ids);
        let copies = copies.map(KeyframeParameter::Copies);
        let simulation = self.simulation().into_iter();
        let simulation = simulation.flat_map(Simulation::knob_ids);
        let simulation = simulation.map(KeyframeParameter::Simulation);
        let all = all.chain(simulation);
        let physics = self.physics().into_iter();
        let physics = physics.flat_map(|_| PhysicsKnob::all());
        let physics = physics.map(|knob| KeyframeParameter::Physics(knob.id()));
        let all = all.chain(physics);
        let instrument = self.performance().and_then(Performance::found);
        let instrument = instrument.into_iter().flat_map(|own| own.knobs());
        let instrument = instrument.map(|knob| KeyframeParameter::Instrument(knob.id()));
        let all = all.chain(instrument);
        let all = all.chain(effects).chain(masks).chain(copies);
        all.filter(|knob| self.takes_lead(*knob)).collect()
    }
}

#[cfg(test)]
#[path = "leads_tests.rs"]
mod tests;
