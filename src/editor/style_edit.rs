//! Правка ручек клипа, часть которых может быть анимирована.
//!
//! Пока у ручки есть ключевые кадры, постоянное значение ничего не решает: на экране видно
//! анимацию. Поэтому любая правка такой ручки ставит или обновляет ключ на курсоре, остальные
//! меняются как обычно. Правило одно для ползунков, рамки в просмотре, кнопок и эффектов.

use super::EditorCommand;
use crate::model::clip_style::ClipStyle;
use crate::model::creative::EffectKind;
use crate::model::ids::EffectId;
use crate::model::keyframe::{KeyframeParameter, StyleParameter, restore_parameters};
use crate::model::project::{Clip, Project};
use crate::model::time::Time;

/// Кадр проекта, на котором правят ручки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditMoment {
    at: Time,
    frame: Time,
}

impl EditMoment {
    pub fn new(project: &Project, at: Time) -> Self {
        Self {
            at,
            frame: project.settings().frame_rate().frame_duration(),
        }
    }

    pub const fn at(self) -> Time {
        self.at
    }

    /// Время ключа для правки в шкале клипа. Ключ, который уже стоит на этом кадре, правится
    /// на своём месте: после смены скорости ключи встают мимо сетки кадров, и рядом с таким
    /// иначе вырос бы второй.
    pub fn key_time(self, clip: &Clip, parameter: KeyframeParameter) -> Time {
        let local = clip.local_time(self.at);
        let distance = |key: Time| (key.ticks() - local.ticks()).unsigned_abs();
        let keys = clip.keyframe_track(parameter).map(|track| track.keys());
        keys.into_iter()
            .flatten()
            .map(|key| key.at)
            .filter(|key| distance(*key) * 2 < self.frame.ticks().unsigned_abs())
            .min_by_key(|key| distance(*key))
            .unwrap_or(local)
    }
}

/// Команды, после которых клип на курсоре выглядит как `wanted`.
///
/// `wanted` получают правкой того, что видно сейчас, — [`Clip::evaluated_style_at`].
pub fn commands_for_look(
    clip: &Clip,
    moment: EditMoment,
    wanted: &ClipStyle,
) -> Vec<EditorCommand> {
    let shown = clip.evaluated_style_at(moment.at);
    let animated: Vec<StyleParameter> = clip.animated_style_parameters().collect();
    // В постоянном виде анимированное свойство остаётся прежним: ключи говорят за него.
    let mut constant = wanted.clone();
    restore_parameters(&mut constant, clip.style(), animated.iter().copied());
    let mut commands = Vec::new();
    if constant != *clip.style() {
        commands.push(EditorCommand::SetClipStyle {
            clip: clip.id(),
            style: constant,
        });
    }
    let changed = animated
        .into_iter()
        .filter(|parameter| parameter.read(wanted) != parameter.read(&shown));
    commands.extend(changed.map(|parameter| EditorCommand::SetClipKeyframe {
        clip: clip.id(),
        parameter: parameter.into(),
        at: moment.key_time(clip, parameter.into()),
        value: parameter.read(wanted),
    }));
    commands
}

/// Команда, после которой ручка эффекта на курсоре равна `value`. `None` — такой ручки нет.
pub fn command_for_knob(
    clip: &Clip,
    effect: EffectId,
    key: &'static str,
    moment: EditMoment,
    value: f32,
) -> Option<EditorCommand> {
    let parameter = KeyframeParameter::Effect { effect, key };
    if clip.keyframe_track(parameter).is_some() {
        return Some(EditorCommand::SetClipKeyframe {
            clip: clip.id(),
            parameter,
            at: moment.key_time(clip, parameter),
            value,
        });
    }
    let EffectKind::BuiltIn(settings) = clip.effects().instance(effect)?.kind() else {
        return None;
    };
    Some(EditorCommand::SetClipEffectKind {
        clip: clip.id(),
        effect,
        kind: EffectKind::BuiltIn(settings.with_value(key, value.round() as i32)),
    })
}

/// Возвращает свойства к `initial` вместе с их анимацией: ключи `parameters` снимаются.
pub fn commands_for_reset(
    clip: &Clip,
    parameters: &[StyleParameter],
    initial: &ClipStyle,
) -> Vec<EditorCommand> {
    // Снимаются и ключи, которые сейчас ни на что не влияют: сброс возвращает всё.
    let mut commands: Vec<EditorCommand> = clip
        .keyframes()
        .iter()
        .filter(|(parameter, _)| parameters.contains(parameter))
        .map(|(parameter, _)| EditorCommand::StopClipAnimation {
            clip: clip.id(),
            parameter: parameter.into(),
            value: parameter.read(initial),
        })
        .collect();
    if initial != clip.style() {
        commands.push(EditorCommand::SetClipStyle {
            clip: clip.id(),
            style: initial.clone(),
        });
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::effects::{BuiltInEffect, EffectSettings};
    use crate::model::fixtures::FixtureId;
    use crate::test_support::fixture_project;

    /// Клип с постоянным X = 17 и ключом X = 0 в начале.
    fn animated_clip() -> (Project, crate::model::ids::ClipId) {
        let mut project = fixture_project(FixtureId::Demo);
        let clip = project.tracks()[2].clips()[0].id();
        let mut base = project.clip(clip).unwrap().style().clone();
        base.pos_x = 17.0;
        project.set_clip_style(clip, base).unwrap();
        project
            .set_clip_keyframe(clip, StyleParameter::PositionX.into(), Time::ZERO, 0.0)
            .unwrap();
        (project, clip)
    }

    fn moment(project: &Project, clip: &Clip) -> EditMoment {
        EditMoment::new(project, clip.start())
    }

    /// Ключ мимо сетки кадров правится на своём месте, а соседний кадр получает новый.
    #[test]
    fn a_key_between_frames_belongs_to_its_nearest_frame() {
        let (mut project, id) = animated_clip();
        let parameter = StyleParameter::PositionX.into();
        let frame = project.settings().frame_rate().frame_duration();
        let ahead = |ticks| Time::from_ticks(ticks);
        let off_grid = ahead(frame.ticks() * 5 + frame.ticks() / 3);
        project
            .set_clip_keyframe(id, parameter, off_grid, 5.0)
            .unwrap();
        let clip = project.clip(id).unwrap();
        let time_on = |frames: i64| {
            let at = ahead(clip.start().ticks() + frame.ticks() * frames);
            EditMoment::new(&project, at).key_time(clip, parameter)
        };
        assert_eq!(time_on(5), off_grid);
        assert_eq!(time_on(6), ahead(frame.ticks() * 6));
    }

    #[test]
    fn an_effect_knob_follows_the_same_rule() {
        let (mut project, id) = animated_clip();
        let settings = EffectSettings::new(BuiltInEffect::GaussianBlur);
        let effect = project
            .add_clip_effect(id, EffectKind::BuiltIn(settings.clone()))
            .unwrap();
        let clip = project.clip(id).unwrap();
        let at = moment(&project, clip);
        let expected = EditorCommand::SetClipEffectKind {
            clip: id,
            effect,
            kind: EffectKind::BuiltIn(settings.with_value("radius", 44)),
        };
        let command = command_for_knob(clip, effect, "radius", at, 44.0);
        assert_eq!(command, Some(expected));
        let parameter = KeyframeParameter::Effect {
            effect,
            key: "radius",
        };
        project
            .set_clip_keyframe(id, parameter, Time::ZERO, 1.0)
            .unwrap();
        let expected = EditorCommand::SetClipKeyframe {
            clip: id,
            parameter,
            at: Time::ZERO,
            value: 44.0,
        };
        let clip = project.clip(id).unwrap();
        let command = command_for_knob(clip, effect, "radius", at, 44.0);
        assert_eq!(command, Some(expected));
    }

    #[test]
    fn an_animated_property_gets_a_key_and_the_rest_stays_constant() {
        let (project, id) = animated_clip();
        let clip = project.clip(id).unwrap();
        let mut wanted = clip.evaluated_style_at(clip.start());
        wanted.pos_x = 120.0;
        wanted.opacity = 40.0;
        let mut constant = clip.style().clone();
        constant.opacity = 40.0;
        let expected = vec![
            EditorCommand::SetClipStyle {
                clip: id,
                style: constant,
            },
            EditorCommand::SetClipKeyframe {
                clip: id,
                parameter: StyleParameter::PositionX.into(),
                at: Time::ZERO,
                value: 120.0,
            },
        ];
        assert_eq!(
            commands_for_look(clip, moment(&project, clip), &wanted),
            expected
        );
    }

    #[test]
    fn nothing_changed_means_no_commands() {
        let (project, id) = animated_clip();
        let clip = project.clip(id).unwrap();
        let shown = clip.evaluated_style_at(clip.start());
        assert_eq!(
            commands_for_look(clip, moment(&project, clip), &shown),
            Vec::new()
        );
    }

    #[test]
    fn reset_removes_the_animation_too() {
        let (mut project, id) = animated_clip();
        let clip = project.clip(id).unwrap();
        let mut initial = clip.style().clone();
        initial.pos_x = 0.0;
        let commands = commands_for_reset(clip, &[StyleParameter::PositionX], &initial);
        assert_eq!(commands.len(), 2);
        for command in commands {
            match command {
                EditorCommand::StopClipAnimation {
                    clip,
                    parameter,
                    value,
                } => {
                    project.stop_clip_animation(clip, parameter, value).unwrap();
                }
                EditorCommand::SetClipStyle { clip, style } => {
                    project.set_clip_style(clip, style).unwrap();
                }
                other => panic!("лишняя команда: {other:?}"),
            }
        }
        let clip = project.clip(id).unwrap();
        assert!(!clip.keyframes().is_animated());
        assert_eq!(clip.style().pos_x, 0.0);
    }
}
