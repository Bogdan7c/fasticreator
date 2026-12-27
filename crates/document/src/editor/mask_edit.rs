//! Правка маски, часть ручек которой может быть анимирована.
//!
//! Правило общее со всеми ручками клипа: см. [`super::style_edit`].
use super::{EditorCommand, style_edit::EditMoment};
use crate::model::{
    ids::MaskId,
    keyframe::KeyframeParameter,
    mask::{Contour, MaskParameter},
    project::{Clip, MaskEdit},
};

/// Какой маска должна стать на курсоре. Не названное остаётся прежним.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MaskChange {
    pub values: Vec<(MaskParameter, f32)>,
    pub contour: Option<Contour>,
}

impl MaskChange {
    pub fn value(parameter: MaskParameter, value: f32) -> Self {
        Self {
            values: vec![(parameter, value)],
            contour: None,
        }
    }
}

/// Команды, после которых маска на курсоре выглядит как просит `change`.
pub fn commands_for_mask(
    clip: &Clip,
    id: MaskId,
    moment: EditMoment,
    change: &MaskChange,
) -> Vec<EditorCommand> {
    let Some(mask) = clip.mask(id) else {
        return Vec::new();
    };
    let shown = mask.look_at(clip.local_time(moment.at()));
    let edit = |edit| EditorCommand::EditClipMask {
        clip: clip.id(),
        edit,
    };
    let is_animated = |parameter| mask.keyframes().track(parameter).is_some();
    let key_time = |parameter| {
        let parameter = KeyframeParameter::Mask {
            mask: id,
            parameter,
        };
        moment.key_time(clip, parameter)
    };
    let wanted = change.values.iter().copied();
    let changed = wanted.filter(|(parameter, value)| shown.values.get(*parameter) != *value);
    let changed = changed.filter_map(|(parameter, value)| {
        let led = KeyframeParameter::Mask {
            mask: id,
            parameter,
        };
        let own = clip.own_for_shown(led, value.into(), moment.at())?;
        Some((parameter, own.number()?))
    });
    let (keyed, constant): (Vec<_>, Vec<_>) =
        changed.partition(|(parameter, _)| is_animated(*parameter));
    let mut commands = Vec::new();
    if !constant.is_empty() {
        commands.push(edit(MaskEdit::Values {
            mask: id,
            values: constant,
        }));
    }
    commands.extend(
        keyed
            .into_iter()
            .map(|(parameter, value)| EditorCommand::SetClipKeyframe {
                clip: clip.id(),
                parameter: KeyframeParameter::Mask {
                    mask: id,
                    parameter,
                },
                at: key_time(parameter),
                value: value.into(),
            }),
    );
    if let Some(contour) = &change.contour
        && *contour != shown.contour
    {
        commands.push(edit(MaskEdit::Shape {
            mask: id,
            key: is_animated(MaskParameter::Path).then(|| key_time(MaskParameter::Path)),
            contour: contour.clone(),
        }));
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::knowledge::Knowledge;
    use crate::{
        model::{
            fixtures::FixtureId,
            ids::ClipId,
            mask::{ContourPoint, MaskOwner, MaskShape, MaskTemplate, MaskVector},
            project::Project,
            time::Time,
        },
        test_support::fixture_project,
    };

    fn contour(size: f32) -> Contour {
        let corner = |x, y| ContourPoint::corner(MaskVector::new(x, y));
        Contour::new(vec![
            corner(-size, 0.0),
            corner(size, 0.0),
            corner(0.0, size),
        ])
        .unwrap()
    }

    fn masked() -> (Project, ClipId, MaskId) {
        let mut project = fixture_project(FixtureId::Demo);
        let clip = project.tracks()[2].clips()[0].id();
        let template = MaskTemplate {
            contour: contour(10.0),
            ..MaskTemplate::centered(MaskShape::Contour, (100.0, 100.0))
        };
        let owner = MaskOwner::Clip;
        project
            .edit_clip_mask(
                clip,
                MaskEdit::Add { owner, template },
                &Knowledge::default(),
            )
            .unwrap();
        let mask = project.clip(clip).unwrap().masks().masks()[0].id();
        (project, clip, mask)
    }

    #[test]
    fn animated_knobs_get_keys_and_the_rest_stay_constant() {
        let (mut project, id, mask) = masked();
        for parameter in [MaskParameter::PositionX, MaskParameter::Path] {
            let parameter = KeyframeParameter::Mask { mask, parameter };
            project
                .set_clip_keyframe(id, parameter, Time::ZERO, 0.0)
                .unwrap();
        }
        let clip = project.clip(id).unwrap();
        let at = Time::try_from_secs_f64(2.0).unwrap();
        let moment = EditMoment::new(&project, at);
        let change = MaskChange {
            values: vec![
                (MaskParameter::PositionX, 5.0),
                (MaskParameter::Feather, 8.0),
            ],
            contour: Some(contour(20.0)),
        };
        let expected = vec![
            EditorCommand::EditClipMask {
                clip: id,
                edit: MaskEdit::Values {
                    mask,
                    values: vec![(MaskParameter::Feather, 8.0)],
                },
            },
            EditorCommand::SetClipKeyframe {
                clip: id,
                parameter: KeyframeParameter::Mask {
                    mask,
                    parameter: MaskParameter::PositionX,
                },
                at,
                value: 5.0.into(),
            },
            EditorCommand::EditClipMask {
                clip: id,
                edit: MaskEdit::Shape {
                    mask,
                    key: Some(at),
                    contour: contour(20.0),
                },
            },
        ];
        assert_eq!(commands_for_mask(clip, mask, moment, &change), expected);
    }

    #[test]
    fn nothing_changed_or_no_mask_means_no_commands() {
        let (mut project, id, mask) = masked();
        let moment = EditMoment::new(&project, Time::ZERO);
        let same = MaskChange {
            values: vec![(MaskParameter::Feather, 0.0)],
            contour: Some(contour(10.0)),
        };
        let clip = project.clip(id).unwrap();
        assert_eq!(commands_for_mask(clip, mask, moment, &same), vec![]);
        project
            .edit_clip_mask(id, MaskEdit::Remove { mask }, &Knowledge::default())
            .unwrap();
        let clip = project.clip(id).unwrap();
        let change = MaskChange::value(MaskParameter::Feather, 5.0);
        assert_eq!(commands_for_mask(clip, mask, moment, &change), vec![]);
    }
}
