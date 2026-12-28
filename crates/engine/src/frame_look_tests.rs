use super::*;
use crate::model::knowledge::Knowledge;
use crate::shelves::Shelves;
use crate::test_support::DirectEdits;
use crate::{
    model::{
        clip_style::ClipStyle,
        creative::EffectKind,
        effects::BuiltInEffect,
        mask::{MaskOwner, MaskShape, MaskTemplate},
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
    test_support::{gpu, media, read_pixels},
    timeline::{PixelSize, Timeline},
};
use std::collections::HashSet;

const FRAME: PixelSize = PixelSize {
    width: 640,
    height: 360,
};
const MIDDLE: (f64, f64) = (0.5, 0.5);
/// Внутри овала, но мимо маленького клипа посередине.
const INSIDE: (f64, f64) = (0.5, 0.4);
const CORNER: (f64, f64) = (0.03, 0.05);

/// Серый клип с осветлением внутри овала, над ним маленький серый клип, сверху слой коррекции.
struct Scene {
    builder: TimelineBuilder,
    timeline: Timeline,
    shelf: Shelves,
    clip: (ClipId, EffectId),
    layer: (ClipId, EffectId),
}

fn scene() -> Scene {
    let picture = media(
        "look-gray.png",
        "-f lavfi -i color=0x808080:s=640x360,format=rgb24 -frames:v 1",
    );
    let length = Time::try_from_secs_f64(2.0).unwrap();
    let mut project = Project::new(ProjectSettings::default());
    let streams = MediaStreams {
        video: true,
        audio: false,
    };
    let path = picture.to_str().unwrap();
    let spec = MediaSourceSpec::new("gray.png", streams, length).with_path(path);
    let source = project.add_source(spec).unwrap();
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    // Новая дорожка встаёт ниже прежних.
    let [top, middle, bottom] =
        ["V3", "V2", "V1"].map(|name| project.add_track(TrackKind::Video, name));
    let mut add = |track| {
        let video = MediaKind::Video;
        let spec = ClipSpec::media_stream("gray", source, video, range, Time::ZERO, Speed::NORMAL);
        project.add_clip(track, spec).unwrap()
    };
    let (clip, small) = (add(bottom), add(middle));
    let mut style = ClipStyle::default();
    style.scale = 10.0;
    project
        .set_clip_style(small, style, &Knowledge::default())
        .unwrap();
    let correction = EffectKind::from(BuiltInEffect::Correction);
    let place = MediaPlace::Track(top);
    let layer = project
        .insert_effect_layer(correction.clone(), range, place)
        .unwrap();
    let layer = project.clip(layer.main.clip).unwrap();
    let layer = (layer.id(), layer.effects().instances()[0].id());
    let brighter = correction
        .with_value(knob("exposure"), &1.0.into())
        .unwrap();
    let clip = (clip, project.add_clip_effect(clip, brighter).unwrap());
    let size = project.settings().frame_size();
    let frame = (size.width() as f32, size.height() as f32);
    let oval = MaskEdit::Add {
        owner: MaskOwner::Effect(clip.1),
        template: MaskTemplate::centered(MaskShape::Ellipse, frame),
    };
    project.edit_clip_mask(clip.0, oval).unwrap();
    let shelf = Shelves::within("unused");
    let mut builder = TimelineBuilder::default();
    let timeline = builder.build(
        &Arc::new(PlaybackPlan::snapshot(&project).unwrap()),
        &HashSet::new(),
        &Arc::default(),
        &shelf,
        &Default::default(),
    );
    Scene {
        builder,
        timeline,
        shelf,
        clip,
        layer,
    }
}

impl Scene {
    fn look(&self, look: FrameLook) -> Timeline {
        let nowhere = HashSet::new();
        let look = self
            .builder
            .build_look(look, &Default::default(), &nowhere, &self.shelf);
        look.unwrap()
    }
}

/// Яркость кадра в трёх точках.
fn levels(timeline: &Timeline) -> [u8; 3] {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let at = to_media_time(Time::try_from_secs_f64(1.0).unwrap());
    let frame = renderer.render(timeline, at, FRAME).unwrap();
    assert_eq!(frame.issues, []);
    let pixels = read_pixels(&frame);
    [MIDDLE, INSIDE, CORNER].map(|(x, y)| pixels.at(x, y)[0])
}

#[track_caller]
fn assert_levels(timeline: &Timeline, expected: [u8; 3]) {
    let actual = levels(timeline);
    let gaps = actual.iter().zip(expected).map(|(a, b)| a.abs_diff(b));
    assert!(gaps.max() <= Some(2), "{actual:?} вместо {expected:?}");
}

#[test]
fn a_clip_is_shown_without_one_correction_or_without_all() {
    let scene = scene();
    let [middle, inside, corner] = levels(&scene.timeline);
    assert!(inside > 165 && corner.abs_diff(128) <= 2 && middle.abs_diff(128) <= 2);
    let plain = [128; 3];
    assert_levels(
        &scene.look(FrameLook::WithoutEffects(vec![scene.clip])),
        plain,
    );
    assert_levels(&scene.look(FrameLook::Bare(vec![scene.clip.0])), plain);
    // Чужая правка на месте.
    let other = scene.look(FrameLook::WithoutEffects(vec![scene.layer]));
    assert_levels(&other, [middle, inside, corner]);
}

/// Белое ровно там, где правка меняет картинку: внутри масок и не под чужим клипом.
#[test]
fn the_reach_of_a_correction_is_white_on_black() {
    let scene = scene();
    let reach = |place| scene.look(FrameLook::Reach(vec![place]));
    let (clip, effect) = scene.clip;
    assert_levels(&reach((clip, Some(effect))), [0, 255, 0]);
    assert_levels(&reach((clip, None)), [0, 255, 255]);
    // Слой действует на всё, что под ним.
    let (layer, effect) = scene.layer;
    assert_levels(&reach((layer, Some(effect))), [255; 3]);
}
