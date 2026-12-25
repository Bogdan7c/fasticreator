//! Чьи ручки показывает панель: эффекта на клипе, перехода на склейке или на краю клипа.
//!
//! Строкам ручек, меню и наборам настроек всё равно, где стоит эффект; разницу знает только этот
//! модуль. У перехода нет ключей: как он идёт, решает его ручка `pace`. Предложенного эффекта на
//! клипе ещё нет: он появится от первой же правки.
use super::applies_to::EditedClips;
use super::selection_view::{InspectorSelection, pack_commands};
use crate::{
    editor::{
        EditorCommand,
        style_edit::{command_for_knob, commands_for_effect_reset, commands_for_knobs},
    },
    model::{
        creative::{EffectInstance, EffectKind, EffectPlacement, Transition},
        ids::ClipId,
        keyframe::KeyframeParameter,
        motion::{Motion, MotionKind},
        project::{Clip, MotionEdit},
    },
    state::effect_note::EffectSubject,
};
use effect_catalog::{Effect, KnobValues};
use property::{Id, Knob, KnobValue};
use std::sync::Arc;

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
}

impl<'a> KnobOwner<'a> {
    pub(super) const fn kind(self) -> &'a EffectKind {
        match self {
            Self::Clip { instance, .. } => instance.kind(),
            Self::Cut(transition) => transition.kind(),
            Self::Edge { effect, .. } => effect,
            Self::Offered { kind, .. } => kind,
        }
    }

    /// О каком эффекте просить. `None` — его ещё нет, и просить не о чем.
    pub(super) const fn subject(self) -> Option<EffectSubject> {
        match self {
            Self::Clip { instance, .. } => Some(EffectSubject::Placed(instance.id())),
            Self::Cut(transition) => Some(EffectSubject::Joining(transition.id())),
            Self::Edge { motion, .. } => Some(EffectSubject::OnEdge(motion.id())),
            Self::Offered { .. } => None,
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
        }
    }

    /// Ручка, у которой бывают ключи и ведущая. `None` — здесь их не бывает.
    pub(super) const fn keyed(self, key: Id) -> Option<KeyframeParameter> {
        match self {
            Self::Clip { instance, .. } => Some(KeyframeParameter::Effect {
                effect: instance.id(),
                key,
            }),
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
        }
    }

    /// Все ручки такими, какими их видно на курсоре: заводские значения в новой версии эффекта
    /// могут стать другими, а набор должен выглядеть как прежде.
    pub(super) fn shown_values(self) -> KnobValues {
        let knobs = self.kind().knobs().iter();
        knobs
            .filter_map(|knob| Some((knob.id(), self.value(knob.id())?)))
            .collect()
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
            // Предложенный эффект и так стоит как с завода.
            Self::Offered { .. } => None,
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
            Self::Offered { .. } => None,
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
