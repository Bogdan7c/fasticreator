//! Правка рукой на картинке того, что едет за предметом.
//!
//! Рука двигает то, что видно на экране, а хранит клип свои ручки: движение предмета прибавляется
//! к ним. Здесь желаемый вид на экране переводится обратно в ручки.
use super::{
    EditorCommand,
    mask_edit::{MaskChange, commands_for_mask},
    style_edit::{EditMoment, commands_for_look},
};
use crate::model::{
    clip_style::ClipStyle,
    ids::MaskId,
    mask::MaskParameter,
    project::{Clip, ClipSights},
};

/// Команды, после которых клип на экране выглядит как `wanted`. Его получают правкой
/// [`Clip::shown_style_at`].
pub fn commands_for_shown_look(
    clip: &Clip,
    sights: &ClipSights,
    moment: EditMoment,
    wanted: &ClipStyle,
) -> Vec<EditorCommand> {
    if clip.stands_by_knobs(moment.at(), sights) {
        return commands_for_look(clip, moment, wanted);
    }
    let own = clip.evaluated_style_at(moment.at());
    let before = clip.shown_style_at(moment.at(), sights);
    let moved = clip.knobs_for_shown(wanted, moment.at(), sights);
    // Счёт туда и обратно теряет последние знаки. Ручка, которой не касались, должна остаться
    // точно прежней: иначе неподвижная рука писала бы в историю правки.
    let mut knobs = own.clone();
    knobs.set_crop(wanted.crop());
    if (wanted.pos_x, wanted.pos_y) != (before.pos_x, before.pos_y) {
        (knobs.pos_x, knobs.pos_y) = (moved.pos_x, moved.pos_y);
    }
    if (wanted.scale, wanted.scale_y) != (before.scale, before.scale_y) {
        (knobs.scale, knobs.scale_y) = (moved.scale, moved.scale_y);
    }
    if wanted.rotation != before.rotation {
        knobs.rotation = moved.rotation;
    }
    commands_for_look(clip, moment, &knobs)
}

/// Команды, после которых маска на экране выглядит как просит `change`. Его считают от
/// [`Clip::shown_mask_at`].
pub fn commands_for_shown_mask(
    clip: &Clip,
    sights: &ClipSights,
    id: MaskId,
    moment: EditMoment,
    change: MaskChange,
) -> Vec<EditorCommand> {
    use MaskParameter::{PositionX, PositionY};
    let carry = clip
        .mask(id)
        .and_then(|mask| Some((mask, clip.mask_carry_at(mask, moment.at(), sights)?)));
    let Some((mask, carry)) = carry else {
        return commands_for_mask(clip, id, moment, &change);
    };
    let before = clip.shown_mask_at(mask, moment.at(), sights).values;
    let changed = change.values.iter().copied();
    let changed: Vec<_> = changed
        .filter(|(parameter, value)| before.get(*parameter) != *value)
        .collect();
    let wanted = changed.iter().fold(before, |values, (parameter, value)| {
        values.with(*parameter, *value)
    });
    let knobs = carry.knobs_for_mask(&wanted);
    let is_place = |parameter| matches!(parameter, PositionX | PositionY);
    let mut parameters: Vec<_> = changed
        .into_iter()
        .map(|(parameter, _)| parameter)
        .collect();
    if parameters.iter().copied().any(is_place) {
        // Предмет мог повернуться: сдвиг вбок на экране меняет обе ручки места.
        parameters.retain(|parameter| !is_place(*parameter));
        parameters.extend([PositionX, PositionY]);
    }
    let change = MaskChange {
        values: parameters
            .into_iter()
            .map(|parameter| (parameter, knobs.get(parameter)))
            .collect(),
        contour: change.contour,
    };
    commands_for_mask(clip, id, moment, &change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Basis;
    use crate::model::knowledge::Knowledge;
    use crate::{
        editor::apply_to,
        model::{
            mask::{MaskOwner, MaskShape, MaskTemplate},
            project::{Follower, MaskEdit, Place},
            tracking::scene::{Scene, seconds},
        },
    };

    fn follow_everything(scene: &mut Scene) {
        scene.follow_from(0.0, |follow| (follow.size, follow.rotation) = (true, true));
    }

    #[test]
    fn a_followed_title_goes_exactly_where_the_hand_puts_it() {
        let mut scene = Scene::new();
        follow_everything(&mut scene);
        let moment = EditMoment::new(&scene.project, seconds(7.0));
        let sights = scene.project.sights_of(scene.title, &Knowledge::default());
        let title = scene.project.clip(scene.title).unwrap();
        let mut wanted = title.shown_style_at(moment.at(), &sights);
        assert_eq!(commands_for_shown_look(title, &sights, moment, &wanted), []);
        wanted.pos_x += 40.0;
        wanted.rotation += 5.0;
        let commands = commands_for_shown_look(title, &sights, moment, &wanted);
        for command in commands {
            apply_to(
                &mut scene.project,
                Place::MAIN,
                command,
                Basis::AsShown(&Knowledge::default()),
            )
            .unwrap();
        }
        let shown = scene.title_at(7.0);
        let miss = (shown.pos_x - wanted.pos_x).hypot(shown.pos_y - wanted.pos_y);
        assert!(miss < 1e-2 && (shown.rotation - wanted.rotation).abs() < 1e-3);
        assert_eq!(shown.opacity, 100.0, "видимость предмета ручкой не стала");
    }

    #[test]
    fn a_followed_mask_goes_exactly_where_the_hand_puts_it() {
        let mut scene = Scene::new();
        let template = MaskTemplate::centered(MaskShape::Ellipse, (100.0, 100.0));
        let owner = MaskOwner::Clip;
        let project = &mut scene.project;
        let clip = scene.clip;
        project
            .edit_clip_mask(
                clip,
                MaskEdit::Add { owner, template },
                &Knowledge::default(),
            )
            .unwrap();
        let mask = project.clip(clip).unwrap().masks().masks()[0].id();
        let start = seconds(0.0);
        let follower = Follower::Mask { clip, mask };
        let follow = project.follow_from_here(follower, scene.object, start, &Knowledge::default());
        let follow = MaskEdit::Follow {
            mask,
            follow,
            seen_at: start,
        };
        project
            .edit_clip_mask(clip, follow, &Knowledge::default())
            .unwrap();
        let moment = EditMoment::new(project, seconds(8.0));
        let sights = project.sights_of(clip, &Knowledge::default());
        let shown = |project: &crate::model::project::Project| {
            let clip = project.clip(clip).unwrap();
            let mask = clip.mask(mask).unwrap();
            clip.shown_mask_at(mask, moment.at(), &sights).values
        };
        let x = shown(project).get(MaskParameter::PositionX);
        let y = shown(project).get(MaskParameter::PositionY);
        let change = MaskChange {
            values: vec![
                (MaskParameter::PositionX, x + 25.0),
                (MaskParameter::PositionY, y),
            ],
            contour: None,
        };
        let commands =
            commands_for_shown_mask(project.clip(clip).unwrap(), &sights, mask, moment, change);
        for command in commands {
            apply_to(
                project,
                Place::MAIN,
                command,
                Basis::AsShown(&Knowledge::default()),
            )
            .unwrap();
        }
        let after = shown(project);
        assert!((after.get(MaskParameter::PositionX) - x - 25.0).abs() < 1e-2);
        assert!((after.get(MaskParameter::PositionY) - y).abs() < 1e-2);
    }
}
