//! Чьи ручки показывает панель: эффекта на клипе, перехода на склейке или на краю клипа, фигуры.
//!
//! Строкам ручек, меню и наборам настроек всё равно, где стоит эффект; разницу знает только этот
//! модуль. У перехода нет ключей: как он идёт, решает его ручка `pace`. Предложенного эффекта на
//! клипе ещё нет: он появится от первой же правки.
use super::applies_to::EditedClips;
use super::own_look;
use super::selection_view::{InspectorSelection, pack_commands};
use crate::{
    editor::{
        EditorCommand,
        copies_edit::command_for_copies,
        instrument_edit::command_for_instrument,
        particles_edit::command_for_particles,
        physics_edit::command_for_physics,
        pin_edit::command_for_pin,
        shape_edit::{command_for_outside, command_for_paint, commands_for_shape_knobs},
        style_edit::{command_for_knob, commands_for_effect_reset, commands_for_knobs},
    },
    model::{
        copies::{Copies, CopiesKnob},
        creative::{EffectInstance, EffectKind, EffectPlacement, Transition},
        ids::ClipId,
        instrument::Instrument,
        keyframe::KeyframeParameter,
        motion::{Motion, MotionKind},
        physics::{Physics, PhysicsKnob},
        project::{Clip, MotionEdit, OutsideEdit},
        shape::Shape,
        simulation::{MeetingKind, ParticleKnob, Simulation, frame_ratio},
        time::Time,
    },
    state::effect_note::EffectSubject,
};
use effect_catalog::{Effect, KnobValues};
use property::{Id, Knob, KnobKind, KnobValue};
use std::sync::Arc;

/// Между выбором расстановки и остальными ручками копий стоит строка с чужой фигурой.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CopiesPart {
    Arrange,
    Rest,
}

/// Между ручками на виду и свёрнутыми группами стоят строки с чужими клипами.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ParticlesPart {
    First,
    Rest,
    /// Встреча с предметами: у неё свой раздел.
    Meeting,
}

impl ParticlesPart {
    /// Группы, которые стоят в разделе встречи; у первой заголовок — сам раздел.
    const MEETING: [&str; 2] = ["Meets the footage", "Landing"];

    fn of(knob: &Knob) -> Self {
        match knob.group() {
            None => Self::First,
            Some(group) if Self::MEETING.contains(&group) => Self::Meeting,
            Some(_) => Self::Rest,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum KnobOwner<'a> {
    Clip {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        instance: &'a EffectInstance,
    },
    Cut(&'a Transition),
    /// Переход из каталога, с которым клип приходит или уходит.
    Edge {
        clip: ClipId,
        motion: &'a Motion,
        effect: &'a EffectKind,
    },
    Offered {
        clips: &'a EditedClips<'a>,
        kind: &'a EffectKind,
    },
    /// Фигуры выделения: видны ручки первой, а правка достаётся всем, у кого такая ручка есть.
    Shape {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        shape: &'a Shape,
    },
    /// Цвета графики снаружи. Ручки собраны из её содержимого.
    Paint {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        knobs: &'a [Knob],
    },
    /// Вынесенные ручки одной копии графики.
    Outside {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        knobs: &'a [Knob],
    },
    /// Булавки клипа: ручки одной из них или общие для всех.
    Pins {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        knobs: &'a [Knob],
    },
    /// Копии клипа.
    Copies {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        copies: &'a Copies,
        part: CopiesPart,
    },
    /// Ручки одной зоны копий под её собственными именами.
    Zone {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        knobs: &'a [Knob],
    },
    /// Частицы клипа.
    Particles {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        simulation: &'a Simulation,
        part: ParticlesPart,
    },
    /// Ручки одной силы под её собственными именами.
    Force {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        knobs: &'a [Knob],
    },
    /// Инструмент клипа.
    Instrument {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        instrument: &'a Instrument,
    },
    /// Физика выделенных клипов: видны ручки первого, а правка достаётся всем, кто в ней участвует.
    Physics {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        physics: &'a Physics,
        part: PhysicsPart,
    },
}

/// Какие ручки физики показать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PhysicsPart {
    Body,
    /// Звук удара.
    Hits,
}

impl<'a> KnobOwner<'a> {
    /// Эффект, чьи это ручки. `None` — ручки не эффекта, а фигуры.
    pub(super) const fn effect(self) -> Option<&'a EffectKind> {
        match self {
            Self::Clip { instance, .. } => Some(instance.kind()),
            Self::Cut(transition) => Some(transition.kind()),
            Self::Edge { effect, .. } => Some(effect),
            Self::Offered { kind, .. } => Some(kind),
            Self::Shape { .. }
            | Self::Paint { .. }
            | Self::Outside { .. }
            | Self::Pins { .. }
            | Self::Copies { .. }
            | Self::Zone { .. }
            | Self::Particles { .. }
            | Self::Force { .. }
            | Self::Instrument { .. }
            | Self::Physics { .. } => None,
        }
    }

    /// Все ручки владельца, видны они сейчас или нет.
    pub(super) fn knobs(self) -> &'a [Knob] {
        match self {
            Self::Shape { shape, .. } => shape.kind().knobs(),
            Self::Copies { .. } => CopiesKnob::all(),
            Self::Particles { .. } => ParticleKnob::all(),
            Self::Physics { .. } => PhysicsKnob::all(),
            Self::Instrument { instrument, .. } => instrument.knobs(),
            Self::Paint { knobs, .. }
            | Self::Outside { knobs, .. }
            | Self::Pins { knobs, .. }
            | Self::Zone { knobs, .. }
            | Self::Force { knobs, .. } => knobs,
            _ => self.effect().map_or(&[], EffectKind::knobs),
        }
    }

    /// Имя того, чьи это ручки: по нему помнят открытую вкладку.
    pub(super) fn name(self) -> Option<&'static str> {
        match self {
            Self::Shape { shape, .. } => Some(shape.kind().key()),
            Self::Paint { .. } => Some("graphic-colors"),
            Self::Outside { .. } => Some("graphic-controls"),
            Self::Pins { .. } => Some("pins"),
            Self::Copies { .. } => Some("copies"),
            Self::Zone { .. } => Some("copies-zone"),
            Self::Particles { .. } => Some("particles"),
            Self::Force { .. } => Some("particles-force"),
            Self::Physics { .. } => Some("physics"),
            Self::Instrument { instrument, .. } => instrument.node().map(|node| node.id().as_str()),
            _ => {
                let settings = self.effect()?.settings()?;
                Some(settings.effect().id().as_str())
            }
        }
    }

    /// Выделение, на курсоре которого стоят ручки с ключами. `None` — ключей здесь не бывает.
    pub(super) const fn keyed_selection(self) -> Option<&'a InspectorSelection<'a>> {
        match self {
            Self::Clip { selection, .. }
            | Self::Shape { selection, .. }
            | Self::Paint { selection, .. }
            | Self::Outside { selection, .. }
            | Self::Pins { selection, .. }
            | Self::Copies { selection, .. }
            | Self::Zone { selection, .. }
            | Self::Particles { selection, .. }
            | Self::Force { selection, .. }
            | Self::Instrument { selection, .. }
            | Self::Physics { selection, .. } => Some(selection),
            Self::Cut(_) | Self::Edge { .. } | Self::Offered { .. } => None,
        }
    }

    /// О каком эффекте просить. `None` — его ещё нет, и просить не о чем.
    pub(super) const fn subject(self) -> Option<EffectSubject> {
        match self {
            Self::Clip { instance, .. } => Some(EffectSubject::Placed(instance.id())),
            Self::Cut(transition) => Some(EffectSubject::Joining(transition.id())),
            Self::Edge { motion, .. } => Some(EffectSubject::OnEdge(motion.id())),
            Self::Offered { .. }
            | Self::Shape { .. }
            | Self::Paint { .. }
            | Self::Outside { .. }
            | Self::Pins { .. }
            | Self::Copies { .. }
            | Self::Zone { .. }
            | Self::Particles { .. }
            | Self::Force { .. }
            | Self::Instrument { .. }
            | Self::Physics { .. } => None,
        }
    }

    /// Ручки, которые сейчас на что-то влияют.
    pub(super) fn shown_knobs(self) -> Vec<&'a Knob> {
        match self {
            Self::Clip {
                selection,
                clip,
                instance,
            } => instance.shown_knobs(clip.local_time(selection.playhead())),
            Self::Cut(transition) => transition.kind().shown_knobs(),
            Self::Edge { effect, .. } => effect.shown_knobs(),
            Self::Offered { kind, .. } => kind.shown_knobs(),
            Self::Shape {
                selection,
                clip,
                shape,
            } => shape.shown_knobs(clip.local_time(selection.playhead())),
            Self::Paint { knobs, .. }
            | Self::Outside { knobs, .. }
            | Self::Pins { knobs, .. }
            | Self::Zone { knobs, .. }
            | Self::Force { knobs, .. } => knobs.iter().collect(),
            Self::Instrument { instrument, .. } => instrument.knobs().iter().collect(),
            Self::Particles {
                selection,
                clip,
                simulation,
                part,
            } => {
                let shown = simulation.shown_knobs(clip.local_time(selection.playhead()));
                // Пока ни на кого не садятся, важно только, где предмет стоит в толще облака.
                let meets = |kind| !simulation.met(kind).is_empty();
                let (lands, hides) = (meets(MeetingKind::LandsOn), meets(MeetingKind::GoesBehind));
                let is_used = |knob: &&Knob| {
                    part != ParticlesPart::Meeting
                        || lands
                        || hides && knob.id() == ParticleKnob::Stands.id()
                };
                shown
                    .into_iter()
                    .filter(|knob| ParticlesPart::of(knob) == part)
                    .filter(is_used)
                    .collect()
            }
            // Чем клип занят и с кем сталкивается, выбирают строками над ручками и под ними.
            Self::Physics {
                selection,
                clip,
                physics,
                part,
            } => {
                let shown = physics.shown_knobs(clip.local_time(selection.playhead()));
                let is_title = clip.text_presentation().is_some();
                let has_row = |knob: &&Knob| match PhysicsKnob::of(knob.id()) {
                    Some(PhysicsKnob::HitVolume | PhysicsKnob::HitLeast) => {
                        part == PhysicsPart::Hits
                    }
                    _ if part == PhysicsPart::Hits => false,
                    Some(
                        PhysicsKnob::Acts
                        | PhysicsKnob::ComesFrom
                        | PhysicsKnob::Meets
                        | PhysicsKnob::StartHeld
                        | PhysicsKnob::FinishHeld,
                    ) => false,
                    // Одна верёвка расходиться не может.
                    Some(PhysicsKnob::Spread) => {
                        physics.number_at(PhysicsKnob::Strands, Time::ZERO) > 1.0
                    }
                    Some(PhysicsKnob::Pieces) => is_title,
                    _ => true,
                };
                shown.into_iter().filter(has_row).collect()
            }
            Self::Copies {
                selection,
                clip,
                copies,
                part,
            } => {
                let shown = copies.shown_knobs(clip.local_time(selection.playhead()));
                let is_first = |knob: &&Knob| knob.id() == CopiesKnob::Arrange.id();
                shown
                    .into_iter()
                    .filter(|knob| is_first(knob) == (part == CopiesPart::Arrange))
                    .collect()
            }
        }
    }

    /// Ручка, у которой бывают ключи и ведущая. `None` — здесь их не бывает.
    pub(super) const fn keyed(self, key: Id) -> Option<KeyframeParameter> {
        match self {
            Self::Clip { instance, .. } => Some(KeyframeParameter::Effect {
                effect: instance.id(),
                key,
            }),
            Self::Shape { .. } => Some(KeyframeParameter::Shape(key)),
            Self::Paint { .. } => Some(KeyframeParameter::Paint(key)),
            Self::Outside { .. } => Some(KeyframeParameter::Outside(key)),
            Self::Pins { .. } => Some(KeyframeParameter::Pin(key)),
            Self::Copies { .. } | Self::Zone { .. } => Some(KeyframeParameter::Copies(key)),
            Self::Physics { .. } => Some(KeyframeParameter::Physics(key)),
            Self::Instrument { .. } => Some(KeyframeParameter::Instrument(key)),
            Self::Particles { .. } | Self::Force { .. } => Some(KeyframeParameter::Simulation(key)),
            Self::Cut(_) | Self::Edge { .. } | Self::Offered { .. } => None,
        }
    }

    /// Значение ручки на курсоре.
    pub(super) fn value(self, key: Id) -> Option<KnobValue> {
        match self {
            Self::Clip {
                selection,
                clip,
                instance,
            } => instance.value_at(key, clip.local_time(selection.playhead())),
            Self::Cut(transition) => transition.kind().settings()?.value(key).cloned(),
            Self::Edge { effect, .. } => effect.settings()?.value(key).cloned(),
            Self::Offered { kind, .. } => kind.settings()?.value(key).cloned(),
            Self::Shape {
                selection,
                clip,
                shape,
            } => shape.value_at(key, clip.local_time(selection.playhead())),
            Self::Paint {
                selection, clip, ..
            } => clip.parameter_at(KeyframeParameter::Paint(key), selection.playhead()),
            Self::Outside {
                selection, clip, ..
            } => clip.parameter_at(KeyframeParameter::Outside(key), selection.playhead()),
            Self::Pins {
                selection, clip, ..
            } => clip.parameter_at(KeyframeParameter::Pin(key), selection.playhead()),
            Self::Copies {
                selection, clip, ..
            }
            | Self::Zone {
                selection, clip, ..
            } => clip.parameter_at(KeyframeParameter::Copies(key), selection.playhead()),
            Self::Particles {
                selection, clip, ..
            }
            | Self::Force {
                selection, clip, ..
            } => clip.parameter_at(KeyframeParameter::Simulation(key), selection.playhead()),
            Self::Physics {
                selection, clip, ..
            } => clip.parameter_at(KeyframeParameter::Physics(key), selection.playhead()),
            Self::Instrument {
                selection, clip, ..
            } => clip.parameter_at(KeyframeParameter::Instrument(key), selection.playhead()),
        }
    }

    /// Куда ручку возвращает сброс: к заводскому значению, а у детали из файла — к тому, что в файле.
    pub(super) fn home(self, knob: &Knob) -> KnobValue {
        // У формы нет «правильного» вида: любая — чья-то работа, и возвращать её некуда.
        if let (KnobKind::Form(_), Some(value)) = (knob.kind(), self.value(knob.id())) {
            return value;
        }
        if let Some(base) = self.beneath(knob.id()) {
            return base;
        }
        let particles = match self {
            Self::Particles {
                selection,
                simulation,
                ..
            } => Some((selection, simulation)),
            Self::Force {
                selection, clip, ..
            } => clip.simulation().map(|simulation| (selection, simulation)),
            _ => None,
        };
        if let Some((selection, simulation)) = particles {
            // Снег возвращается к снегу, а не к частицам вообще.
            let frame = selection.document().settings().frame_size();
            return simulation.factory(knob, frame);
        }
        if let Self::Physics {
            selection, physics, ..
        } = self
        {
            let frame = selection.document().settings().frame_size();
            return physics.factory(knob, frame_ratio(frame));
        }
        let origin = match self {
            Self::Shape { shape, .. } => shape.origin(),
            _ => None,
        };
        let own = origin.and_then(|origin| origin.values.get(&knob.id()));
        own.cloned().unwrap_or_else(|| knob.default())
    }

    /// Что стоит на этой ручке в первом виде графики. `None` — открыт он сам, или такой ручки там нет.
    fn beneath(self, id: Id) -> Option<KnobValue> {
        let base = own_look::beneath(self.keyed_selection()?)?;
        match self {
            Self::Shape { .. } => base.shape()?.constant(id).cloned(),
            Self::Clip { instance, .. } => {
                let mut effects = base.effects().instances().iter();
                let same = effects.find(|known| known.id() == instance.id())?;
                same.value_at(id, Time::ZERO)
            }
            Self::Pins { .. } => base.pins()?.constant(id),
            Self::Copies { .. } | Self::Zone { .. } => base.copies()?.constant(id),
            Self::Particles { .. } | Self::Force { .. } => base.simulation()?.constant(id),
            Self::Physics { .. } => base.physics()?.constant(id),
            _ => None,
        }
    }

    /// Стоит ли ручка не там, куда её возвращает сброс.
    pub(super) fn is_changed(self, knob: &Knob) -> bool {
        match self {
            // Ключи и связь — тоже изменение, даже если сейчас видно то же, что внутри.
            Self::Outside { clip, .. } => clip
                .outside()
                .is_some_and(|outside| outside.is_changed(knob.id())),
            _ => self
                .value(knob.id())
                .is_some_and(|value| value != self.home(knob)),
        }
    }

    /// Правка, которая возвращает ручку на место.
    pub(super) fn send_home(self, knob: &Knob) -> Option<EditorCommand> {
        match self {
            Self::Outside { clip, .. } => Some(EditorCommand::EditOutside {
                clip: clip.id(),
                edit: OutsideEdit::Reset(knob.id()),
            }),
            _ => self.set(knob.id(), self.home(knob)),
        }
    }

    /// Группы этих ручек сначала свёрнуты: на первом уровне хватает того, что стоит без группы.
    pub(super) const fn folds_groups(self) -> bool {
        matches!(
            self,
            Self::Copies { .. } | Self::Particles { .. } | Self::Physics { .. }
        )
    }

    /// Стоит ли над этой группой уже заголовок раздела.
    pub(super) fn heads_group(self, title: &str) -> bool {
        matches!(self, Self::Particles { .. }) && title == ParticlesPart::MEETING[0]
    }

    /// Принадлежат ли ручки одной копии графики: её отличия от остальных помечают точкой.
    pub(super) const fn belongs_to_copy(self) -> bool {
        matches!(self, Self::Outside { .. } | Self::Paint { .. })
    }

    /// Имена языка, которыми правят эти ручки. У ручки с ключами двигают ключ, а предложенный эффект первая же правка кладёт на клип.
    pub(super) fn leads_to(self) -> &'static [&'static str] {
        match self {
            Self::Clip { .. } => &["effect.set", "key.set"],
            Self::Cut(_) => &["transition.set_kind"],
            Self::Edge { .. } => &["motion.change"],
            // Нескольким клипам сразу она достаётся общей.
            Self::Offered { clips, .. } if !clips.is_single() => {
                &["effect.set", "effect.add_shared"]
            }
            Self::Offered { .. } => &["effect.set", "effect.add"],
            Self::Shape { .. } => &["shape.set", "key.set"],
            Self::Paint { .. } => &["graphic.repaint", "key.set"],
            Self::Outside { .. } => &["outside.set", "key.set"],
            Self::Pins { .. } => &["pin.set", "key.set"],
            // «Вдоль фигуры» сразу берёт ближнюю фигуру.
            Self::Copies {
                part: CopiesPart::Arrange,
                ..
            } => &["copies.set", "copies.set_guide", "key.set"],
            Self::Copies { .. } | Self::Zone { .. } => &["copies.set", "key.set"],
            Self::Particles { .. } | Self::Force { .. } => &["particles.set", "key.set"],
            Self::Instrument { .. } => &["instrument.set", "key.set"],
            Self::Physics { .. } => &["physics.set", "key.set"],
        }
    }

    /// Правка одной ручки. `None` — такой ручки нет.
    pub(super) fn set(self, key: Id, value: KnobValue) -> Option<EditorCommand> {
        match self {
            Self::Clip {
                selection,
                clip,
                instance,
            } => command_for_knob(clip, instance.id(), key, selection.moment(), value),
            Self::Cut(transition) => {
                Self::change(transition, transition.kind().with_value(key, &value)?)
            }
            Self::Edge { effect, .. } => self.change_edge(effect.with_value(key, &value)?),
            Self::Offered { clips, kind } => {
                Self::accept(clips, kind, kind.with_value(key, &value)?)
            }
            Self::Shape { selection, .. } => pack_commands(
                selection
                    .clips()
                    .flat_map(|clip| {
                        let values = [(key, value.clone())];
                        commands_for_shape_knobs(clip, &values, selection.moment())
                    })
                    .collect(),
            ),
            Self::Paint {
                selection, clip, ..
            } => command_for_paint(clip, key, value, selection.moment()),
            Self::Outside {
                selection, clip, ..
            } => command_for_outside(clip, key, value, selection.moment()),
            Self::Pins {
                selection, clip, ..
            } => command_for_pin(clip, key, &value, selection.moment()),
            Self::Copies {
                selection, clip, ..
            }
            | Self::Zone {
                selection, clip, ..
            } => command_for_copies(clip, key, &value, selection.moment()),
            Self::Particles {
                selection, clip, ..
            }
            | Self::Force {
                selection, clip, ..
            } => command_for_particles(clip, key, &value, selection.moment()),
            Self::Instrument {
                selection, clip, ..
            } => command_for_instrument(clip, key, &value, selection.moment()),
            Self::Physics { selection, .. } => {
                let moment = selection.moment();
                let clips = selection.clips();
                pack_commands(
                    clips
                        .filter_map(|clip| command_for_physics(clip, key, &value, moment))
                        .collect(),
                )
            }
        }
    }

    /// Правка, после которой ручки стоят как в наборе. `None` — они уже так стоят.
    pub(super) fn wear(self, values: &KnobValues) -> Option<EditorCommand> {
        match self {
            Self::Clip {
                selection,
                clip,
                instance,
            } => {
                let moment = selection.moment();
                pack_commands(commands_for_knobs(clip, instance.id(), moment, values))
            }
            Self::Cut(transition) => {
                Self::change(transition, transition.kind().with_values(values))
            }
            Self::Edge { effect, .. } => self.change_edge(effect.with_values(values)),
            Self::Offered { clips, kind } => Self::accept(clips, kind, kind.with_values(values)),
            // Наборы настроек есть только у эффектов.
            Self::Shape { .. }
            | Self::Paint { .. }
            | Self::Outside { .. }
            | Self::Pins { .. }
            | Self::Copies { .. }
            | Self::Zone { .. }
            | Self::Particles { .. }
            | Self::Force { .. }
            | Self::Instrument { .. }
            | Self::Physics { .. } => None,
        }
    }

    /// Правка, которая возвращает заводские значения.
    pub(super) fn reset(self) -> Option<EditorCommand> {
        match self {
            Self::Clip { clip, instance, .. } => {
                pack_commands(commands_for_effect_reset(clip, instance.id()))
            }
            Self::Cut(transition) => {
                Self::change(transition, transition.kind().with_factory_values())
            }
            Self::Edge { effect, .. } => self.change_edge(effect.with_factory_values()),
            // Предложенный эффект и так стоит как с завода, а фигуры сбрасывает их раздел.
            Self::Offered { .. }
            | Self::Shape { .. }
            | Self::Paint { .. }
            | Self::Outside { .. }
            | Self::Pins { .. }
            | Self::Copies { .. }
            | Self::Zone { .. }
            | Self::Particles { .. }
            | Self::Force { .. }
            | Self::Instrument { .. }
            | Self::Physics { .. } => None,
        }
    }

    /// Правка, которая меняет код эффекта на `code`.
    pub(super) fn update(self, code: &Arc<Effect>) -> Option<EditorCommand> {
        match self {
            Self::Clip { clip, instance, .. } => Some(EditorCommand::ChangeEffectCode {
                clip: clip.id(),
                effect: instance.id(),
                code: Arc::clone(code),
            }),
            Self::Cut(transition) => Self::change(transition, transition.kind().with_code(code)?),
            Self::Edge { effect, .. } => self.change_edge(effect.with_code(code)?),
            Self::Offered { .. }
            | Self::Shape { .. }
            | Self::Paint { .. }
            | Self::Outside { .. }
            | Self::Pins { .. }
            | Self::Copies { .. }
            | Self::Zone { .. }
            | Self::Particles { .. }
            | Self::Force { .. }
            | Self::Instrument { .. }
            | Self::Physics { .. } => None,
        }
    }

    /// Кладёт предложенный эффект на клип уже с правкой. Он встаёт первым: цвет правят до
    /// таблиц и бликов, пока в картинке есть весь запас яркости.
    fn accept(
        clips: &EditedClips<'_>,
        offered: &EffectKind,
        edited: EffectKind,
    ) -> Option<EditorCommand> {
        (edited != *offered).then(|| clips.add(edited, EffectPlacement::First))
    }

    /// Тот же переход на краю с другими ручками.
    fn change_edge(self, changed: EffectKind) -> Option<EditorCommand> {
        let Self::Edge {
            clip,
            motion,
            effect,
        } = self
        else {
            return None;
        };
        let mut kind = motion.kind().clone();
        if changed == *effect {
            return None;
        }
        if let MotionKind::Join { effect, .. } = &mut kind {
            *effect = changed;
        }
        let motion = motion.id();
        let edit = MotionEdit::Change { motion, kind };
        Some(EditorCommand::EditClipMotion { clip, edit })
    }

    fn change(transition: &Transition, kind: EffectKind) -> Option<EditorCommand> {
        (kind != *transition.kind()).then(|| EditorCommand::SetTransitionKind {
            transition: transition.id(),
            kind,
        })
    }
}
