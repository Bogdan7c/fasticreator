//! Правка числовых ручек титра, часть которых может быть анимирована.
//!
//! Правило общее со всеми ручками клипа: см. [`super::style_edit`].
use super::{EditorCommand, style_edit::EditMoment};
use crate::model::{
    keyframe::KeyframeParameter,
    project::Clip,
    text::{TextEdit, TextParameter},
};

/// Команды, после которых ручки титра на курсоре равны `wanted`.
pub fn commands_for_text(
    clip: &Clip,
    moment: EditMoment,
    wanted: &[(TextParameter, f32)],
) -> Vec<EditorCommand> {
    let Some(title) = clip.text_presentation() else {
        return Vec::new();
    };
    let shown = title.style_at(clip.local_time(moment.at()));
    let changed = wanted
        .iter()
        .copied()
        .filter(|(parameter, value)| parameter.read(&shown) != *value)
        .filter_map(|(parameter, value)| {
            let led = KeyframeParameter::Text(parameter);
            let own = clip.own_for_shown(led, value.into(), moment.at())?;
            Some((parameter, own.number()?))
        });
    let (keyed, constant): (Vec<_>, Vec<_>) =
        changed.partition(|(parameter, _)| title.keyframes().track(*parameter).is_some());
    let mut commands = Vec::new();
    if !constant.is_empty() {
        commands.push(EditorCommand::EditClipText {
            clip: clip.id(),
            edit: TextEdit::Values(constant),
        });
    }
    commands.extend(keyed.into_iter().map(|(parameter, value)| {
        let parameter = KeyframeParameter::Text(parameter);
        EditorCommand::SetClipKeyframe {
            clip: clip.id(),
            parameter,
            at: moment.key_time(clip, parameter),
            value: value.into(),
        }
    }));
    commands
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        project::{ClipSpec, Project, TrackKind},
        time::{Time, TimeRange},
    };

    #[test]
    fn an_animated_knob_gets_a_key_and_the_rest_stay_constant() {
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Text, "T1");
        let end = Time::try_from_secs_f64(4.0).unwrap();
        let range = TimeRange::new(Time::ZERO, end).unwrap();
        let id = project
            .add_clip(track, ClipSpec::text("title", "Раз", range))
            .unwrap();
        let size = KeyframeParameter::Text(TextParameter::Size);
        project
            .set_clip_keyframe(id, size, Time::ZERO, 50.0)
            .unwrap();
        let clip = project.clip(id).unwrap();
        let moment = EditMoment::new(&project, clip.start());
        let wanted = [
            (TextParameter::Size, 90.0),
            (TextParameter::Blur, 5.0),
            // Уже такое: команды не будет.
            (TextParameter::LetterSpacing, 0.0),
        ];
        assert_eq!(
            commands_for_text(clip, moment, &wanted),
            [
                EditorCommand::EditClipText {
                    clip: id,
                    edit: TextEdit::Values(vec![(TextParameter::Blur, 5.0)]),
                },
                EditorCommand::SetClipKeyframe {
                    clip: id,
                    parameter: size,
                    at: Time::ZERO,
                    value: 90.0.into(),
                },
            ]
        );
    }
}
