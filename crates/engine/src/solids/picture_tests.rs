//! Гибкое до самого кадра: документ, расчёт и рисование вместе.
#![allow(clippy::unwrap_used)]
use super::{
    hit_tests::timeline,
    tests::{Stage, choice, range, seconds},
};
use crate::{
    model::{
        mask::MaskVector,
        physics::{ForceKind, LinkKind, Physics, PhysicsKnob as Knob, PhysicsRole},
        project::ClipSpec,
        shape::{Shape, ShapeKind},
        text::ready_templates,
    },
    timeline::to_media_time,
};
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{Pixels, gpu, read_pixels},
    timeline::{PixelSize, TextCount, VisualContent},
};

pub(super) const VIEW: PixelSize = PixelSize {
    width: 960,
    height: 540,
};

impl Stage {
    pub(super) fn shoot(&self, at: f64) -> Pixels {
        let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
        let montage = timeline(&self.plan());
        let at = to_media_time(seconds(at));
        let frame = renderer.render(&montage, at, VIEW).unwrap();
        assert_eq!(frame.issues, vec![]);
        read_pixels(&frame)
    }
}

/// Светло ли в точке кадра, отсчитанной от его середины, как в документе.
pub(super) fn is_lit(pixels: &Pixels, [x, y]: [f64; 2]) -> bool {
    let [red, green, blue] = pixels.at(x / 1920.0 + 0.5, y / 1080.0 + 0.5);
    red.max(green).max(blue) > 40
}

pub(super) fn rope(stage: &mut Stage, from: [f32; 2], to: [f32; 2]) -> crate::model::ids::ClipId {
    let [from, to] = [from, to].map(|[x, y]| MaskVector::new(x, y));
    let frame = stage.project.settings().frame_size();
    let line = Shape::between(ShapeKind::Line, frame, from, to);
    let physics = Physics::new(PhysicsRole::Link(LinkKind::Rope));
    let spec = ClipSpec::shape(line, range(0.0, 6.0)).with_physics(physics);
    stage.put(spec, [0.0; 2])
}

/// Отпущенный конец верёвки на кадре висит под гвоздём, а там, где её провели, уже пусто.
#[test]
fn a_loose_rope_is_drawn_where_it_hangs() {
    let mut stage = Stage::new();
    let rope = rope(&mut stage, [-200.0, -200.0], [100.0, -200.0]);
    stage.set(rope, Knob::FinishHeld, property::KnobValue::Flag(false));
    stage.set(rope, Knob::Air, 400.0.into());
    let before = stage.shoot(0.0);
    assert!(is_lit(&before, [0.0, -200.0]));
    let after = stage.shoot(5.8);
    assert!(!is_lit(&after, [0.0, -200.0]));
    let below = (-250..-150).any(|x| is_lit(&after, [f64::from(x), 0.0]));
    assert!(below, "висит под гвоздём");
}

/// Ткань и мягкий титр на кадре там, куда их увёл расчёт, и за пол не заходят.
#[test]
fn cloth_and_soft_letters_are_drawn_bent() {
    let mut stage = Stage::new();
    let flag = stage.square(PhysicsRole::Cloth, [-400.0, -100.0]);
    stage.restyle(flag, |style| style.set_uniform_scale(true));
    let before = stage.shoot(0.0);
    assert!(is_lit(&before, [-360.0, -140.0]));
    let title = stage.title("SOFT", [200.0, 0.0]);
    stage.set(title, Knob::Acts, choice("soft"));
    let after = stage.shoot(3.0);
    assert!(!is_lit(&after, [-360.0, -140.0]), "угол флага упал");
    // Полоса кадра под титром: какой высоты лежащие буквы, зависит от того, как они упали.
    let is_drawn = |rows: std::ops::Range<i32>| {
        rows.step_by(4).any(|y| {
            let mut places = (-200..600).step_by(2);
            places.any(|x| is_lit(&after, [f64::from(x), f64::from(y)]))
        })
    };
    assert!(
        !is_drawn(-40..40) && is_drawn(480..536),
        "буквы лежат внизу"
    );
}

/// Мягкие буквы гнутся каждая сама, внутри титра. Вырезать их из готовой картинки нельзя: в вырезку попал бы край
/// соседней. Ткань же одна на весь титр.
#[test]
fn soft_letters_bend_one_by_one_and_cloth_as_one_sheet() {
    let mut stage = Stage::new();
    let title = stage.title("AB CD", [0.0, 0.0]);
    let moment = to_media_time(seconds(3.0)).into();
    let count = TextCount {
        letters: 4,
        words: 2,
        lines: 1,
        scale: 1.0,
    };
    for (role, wanted) in [("soft", Some(4)), ("cloth", None)] {
        stage.set(title, Knob::Acts, choice(role));
        let montage = timeline(&stage.plan());
        let clips = montage.visual_tracks.iter().flat_map(|track| &track.clips);
        let own = clips.clone().find(|clip| clip.id == title.value()).unwrap();
        let VisualContent::Text(content) = &own.content else {
            panic!("титр остался титром");
        };
        let motion = content.motion.as_ref();
        let fall = motion.and_then(|motion| motion.fall_at(moment, &count));
        let bent = fall.map(|fall| fall.posture.skeleton.parts());
        assert_eq!(bent, wanted, "{role}");
        let whole = own.fall.as_ref().and_then(|own| own.fall_at(moment));
        assert_eq!(whole.is_some(), wanted.is_none(), "{role}");
    }
}

/// Кадры сцен крупно: смотреть глазами. `LIMP_FRAMES=папка cargo test … limp_frames -- --ignored`
#[test]
#[ignore = "рисует картинки, а не проверяет"]
fn limp_frames() {
    let folder = std::path::PathBuf::from(std::env::var("LIMP_FRAMES").unwrap());
    let save = |name: String, pixels: &Pixels| {
        let mut bytes = format!("P6 {} {} 255\n", VIEW.width, VIEW.height).into_bytes();
        for y in 0..VIEW.height {
            for x in 0..VIEW.width {
                let place = |at: u32, side: u32| (f64::from(at) + 0.5) / f64::from(side);
                bytes.extend(pixels.at(place(x, VIEW.width), place(y, VIEW.height)));
            }
        }
        std::fs::write(folder.join(name), bytes).unwrap();
    };
    let mut stage = Stage::new();
    // Обводка и тень рисуются отдельными слоями: гнуться они должны вместе с буквами. Фон светлый, чтобы их было видно.
    let frame = stage.project.settings().frame_size();
    let corner = MaskVector::new(400.0, 400.0);
    let back = Shape::between(ShapeKind::Rectangle, frame, corner.times(-1.0), corner);
    let back = stage.put(ClipSpec::shape(back, range(0.0, 6.0)), [0.0; 2]);
    stage.restyle(back, |style| {
        style.set_uniform_scale(false);
        style.set_scale_axes(300.0, 300.0);
    });
    let mut comic = ready_templates()
        .into_iter()
        .find(|template| template.name == "Comic")
        .unwrap();
    comic.style.format.size = 257.0;
    let physics = Physics::new(PhysicsRole::Soft);
    let spec = ClipSpec::text("T", "Title", range(0.0, 6.0)).with_text_template(&comic);
    let title = stage.put(spec.with_physics(physics), [0.0; 2]);
    stage.restyle(title, |style| {
        style.set_uniform_scale(true);
        style.set_scale_axes(400.0, 400.0);
    });
    for step in 0..12 {
        let at = 0.7 + f64::from(step) * 0.12;
        save(format!("soft-{step:02}.ppm"), &stage.shoot(at));
    }
    let mut stage = Stage::new();
    let flag = stage.square(PhysicsRole::Cloth, [0.0, -100.0]);
    stage.restyle(flag, |style| {
        style.set_uniform_scale(false);
        style.set_scale_axes(900.0, 500.0);
    });
    let wind = ClipSpec::force(ForceKind::Wind, range(0.0, 6.0));
    stage.put(wind, [0.0; 2]);
    for step in 0..4 {
        save(
            format!("flag-{step:02}.ppm"),
            &stage.shoot(1.0 + f64::from(step)),
        );
    }
}
