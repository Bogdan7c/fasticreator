//! Графики, содержимое которых падает вместе: общий мир соседей.
use super::{
    matter_tests::seen,
    tests::{Stage, choice, look_of, near, range, seconds},
};
use crate::test_support::DirectEdits;
use crate::{
    engine::plan::{PlaybackPlan, track::PlaybackClip},
    model::{
        ids::ClipId,
        physics::{ForceKind, Physics, PhysicsKnob, PhysicsRole},
        project::{ClipSpec, LinkPolicy, Speed},
    },
};
use media_engine::test_support::Pixels;

/// Клип, где бы он ни лежал: в монтаже или внутри графики.
fn anywhere(plan: &PlaybackPlan, clip: ClipId) -> &PlaybackClip {
    let mut clips = plan.every_montage().flat_map(|montage| montage.clips());
    clips.find(|own| own.id() == clip).unwrap()
}

impl Stage {
    fn fold(&mut self, clips: &[ClipId]) -> ClipId {
        let folded = self
            .project
            .fold_into_compound(clips, LinkPolicy::PreserveLinks)
            .unwrap();
        folded.clips[0]
    }

    fn join(&mut self, graphic: ClipId) {
        let physics = Some(Physics::new(PhysicsRole::Inside));
        self.project.set_clip_physics(graphic, physics).unwrap();
    }

    /// Где в кадре монтажа лежит деталь.
    fn lies(&self, clip: ClipId, at: f64) -> f32 {
        let plan = self.plan();
        look_of(anywhere(&plan, clip), at).0.y
    }
}

/// Светится ли точка кадра, заданная от его середины.
fn is_lit(pixels: &Pixels, at: [f64; 2]) -> bool {
    seen(pixels, at).iter().any(|part| *part > 40)
}

/// Ящик из одной графики падает на полку из другой, только когда обе впустили друг друга.
#[test]
fn what_is_inside_two_graphics_collides_when_they_join() {
    let mut stage = Stage::new();
    let block = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let shelf = stage.square(PhysicsRole::Obstacle, [0.0, 200.0]);
    let (falling, standing) = (stage.fold(&[block]), stage.fold(&[shelf]));
    near(stage.lies(block, 5.0), 490.0, 2.0);
    stage.join(falling);
    near(stage.lies(block, 5.0), 490.0, 2.0);
    stage.join(standing);
    near(stage.lies(block, 5.0), 100.0, 2.0);

    // Соседа можно назвать, а можно и вычеркнуть: хватает слова одного.
    stage.set(standing, PhysicsKnob::Meets, choice("except"));
    stage
        .project
        .toggle_physics_name(standing, falling)
        .unwrap();
    near(stage.lies(block, 5.0), 490.0, 2.0);
    stage.set(standing, PhysicsKnob::Meets, choice("only"));
    near(stage.lies(block, 5.0), 100.0, 2.0);
}

/// Предмет самого монтажа встречает вошедшую графику, а выключенное расчёта не ломает.
#[test]
fn an_object_of_the_timeline_lands_on_a_part_of_a_graphic() {
    let mut stage = Stage::new();
    let block = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let shelf = stage.square(PhysicsRole::Obstacle, [0.0, 200.0]);
    let standing = stage.fold(&[shelf]);
    near(stage.look(block, 5.0).0.y, 490.0, 2.0);
    stage.join(standing);
    near(stage.look(block, 5.0).0.y, 100.0, 2.0);
    // Правка внутри графики доходит до того, кто снаружи.
    let before = stage.plan();
    stage.restyle(standing, |style| style.pos_y = 100.0);
    near(stage.look(block, 5.0).0.y, 200.0, 2.0);
    assert!(!before.has_same_playback_as(&stage.plan()));
}

/// Уменьшенная и сдвинутая графика: её предметы меньше, а лежат они на полу монтажа, и край графики их не режет.
#[test]
fn a_moved_graphic_drops_its_parts_on_the_floor_of_the_timeline() {
    let mut stage = Stage::new();
    let block = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
    let graphic = stage.fold(&[block]);
    stage.restyle(graphic, |style| {
        (style.pos_x, style.pos_y) = (400.0, -200.0);
        style.set_scale_axes(50.0, 50.0);
    });
    let apart = stage.shoot(5.0);
    assert!(!is_lit(&apart, [400.0, 515.0]));
    stage.join(graphic);
    near(stage.lies(block, 5.0), 515.0, 2.0);
    let together = stage.shoot(5.0);
    assert!(is_lit(&together, [400.0, 515.0]));
    assert!(!is_lit(&together, [400.0, 470.0]) && !is_lit(&together, [400.0, -200.0]));
    // Пока никто не упал, картинка та же, что без общего мира.
    assert!(is_lit(&stage.shoot(0.0), [400.0, -200.0]));
}

/// Две копии одной графики: номера у деталей одинаковые, а падают они порознь и друг на друга.
#[test]
fn two_copies_of_one_graphic_pile_up() {
    let mut stage = Stage::new();
    let block = stage.square(PhysicsRole::Solid, [0.0, -100.0]);
    let first = stage.fold(&[block]);
    stage.join(first);
    let copied = stage.project.copy_clip_fragment(&[first]).unwrap();
    let (at, links) = (seconds(0.0), LinkPolicy::PreserveLinks);
    let copies = stage.project.paste_clip_fragment(&copied, at, links);
    let second = copies.unwrap()[0];
    stage.restyle(second, |style| style.pos_y = -200.0);
    let pixels = stage.shoot(5.0);
    assert!(is_lit(&pixels, [0.0, 490.0]) && is_lit(&pixels, [0.0, 390.0]));
    assert!(!is_lit(&pixels, [0.0, 290.0]));
}

/// Разрезали графику посреди падения: вторая половина продолжает его.
#[test]
fn a_cut_graphic_goes_on_falling() {
    let mut stage = Stage::new();
    let block = stage.square(PhysicsRole::Solid, [0.0, -400.0]);
    let graphic = stage.fold(&[block]);
    stage.join(graphic);
    let whole = stage.shoot(0.8);
    stage.project.split_clip(graphic, seconds(0.5)).unwrap();
    let cut = stage.shoot(0.8);
    assert!(whole.tight() == cut.tight());
}

/// Назвали соседнюю графику — и она вошла в общий мир сама: сказал одному — знает и другой.
#[test]
fn a_named_graphic_joins_by_itself() {
    let mut stage = Stage::new();
    let block = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let shelf = stage.square(PhysicsRole::Obstacle, [0.0, 200.0]);
    let standing = stage.fold(&[shelf]);
    let beside = stage.project.met_beside(block);
    assert!(beside.iter().any(|clip| clip.id() == standing));
    stage.set(block, PhysicsKnob::Meets, choice("only"));
    stage.project.toggle_physics_name(block, standing).unwrap();
    assert!(stage.project.clip(standing).unwrap().joins_in());
    near(stage.look(block, 5.0).0.y, 100.0, 2.0);
}

/// Ветер, который лежит в одной графике, качает и то, что в другой, и частицы самого монтажа.
#[test]
fn a_wind_inside_one_graphic_blows_on_everyone() {
    let mut stage = Stage::new();
    let block = stage.square(PhysicsRole::Solid, [0.0, 0.0]);
    let wind = stage.put(ClipSpec::force(ForceKind::Wind, range(0.0, 6.0)), [0.0; 2]);
    let still = stage.square(PhysicsRole::Obstacle, [-900.0, -500.0]);
    let (blown, blowing) = (stage.fold(&[block]), stage.fold(&[wind, still]));
    let across = |stage: &Stage| look_of(anywhere(&stage.plan(), block), 0.8).0.x;
    near(across(&stage), 0.0, 1.0);
    stage.join(blown);
    stage.join(blowing);
    assert!(across(&stage) > 60.0, "{}", across(&stage));
}

/// Кого в общий мир не взять, тот говорит почему и падает сам по себе.
#[test]
fn a_graphic_that_cannot_join_says_why() {
    let mut stage = Stage::new();
    let block = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let graphic = stage.fold(&[block]);
    stage.join(graphic);
    let reason = |stage: &Stage| {
        let graphic = stage.project.clip(graphic).unwrap();
        let reason = stage.project.kept_apart(graphic);
        reason.map_or(String::new(), |reason| reason.to_string())
    };
    assert_eq!(reason(&stage), "");
    stage.restyle(graphic, |style| {
        style.set_uniform_scale(false);
        style.set_scale_axes(100.0, 50.0);
    });
    assert!(reason(&stage).contains("evenly"));
    stage.restyle(graphic, |style| style.set_scale_axes(100.0, 100.0));
    let double = Speed::from_multiplier(2.0).unwrap();
    stage
        .project
        .set_clip_speed(graphic, double.into())
        .unwrap();
    assert!(reason(&stage).contains("normal speed"));
    near(stage.lies(block, 2.9), 490.0, 2.0);
    let title = ClipSpec::text("T", "o", range(0.0, 1.0));
    let title = stage.put(title, [0.0; 2]);
    let physics = Some(Physics::new(PhysicsRole::Inside));
    assert!(stage.project.set_clip_physics(title, physics).is_err());
}
