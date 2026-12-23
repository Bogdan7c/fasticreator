//! Чьи ручки показывает панель: эффекта на клипе или перехода на склейке.
//!
//! Строкам ручек, меню и наборам настроек всё равно, где стоит эффект; разницу знает только этот
//! модуль. У перехода нет ключей: как он идёт, решает его ручка `pace`.
use super::selection_view::{InspectorSelection, pack_commands};
use crate::{
    editor::{
        EditorCommand,
        style_edit::{command_for_knob, commands_for_effect_reset, commands_for_knobs},
    },
    model::{
        creative::{EffectInstance, EffectKind, Transition},
        project::Clip,
    },
    state::effect_note::EffectSubject,
};
use effect_catalog::{Effect, Id, Knob, KnobValue, KnobValues};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) enum KnobOwner<'a> {
    Clip {
        selection: &'a InspectorSelection<'a>,
        clip: &'a Clip,
        instance: &'a EffectInstance,
    },
    Cut(&'a Transition),
}

impl<'a> KnobOwner<'a> {
    pub(super) const fn kind(self) -> &'a EffectKind {
        match self {
            Self::Clip { instance, .. } => instance.kind(),
            Self::Cut(transition) => transition.kind(),
        }
    }

    pub(super) const fn subject(self) -> EffectSubject {
        match self {
            Self::Clip { instance, .. } => EffectSubject::Placed(instance.id()),
            Self::Cut(transition) => EffectSubject::Joining(transition.id()),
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
        }
    }

    fn change(transition: &Transition, kind: EffectKind) -> Option<EditorCommand> {
        (kind != *transition.kind()).then(|| EditorCommand::SetTransitionKind {
            transition: transition.id(),
            kind,
        })
    }
}
