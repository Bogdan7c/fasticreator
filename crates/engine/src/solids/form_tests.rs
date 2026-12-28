//! Тела, форму которых видно только на картинке: вырезанный кусок, графика, меняющийся силуэт.
use super::tests::*;
use crate::model::{
    ids::{ClipId, MaskId},
    keyframe::KeyframeParameter,
    mask::{MaskOwner, MaskParameter, MaskShape, MaskTemplate, MaskVector},
    physics::{Physics, PhysicsKnob, PhysicsRole},
    project::{LinkPolicy, MaskEdit},
};
use crate::test_support::DirectEdits;

/// Маска-прямоугольник клипа: место середины и стороны в точках кадра.
fn cut(stage: &mut Stage, clip: ClipId, [x, y]: [f32; 2], sides: [f32; 2]) -> MaskId {
    let mut template = MaskTemplate::centered(MaskShape::Rectangle, (1920.0, 1080.0));
    template.values = template
        .values
        .with(MaskParameter::PositionX, x)
        .with(MaskParameter::PositionY, y)
        .with(MaskParameter::Width, sides[0])
        .with(MaskParameter::Height, sides[1]);
    let edit = MaskEdit::Add {
        owner: MaskOwner::Clip,
        template,
    };
    stage.project.edit_clip_mask(clip, edit).unwrap();
    let clip = stage.project.clip(clip).unwrap();
    clip.masks().masks()[0].id()
}

/// От квадрата оставили левую половину: справа от неё ящик пролетает, слева — ложится сверху.
#[test]
fn a_mask_cuts_the_body_too() {
    let mut stage = Stage::new();
    let shelf = stage.square(PhysicsRole::Obstacle, [0.0, 200.0]);
    stage.restyle(shelf, |style| style.set_scale_axes(600.0, 600.0));
    let left = stage.square(PhysicsRole::Solid, [-200.0, -300.0]);
    let right = stage.square(PhysicsRole::Solid, [200.0, -300.0]);
    near(stage.look(left, 5.0).0.y, -150.0, 2.0);
    near(stage.look(right, 5.0).0.y, -150.0, 2.0);
    cut(&mut stage, shelf, [-50.0, 0.0], [100.0, 400.0]);
    near(stage.look(left, 5.0).0.y, -150.0, 5.0);
    near(stage.look(right, 5.0).0.y, 490.0, 2.0);
}

/// Маска едет по стоящему клипу: её край толкает ящик, хотя сам клип не двигается.
#[test]
fn a_moving_mask_pushes() {
    let mut stage = Stage::new();
    let wall = stage.square(PhysicsRole::Obstacle, [0.0, 250.0]);
    stage.restyle(wall, |style| style.set_scale_axes(1000.0, 1000.0));
    let mask = cut(&mut stage, wall, [-50.0, 0.0], [20.0, 400.0]);
    let crate_ = stage.square(PhysicsRole::Solid, [0.0, 490.0]);
    let still = stage.look(crate_, 5.0).0;
    near(still.x, 0.0, 2.0);
    // Клип увеличен вдесятеро: за три секунды край проходит семьсот точек кадра.
    let parameter = KeyframeParameter::Mask {
        mask,
        parameter: MaskParameter::PositionX,
    };
    for (at, x) in [(0.0, -50.0), (3.0, 20.0)] {
        let project = &mut stage.project;
        project
            .set_clip_keyframe(wall, parameter, seconds(at), x)
            .unwrap();
    }
    let edge = 200.0 + 100.0;
    let pushed = stage.look(crate_, 5.0).0;
    assert!(pushed.x > edge + 40.0, "{pushed:?}");
    near(pushed.y, 490.0, 5.0);
}

/// Графика сталкивается тем, что в ней нарисовано, а не рамкой вокруг: между её столбами можно упасть.
#[test]
fn a_graphic_collides_with_what_is_drawn_in_it() {
    let mut stage = Stage::new();
    let pillars = [-300.0, 300.0].map(|x| {
        let clip = stage.square(PhysicsRole::Solid, [x, 400.0]);
        stage.restyle(clip, |style| style.set_scale_axes(200.0, 200.0));
        let project = &mut stage.project;
        project.set_clip_physics(clip, None).unwrap();
        clip
    });
    let folded = stage
        .project
        .fold_into_compound(&pillars, LinkPolicy::PreserveLinks);
    let graphic = folded.unwrap().clips[0];
    let physics = Physics::new(PhysicsRole::Obstacle);
    let project = &mut stage.project;
    project.set_clip_physics(graphic, Some(physics)).unwrap();
    let between = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let above = stage.square(PhysicsRole::Solid, [300.0, -300.0]);
    near(stage.look(between, 5.0).0.y, 490.0, 2.0);
    near(stage.look(above, 5.0).0.y, 250.0, 4.0);
}

/// Упавшая графика едет целиком и ложится нарисованным, а не углом рамки.
#[test]
fn a_graphic_falls_with_its_own_outline() {
    let mut stage = Stage::new();
    let part = stage.square(PhysicsRole::Solid, [500.0, -100.0]);
    stage.project.set_clip_physics(part, None).unwrap();
    let folded = stage
        .project
        .fold_into_compound(&[part], LinkPolicy::PreserveLinks);
    let graphic = folded.unwrap().clips[0];
    let physics = Physics::new(PhysicsRole::Solid);
    let project = &mut stage.project;
    project.set_clip_physics(graphic, Some(physics)).unwrap();
    stage.set(graphic, PhysicsKnob::Bounce, 0.0.into());
    let before = stage.look(graphic, 0.0).0;
    let after = stage.look(graphic, 5.0).0;
    assert_eq!(before.x, after.x.round(), "{after:?}");
    // Квадрат стоял на −100 и лёг на 490.
    near(after.y - before.y, 590.0, 4.0);
    assert!(after.minus(before).length() < 600.0 && before != MaskVector::new(0.0, 590.0));
}
