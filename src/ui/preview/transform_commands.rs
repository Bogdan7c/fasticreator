//! Перевод canvas transform-жеста в постоянные свойства и существующие keyframe-дорожки.
//!
//! Здесь живёт политика границы UI: canvas не создаёт анимацию сам по себе, но если параметр
//! уже анимируется, правка в playhead обновляет его ключ. Так постоянный `ClipStyle` не получает
//! значение, которое evaluator тут же перекроет дорожкой.

use crate::editor::EditorCommand;
use crate::model::clip_style::ClipStyle;
use crate::model::keyframe::KeyframeParameter;
use crate::model::project::Clip;
use crate::model::time::Time;
use crate::state::canvas::CanvasOperation;

/// Собирает команды одного canvas transform-жеста.
///
/// `next` уже посчитан из evaluated snapshot, поэтому выбор между постоянным свойством и
/// keyframe-дорожкой не повторяет математику drag. Вектор можно положить в одну editor gesture:
/// `SetClipStyle` сохраняет только неанимируемые части, а каждая активная дорожка получает
/// точный ключ на clip-local времени текущего playhead.
pub(super) fn commands_for_transform_drag(
    clip: &Clip,
    playhead: Time,
    operation: CanvasOperation,
    next: &ClipStyle,
) -> Vec<EditorCommand> {
    let local = Time::from_ticks(playhead.ticks().saturating_sub(clip.start().ticks()));
    let mut constant = clip.style().clone();
    let mut commands = Vec::new();

    match operation {
        CanvasOperation::Move => {
            set_key_or_constant(
                clip,
                KeyframeParameter::PositionX,
                local,
                next.pos_x,
                &mut constant.pos_x,
                &mut commands,
            );
            set_key_or_constant(
                clip,
                KeyframeParameter::PositionY,
                local,
                next.pos_y,
                &mut constant.pos_y,
                &mut commands,
            );
        }
        CanvasOperation::Scale { .. } => {
            if clip
                .keyframes()
                .track(KeyframeParameter::Scale)
                .is_animated()
            {
                commands.push(EditorCommand::SetClipKeyframe {
                    clip: clip.id(),
                    parameter: KeyframeParameter::Scale,
                    at: local,
                    value: next.scale_x(),
                });
                // Минимальная дорожка масштаба задаёт X (и обе оси в uniform-режиме). В
                // independent-режиме Y пока не имеет отдельной дорожки, поэтому сохраняем
                // только эту постоянную составляющую жеста и не переписываем базовый X.
                if !next.uniform_scale && constant.scale_y() != next.scale_y() {
                    constant.set_scale_axes(constant.scale_x(), next.scale_y());
                }
            } else {
                constant.set_uniform_scale(next.uniform_scale);
                constant.set_scale_axes(next.scale_x(), next.scale_y());
            }
        }
        CanvasOperation::Rotate => {
            set_key_or_constant(
                clip,
                KeyframeParameter::Rotation,
                local,
                next.rotation,
                &mut constant.rotation,
                &mut commands,
            );
        }
        CanvasOperation::Crop { .. } => {
            // Crop не поддерживает keyframes в этой минимальной системе и остаётся style-owner.
            constant.set_crop(next.crop());
        }
    }

    if constant != *clip.style() {
        // Сначала фиксируем только постоянные свойства, затем точечные ключи поверх них.
        commands.insert(
            0,
            EditorCommand::SetClipStyle {
                clip: clip.id(),
                style: constant,
            },
        );
    }
    commands
}

/// Меняет либо активную дорожку, либо ровно одно постоянное поле transform.
fn set_key_or_constant(
    clip: &Clip,
    parameter: KeyframeParameter,
    at: Time,
    value: f32,
    constant: &mut f32,
    commands: &mut Vec<EditorCommand>,
) {
    if clip.keyframes().track(parameter).is_animated() {
        commands.push(EditorCommand::SetClipKeyframe {
            clip: clip.id(),
            parameter,
            at,
            value,
        });
    } else {
        *constant = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::FixtureId;
    use crate::test_support::fixture_project;

    // Canvas drag активной дорожки не затирает постоянную базу тем же вычисленным значением.
    #[test]
    fn animated_position_becomes_a_keyframe_command_without_replacing_base_style() {
        let mut project = fixture_project(FixtureId::Demo);
        let clip_id = project.tracks()[2].clips()[0].id();
        let mut base = project.clip(clip_id).unwrap().style().clone();
        base.pos_x = 17.0;
        project.set_clip_style(clip_id, base).unwrap();
        project
            .set_clip_keyframe(clip_id, KeyframeParameter::PositionX, Time::ZERO, 0.0)
            .unwrap();
        let clip = project.clip(clip_id).unwrap();
        let mut next = clip.evaluated_style_at(clip.start());
        next.pos_x = 120.0;

        assert_eq!(
            commands_for_transform_drag(clip, clip.start(), CanvasOperation::Move, &next),
            vec![EditorCommand::SetClipKeyframe {
                clip: clip_id,
                parameter: KeyframeParameter::PositionX,
                at: Time::ZERO,
                value: 120.0,
            }]
        );
    }
}
