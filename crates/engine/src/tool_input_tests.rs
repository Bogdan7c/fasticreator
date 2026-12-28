//! Рука на кадре от цвета до картинки: что видит инструмент и что меняется после движения.
use super::{FrameLook, ToolInput, Unapplied};
use crate::shelves::Shelves;
use crate::test_support::DirectEdits;
use crate::{
    editor::{
        color_grip::{ColorGrip, ColorTool, Pull},
        color_pick::{PickMode, picked_range},
    },
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        ids::{ClipId, EffectId},
        mask::{MaskOwner, MaskShape, MaskTemplate, MaskValues},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, MaskEdit, MediaPlace, Project, Speed, TrackKind},
        settings::ProjectSettings,
        time::{Time, TimeRange},
    },
    plan::PlaybackPlan,
    test_support::knob,
    timeline::TimelineBuilder,
    timeline::to_media_time,
};
use media_engine::{
    render::{FrameRenderer, RenderPace},
    scopes::luma,
    test_support::{gpu, media, read_pixels},
    timeline::PixelSize,
};
use property::{Curve, Id, KnobValue};
use std::{collections::HashSet, sync::Arc};

const FRAME: PixelSize = PixelSize {
    width: 640,
    height: 360,
};
const LENGTH: f64 = 2.0;
/// Кирпичный слева, бирюзовый справа, как их видно на экране.
const BRICK: [u8; 3] = [160, 82, 64];
const TEAL: [u8; 3] = [48, 128, 134];
const TOOLS: [&str; 6] = ["wheels", "master", "blue", "hue", "ranges", "warper"];

/// Двухцветный клип с коррекцией и чёрно-белым после неё. Сверху ещё один чёрно-белый слой.
struct Scene {
    project: Project,
    clip: ClipId,
    correction: EffectId,
    layer: ClipId,
}

fn scene(knobs: &[(&str, KnobValue)]) -> Scene {
    let [left, right] = [BRICK, TEAL].map(|[r, g, b]| format!("0x{r:02X}{g:02X}{b:02X}"));
    let picture = media(
        "hand-colours.png",
        &format!(
            "-f lavfi -i color={left}:s=640x360,drawbox=x=320:y=0:w=320:h=360:color={right}:t=fill,format=rgb24 -frames:v 1"
        ),
    );
    let length = Time::try_from_secs_f64(LENGTH).unwrap();
    let mut project = Project::new(ProjectSettings::default());
    let streams = MediaStreams {
        video: true,
        audio: false,
    };
    let path = picture.to_str().unwrap();
    let spec = MediaSourceSpec::new("colours.png", streams, length).with_path(path);
    let source = project.add_source(spec).unwrap();
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let [top, bottom] = ["V2", "V1"].map(|name| project.add_track(TrackKind::Video, name));
    let video = MediaKind::Video;
    let spec = ClipSpec::media_stream("colours", source, video, range, Time::ZERO, Speed::NORMAL);
    let clip = project.add_clip(bottom, spec).unwrap();
    let gray = EffectKind::from(BuiltInEffect::Monochrome);
    let layer = project.insert_effect_layer(gray.clone(), range, MediaPlace::Track(top));
    let layer = layer.unwrap().main.clip;
    project.add_clip_effect(clip, gray).unwrap();
    let correction = knobs.iter().fold(
        EffectKind::from(BuiltInEffect::Correction),
        |kind, (name, value)| kind.with_value(knob(name), value).unwrap(),
    );
    let correction = project
        .place_clip_effect(clip, correction, EffectPlacement::First)
        .unwrap();
    Scene {
        project,
        clip,
        correction,
        layer,
    }
}

impl Scene {
    fn colours(&self, look: FrameLook) -> [[f32; 3]; 2] {
        let shelf = Shelves::within("unused");
        let mut builder = TimelineBuilder::default();
        let plan = Arc::new(PlaybackPlan::snapshot(&self.project).unwrap());
        let nowhere = HashSet::new();
        builder.build(
            &plan,
            &nowhere,
            &Arc::default(),
            &shelf,
            &Default::default(),
        );
        let timeline = builder.build_look(look, &Default::default(), &nowhere, &shelf);
        let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
        let at = to_media_time(Time::try_from_secs_f64(LENGTH / 2.0).unwrap());
        let frame = renderer.render(&timeline.unwrap(), at, FRAME).unwrap();
        assert_eq!(frame.issues, []);
        let pixels = read_pixels(&frame);
        [0.25, 0.75].map(|x| pixels.at(x, 0.5).map(|part| f32::from(part) / 255.0))
    }

    fn kind(&self) -> &EffectKind {
        let clip = self.project.clip(self.clip).unwrap();
        clip.effects().instance(self.correction).unwrap().kind()
    }

    fn seen_by(&self, tool: ColorTool) -> [[f32; 3]; 2] {
        let effect = self.kind().settings().unwrap().effect();
        self.colours(FrameLook::ToolInput(ToolInput {
            clip: self.clip,
            effect: Some(self.correction),
            not_yet_applied: Unapplied::Knobs(tool.not_yet_applied(effect)),
            layers_above: vec![self.layer],
        }))
    }

    /// Цвета после коррекции, без чёрно-белого.
    fn corrected(&self) -> [[f32; 3]; 2] {
        self.colours(FrameLook::ToolInput(ToolInput {
            clip: self.clip,
            effect: Some(self.correction),
            not_yet_applied: Unapplied::Knobs(Vec::new()),
            layers_above: vec![self.layer],
        }))
    }
}

fn tool(name: &str) -> ColorTool {
    match name {
        "wheels" => ColorTool::Wheels,
        "hue" => ColorTool::Hue,
        "ranges" => ColorTool::Ranges,
        "warper" => ColorTool::Warper,
        curve => ColorTool::Tone(knob(curve)),
    }
}

#[track_caller]
fn assert_near(actual: [f32; 3], expected: [f32; 3], what: &str) {
    let gaps = actual.iter().zip(expected).map(|(a, b)| (a - b).abs());
    let widest = gaps.fold(0.0, f32::max);
    assert!(widest < 0.012, "{what}: {actual:?} вместо {expected:?}");
}

fn signal(colour: [u8; 3]) -> [f32; 3] {
    colour.map(|part| f32::from(part) / 255.0)
}

/// Экспозиция уже сработала, а сами круги, кривые за ними, чёрно-белый и слой сверху — ещё нет.
#[test]
fn a_tool_sees_only_what_comes_before_it() {
    let half = Curve::new(vec![[0.0, 0.0], [1.0, 0.5]]).unwrap();
    let mut scene = scene(&[
        ("exposure", 1.0.into()),
        ("midtones", KnobValue::Vector3([0.0, 0.0, 1.0])),
        ("master", KnobValue::Curve(half)),
    ]);
    let brighter = signal(BRICK).map(|part| {
        let light = color::decode(f64::from(part)) * 2.0;
        color::encode(light) as f32
    });
    assert_near(scene.seen_by(ColorTool::Wheels)[0], brighter, "круги");
    // Маска ограничивает правку, но видит инструмент всю картинку.
    let small = MaskTemplate::centered(MaskShape::Ellipse, (100.0, 100.0));
    let owner = MaskOwner::Effect(scene.correction);
    let mask = MaskEdit::Add {
        owner,
        template: small,
    };
    scene.project.edit_clip_mask(scene.clip, mask).unwrap();
    assert_near(scene.seen_by(ColorTool::Wheels)[0], brighter, "с маской");
    // Кривые получают то, что сделали круги.
    let after_wheels = scene.seen_by(tool("master"))[0];
    assert!(after_wheels[1] > brighter[1] + 0.05, "{after_wheels:?}");
    // Правки ещё нет: инструмент увидит клип как есть.
    let offered = scene.colours(FrameLook::ToolInput(ToolInput {
        clip: scene.clip,
        effect: None,
        not_yet_applied: Unapplied::WholeEffect,
        layers_above: vec![scene.layer],
    }));
    assert_near(offered[0], signal(BRICK), "без правки");
}

#[test]
fn a_correction_beside_others_sees_the_picture_before_the_folder() {
    use crate::model::creative::{FolderContent, FolderEdit, FolderOrder};
    let mut scene = scene(&[]);
    let brighter = EffectKind::from(BuiltInEffect::Correction)
        .with_value(knob("exposure"), &1.0.into())
        .unwrap();
    let first = EffectPlacement::First;
    let neighbour = scene.project.place_clip_effect(scene.clip, brighter, first);
    let neighbour = neighbour.unwrap();
    let before = scene.seen_by(ColorTool::Wheels)[0];
    assert!(before[0] > signal(BRICK)[0] + 0.1, "соседняя правка раньше");
    let project = &mut scene.project;
    let folder = project
        .add_effect_folder(scene.clip, FolderContent::Existing(neighbour))
        .unwrap();
    let inside = EffectPlacement::LastIn(folder);
    project
        .move_clip_effect(scene.clip, scene.correction, inside)
        .unwrap();
    let beside = FolderEdit::Order(FolderOrder::SideBySide);
    project
        .edit_effect_folder(scene.clip, folder, beside)
        .unwrap();
    let after = scene.seen_by(ColorTool::Wheels)[0];
    assert_near(after, signal(BRICK), "рядом с соседней");
}

/// Взялись за кирпичный и повели: меняется он, и так, как сказала подсказка.
#[test]
fn the_colour_under_the_hand_follows_it() {
    let before = scene(&[]).corrected();
    for name in TOOLS {
        let mut scene = scene(&[]);
        let held = scene.seen_by(tool(name))[0];
        let settings = scene.kind().settings().unwrap().clone();
        let value_of = |id: Id| settings.value(id).cloned();
        let grip = ColorGrip::take(tool(name), held, settings.effect(), &value_of);
        let pulled = grip.unwrap().pulled(Pull {
            up: 60.0,
            ..Pull::NONE
        });
        let kind = scene.kind().with_values(&pulled.values);
        scene
            .project
            .set_clip_effect_kind(scene.clip, scene.correction, kind)
            .unwrap();
        let after = scene.corrected();
        let [brick, teal] = [0, 1].map(|side| luma(after[side]) - luma(before[side]));
        let red = after[0][0] - before[0][0];
        let blue = after[0][2] - before[0][2];
        match name {
            "warper" => assert!(red > 0.03 && brick.abs() < 0.02, "{name}: {red} {brick}"),
            "blue" => assert!(blue > 0.1, "{name}: {blue}"),
            _ => assert!(brick > 0.04, "{name}: {brick}"),
        }
        if ["hue", "ranges", "warper"].contains(&name) {
            assert!(teal.abs() < 0.01, "{name}: бирюзовый изменился на {teal}");
        }
    }
}

/// Место маски по цвету ищется на картинке, которую получила сама правка: прежняя правка успела
/// поменять цвета. Выключенная правка место не теряет.
#[test]
fn the_place_of_a_colour_mask_is_found_on_its_own_input() {
    let mut scene = scene(&[]);
    let brick = signal(BRICK);
    let range = MaskTemplate::of_color(picked_range(
        &MaskValues::default(),
        brick,
        0.0,
        PickMode::Replace,
    ));
    let add = MaskEdit::Add {
        owner: MaskOwner::Effect(scene.correction),
        template: range,
    };
    scene.project.edit_clip_mask(scene.clip, add).unwrap();
    let place = |scene: &Scene| {
        let places = vec![(scene.clip, Some(scene.correction))];
        scene.colours(FrameLook::Reach(places)).map(|it| it[0])
    };
    assert_eq!(place(&scene), [1.0, 0.0]);
    // Чёрно-белое перед правкой: кирпичного цвета больше нет нигде.
    let gray = EffectKind::from(BuiltInEffect::Monochrome);
    let first = EffectPlacement::First;
    let gray = scene.project.place_clip_effect(scene.clip, gray, first);
    assert_eq!(place(&scene), [0.0, 0.0]);
    let project = &mut scene.project;
    project
        .remove_clip_effect(scene.clip, gray.unwrap())
        .unwrap();
    project
        .set_clip_effect_enabled(scene.clip, scene.correction, false)
        .unwrap();
    assert_eq!(place(&scene), [1.0, 0.0]);
}
