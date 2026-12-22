//! Правка вида клипа, у которого часть свойств может быть анимирована.
//!
//! Пока у свойства есть ключевые кадры, постоянное значение ничего не решает: на экране видно
//! анимацию. Поэтому любая правка такого свойства ставит или обновляет ключ на курсоре,
//! остальные свойства меняются как обычно. Правило одно для ползунков, рамки в просмотре и кнопок.

use super::EditorCommand;
use crate::model::clip_style::ClipStyle;
use crate::model::keyframe::KeyframeParameter;
use crate::model::project::Clip;
use crate::model::time::Time;

/// Команды, после которых клип на курсоре выглядит как `wanted`.
///
/// `wanted` получают правкой того, что видно сейчас, — [`Clip::evaluated_style_at`].
pub fn commands_for_look(clip: &Clip, playhead: Time, wanted: &ClipStyle) -> Vec<EditorCommand> {
    let shown = clip.evaluated_style_at(playhead);
    let at = Time::from_ticks(
        playhead
            .ticks()
            .saturating_sub(clip.start().ticks())
            .clamp(0, clip.duration().ticks()),
    );
    let mut constant = wanted.clone();
    let mut keys = Vec::new();
    for parameter in animated(clip) {
        // В постоянном виде анимированное свойство остаётся прежним: к нему вернутся без ключей.
        parameter.write(&mut constant, parameter.read(clip.style()));
        let value = parameter.read(wanted);
        if value != parameter.read(&shown) {
            keys.push(EditorCommand::SetClipKeyframe {
                clip: clip.id(),
                parameter,
                at,
                value,
            });
        }
    }
    let mut commands = Vec::new();
    if constant != *clip.style() {
        commands.push(EditorCommand::SetClipStyle {
            clip: clip.id(),
            style: constant,
        });
    }
    commands.extend(keys);
    commands
}

/// Возвращает свойства к `initial` вместе с их анимацией: ключи `parameters` снимаются.
pub fn commands_for_reset(
    clip: &Clip,
    parameters: &[KeyframeParameter],
    initial: &ClipStyle,
) -> Vec<EditorCommand> {
    let mut commands: Vec<EditorCommand> = animated(clip)
        .filter(|parameter| parameters.contains(parameter))
        .flat_map(|parameter| {
            let keys = clip.keyframes().track(parameter).keys();
            keys.iter()
                .map(move |key| EditorCommand::DeleteClipKeyframe {
                    clip: clip.id(),
                    parameter,
                    at: key.at,
                })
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

fn animated(clip: &Clip) -> impl Iterator<Item = KeyframeParameter> {
    KeyframeParameter::ALL
        .into_iter()
        .filter(|parameter| clip.keyframes().track(*parameter).is_animated())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::FixtureId;
    use crate::model::project::Project;
    use crate::test_support::fixture_project;

    /// Клип с постоянным X = 17 и ключом X = 0 в начале.
    fn animated_clip() -> (Project, crate::model::ids::ClipId) {
        let mut project = fixture_project(FixtureId::Demo);
        let clip = project.tracks()[2].clips()[0].id();
        let mut base = project.clip(clip).unwrap().style().clone();
        base.pos_x = 17.0;
        project.set_clip_style(clip, base).unwrap();
        project
            .set_clip_keyframe(clip, KeyframeParameter::PositionX, Time::ZERO, 0.0)
            .unwrap();
        (project, clip)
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
                parameter: KeyframeParameter::PositionX,
                at: Time::ZERO,
                value: 120.0,
            },
        ];
        assert_eq!(commands_for_look(clip, clip.start(), &wanted), expected);
    }

    #[test]
    fn nothing_changed_means_no_commands() {
        let (project, id) = animated_clip();
        let clip = project.clip(id).unwrap();
        let shown = clip.evaluated_style_at(clip.start());
        assert_eq!(commands_for_look(clip, clip.start(), &shown), Vec::new());
    }

    #[test]
    fn reset_removes_the_animation_too() {
        let (mut project, id) = animated_clip();
        let clip = project.clip(id).unwrap();
        let mut initial = clip.style().clone();
        initial.pos_x = 0.0;
        let commands = commands_for_reset(clip, &[KeyframeParameter::PositionX], &initial);
        assert_eq!(commands.len(), 2);
        for command in commands {
            match command {
                EditorCommand::DeleteClipKeyframe {
                    clip,
                    parameter,
                    at,
                } => drop(project.delete_clip_keyframe(clip, parameter, at).unwrap()),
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
