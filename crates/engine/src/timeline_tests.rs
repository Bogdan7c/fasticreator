use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    ids::TrackId,
    media::{MediaSourceSpec, MediaStreams},
    motion::Edge,
    project::{
        ClipFades, ClipSpec, LinkPolicy, MotionEdit, Project, SequenceId, Speed, TrackKind,
        TrackState,
    },
    settings::ProjectSettings,
};
use crate::shelves::Shelves;
use crate::test_support::DirectEdits;
use std::path::Path;

#[path = "blur_tests.rs"]
mod blur;
#[path = "falling_tests.rs"]
mod falling;
#[path = "follow_tests.rs"]
mod follow;
#[path = "mix_tests.rs"]
mod mix;
#[path = "motion_tests.rs"]
mod motion;
#[path = "particle_weather_tests.rs"]
mod particle_weather_tests;
#[path = "particles_tests.rs"]
mod particles;
#[path = "seam_tests.rs"]
mod seam;
#[path = "source_color_tests.rs"]
mod source_color;
#[path = "tool_tests.rs"]
mod tool;
#[path = "voices_tests.rs"]
mod voices;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

/// Папка чистого звука, которой нет: сборке нужно только её имя.
fn shelf() -> Shelves {
    Shelves::within("/nonexistent")
}

struct Montage {
    project: Project,
    media: MediaId,
    video: TrackId,
    audio: TrackId,
}

/// Проект с роликом, где есть и картинка, и звук, и по одной дорожке каждого вида.
fn montage() -> Montage {
    let mut project = Project::new(ProjectSettings::default());
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let media = project
        .add_source(
            MediaSourceSpec::new("clip.mp4", streams, seconds(60.0)).with_path("/media/clip.mp4"),
        )
        .unwrap();
    Montage {
        video: project.add_track(TrackKind::Video, "V1"),
        audio: project.add_track(TrackKind::Audio, "A1"),
        media,
        project,
    }
}

impl Montage {
    fn add(&mut self, stream: MediaKind, at: TimeRange, source_start: f64) -> ClipId {
        let track = match stream {
            MediaKind::Video => self.video,
            MediaKind::Audio => self.audio,
        };
        let spec = ClipSpec::media_stream(
            "clip",
            self.media,
            stream,
            at,
            seconds(source_start),
            Speed::NORMAL,
        );
        self.project.add_clip(track, spec).unwrap()
    }

    fn build(&self) -> Timeline {
        self.build_offline(&HashSet::new())
    }

    fn build_offline(&self, offline: &HashSet<MediaId>) -> Timeline {
        self.build_from(offline, &EffectPermits::default())
    }

    fn build_with(&self, permits: &EffectPermits) -> Timeline {
        self.build_from(&HashSet::new(), permits)
    }

    fn build_from(&self, offline: &HashSet<MediaId>, permits: &EffectPermits) -> Timeline {
        let plan = PlaybackPlan::snapshot(&self.project).unwrap();
        build_timeline(
            &plan,
            offline,
            &SoundAutomation::default(),
            &shelf(),
            permits,
        )
    }
}

#[test]
fn upper_document_track_is_drawn_last() {
    let mut montage = montage();
    montage.add(MediaKind::Video, range(0.0, 2.0), 0.0);
    let upper = montage.project.add_track(TrackKind::Text, "T1");
    let title = montage
        .project
        .add_clip(upper, ClipSpec::text("title", "Hello", range(0.0, 1.0)))
        .unwrap();
    // Порядок дорожек в документе — сверху вниз: последняя лежит под остальными.
    let timeline = montage.build();
    let bottom = &timeline.visual_tracks[0].clips[0];
    assert_eq!(bottom.id, title.value());
    assert!(matches!(&bottom.content, VisualContent::Text(text) if text.text == "Hello"));
}

#[test]
fn hidden_and_muted_tracks_contribute_nothing() {
    let mut montage = montage();
    montage.add(MediaKind::Video, range(0.0, 2.0), 0.0);
    montage.add(MediaKind::Audio, range(0.0, 2.0), 0.0);
    assert_eq!(montage.build().visual_tracks.len(), 1);
    assert_eq!(montage.build().audio_clips.len(), 1);
    montage
        .project
        .set_track_state(montage.video, TrackState::Visibility(false))
        .unwrap();
    montage
        .project
        .set_track_state(montage.audio, TrackState::Muted(true))
        .unwrap();
    let timeline = montage.build();
    assert!(timeline.visual_tracks.is_empty());
    // Звук выключает нулевая громкость дорожки: так движок уводит его в тишину без щелчка.
    assert!(timeline.audio_tracks.iter().all(|track| track.gain == 0.0));
}

#[test]
fn offline_media_is_a_marked_hole_and_silence() {
    let mut montage = montage();
    montage.add(MediaKind::Video, range(0.0, 2.0), 0.0);
    montage.add(MediaKind::Audio, range(0.0, 2.0), 0.0);
    let timeline = montage.build_offline(&HashSet::from([montage.media]));
    let clip = &timeline.visual_tracks[0].clips[0];
    assert!(matches!(clip.content, VisualContent::Missing));
    assert!(timeline.audio_clips.is_empty());
}

#[test]
fn speed_and_trim_point_at_the_same_source_moment_as_the_document() {
    let mut montage = montage();
    let clip = montage.add(MediaKind::Video, range(3.0, 7.0), 10.0);
    montage
        .project
        .set_clip_speed(clip, Speed::from_multiplier(2.0).unwrap().into())
        .unwrap();
    let timeline = montage.build();
    let built = &timeline.visual_tracks[0].clips[0];
    let VisualContent::Media(segment) = &built.content else {
        panic!("ожидался файл");
    };
    assert!(
        matches!(&segment.material, Material::File(path) if path == Path::new("/media/clip.mp4"))
    );
    let at = seconds(4.0);
    let local = to_media_time(at).saturating_sub(built.range.start);
    let expected = montage.project.clip(clip).unwrap().source_time_at(at);
    assert_eq!(segment.source_time(local), to_media_time(expected));
}

/// Папка «рядом» доходит до движка одним шагом, и выключенная правка в ней не участвует.
#[test]
fn a_folder_side_by_side_reaches_the_engine_as_one_step() {
    use crate::model::{
        creative::{EffectKind, EffectPlacement, FolderContent, FolderEdit, FolderOrder},
        effects::BuiltInEffect,
    };
    let mut montage = montage();
    let clip = montage.add(MediaKind::Video, range(1.0, 5.0), 0.0);
    let [first, second, idle, _] = [
        BuiltInEffect::Tint,
        BuiltInEffect::Vignette,
        BuiltInEffect::Monochrome,
        BuiltInEffect::Sharpen,
    ]
    .map(|effect| {
        let kind = EffectKind::from(effect);
        montage.project.add_clip_effect(clip, kind).unwrap()
    });
    let content = FolderContent::Existing(first);
    let folder = montage.project.add_effect_folder(clip, content).unwrap();
    for effect in [second, idle] {
        let inside = EffectPlacement::LastIn(folder);
        montage
            .project
            .move_clip_effect(clip, effect, inside)
            .unwrap();
    }
    montage
        .project
        .set_clip_effect_enabled(clip, idle, false)
        .unwrap();
    // Из скольких правок состоит каждый шаг.
    let steps = |montage: &Montage| -> Vec<usize> {
        let timeline = montage.build();
        let shown = timeline.visual_tracks[0].clips[0]
            .effects
            .at(MediaTime::ZERO);
        let size = |step: &MaskedEffect| match &step.effect {
            VideoEffect::SideBySide(members) => members.len(),
            VideoEffect::Catalog { .. }
            | VideoEffect::Lut { .. }
            | VideoEffect::Ripples { .. }
            | VideoEffect::Stencil(_) => 1,
        };
        shown.iter().map(size).collect()
    };
    let edit = |montage: &mut Montage, edit| {
        let project = &mut montage.project;
        project.edit_effect_folder(clip, folder, edit).unwrap();
    };
    assert_eq!(steps(&montage), [1, 1, 1]);
    edit(&mut montage, FolderEdit::Order(FolderOrder::SideBySide));
    assert_eq!(steps(&montage), [2, 1]);
    edit(&mut montage, FolderEdit::Switch { enabled: false });
    assert_eq!(steps(&montage), [1]);
}

/// Анимированная ручка доходит до движка дробными значениями, а соседний эффект с постоянными
/// ручками остаётся на своём месте цепочки. Звук считается тем же способом.
#[test]
fn animated_effect_knobs_reach_the_engine() {
    use crate::model::{creative::EffectKind, effects::BuiltInEffect, keyframe::KeyframeParameter};
    use crate::test_support::{engine_knob, knob};
    let mut montage = montage();
    let picture = montage.add(MediaKind::Video, range(1.0, 5.0), 0.0);
    let sound = montage.add(MediaKind::Audio, range(1.0, 5.0), 0.0);
    let mut animate = |clip, effect, key, (from, to)| {
        let kind = EffectKind::from(effect);
        let effect = montage.project.add_clip_effect(clip, kind).unwrap();
        for (at, value) in [(0.0, from), (4.0, to)] {
            let parameter = KeyframeParameter::Effect { effect, key };
            let project = &mut montage.project;
            project
                .set_clip_keyframe(clip, parameter, seconds(at), value)
                .unwrap();
        }
    };
    animate(
        picture,
        BuiltInEffect::GaussianBlur,
        knob("radius"),
        (0.0, 5.0),
    );
    animate(
        sound,
        BuiltInEffect::HighPass,
        knob("frequency"),
        (100.0, 300.0),
    );
    let vignette = EffectKind::from(BuiltInEffect::Vignette);
    montage.project.add_clip_effect(picture, vignette).unwrap();
    let timeline = montage.build();
    let at = to_media_time(seconds(2.0));
    let near = |actual: f64, expected: f64| assert!((actual - expected).abs() < 1e-3, "{actual}");
    let masked = timeline.visual_tracks[0].clips[0].effects.at(at);
    let shown: Vec<_> = masked.iter().map(|item| item.effect.clone()).collect();
    let [blur, vignette] = &shown[..] else {
        panic!("ожидались размытие и виньетка: {shown:?}");
    };
    near(engine_knob(blur, "radius").into(), 1.25);
    near(engine_knob(vignette, "strength").into(), 50.0);
    let heard = timeline.audio_clips[0].effects.at(at);
    let [AudioEffect::HighPass { frequency_hz }] = heard[..] else {
        panic!("ожидался срез низких: {heard:?}");
    };
    near(frequency_hz, 150.0);
}

#[test]
fn style_reaches_the_engine_in_its_units_and_follows_keyframes() {
    use crate::model::keyframe::StyleParameter;
    let mut montage = montage();
    let clip = montage.add(MediaKind::Video, range(0.0, 4.0), 0.0);
    let mut style = montage.project.clip(clip).unwrap().style().clone();
    style.pos_x = 120.0;
    montage
        .project
        .set_clip_style(clip, style, &Knowledge::default())
        .unwrap();
    for (at, opacity) in [(0.0, 0.0), (2.0, 100.0)] {
        montage
            .project
            .set_clip_keyframe(clip, StyleParameter::Opacity.into(), seconds(at), opacity)
            .unwrap();
    }
    let timeline = montage.build();
    let style = &timeline.visual_tracks[0].clips[0].style;
    let middle = style.visual_at(to_media_time(seconds(1.0)).into());
    assert!((middle.opacity - 0.5).abs() < 1e-3, "{}", middle.opacity);
    assert_eq!(middle.offset_x, 120.0);
}

/// Движок ведёт клип по дуге, а не по прямой, и растит его от точки вращения.
#[test]
fn the_picture_flies_along_its_path_and_grows_from_its_pivot() {
    use crate::model::keyframe::{Bend, StyleParameter};
    use crate::model::mask::MaskVector;
    let mut montage = montage();
    let clip = montage.add(MediaKind::Video, range(0.0, 4.0), 0.0);
    let project = &mut montage.project;
    for (at, x, y) in [(0.0, -400.0, 0.0), (2.0, 0.0, -300.0), (4.0, 400.0, 0.0)] {
        let place = MaskVector::new(x, y);
        project
            .set_clip_path_point(clip, seconds(at), place, Bend::Smooth)
            .unwrap();
    }
    let offset_at = |montage: &Montage, at: f64| {
        let timeline = montage.build();
        let look = &timeline.visual_tracks[0].clips[0].style;
        let look = look.visual_at(to_media_time(seconds(at)).into());
        (look.offset_x, look.offset_y)
    };
    let (across, up) = offset_at(&montage, 1.0);
    assert!(
        across < -150.0 && up < -165.0,
        "дуга выше прямой: {across}, {up}"
    );
    assert!((offset_at(&montage, 2.0).1 + 300.0).abs() < 0.01);

    // Низ кадра стоит на месте, а середина поднимается: клип вырос вдвое от нижнего края.
    let foot = MaskVector::new(0.0, 540.0);
    let project = &mut montage.project;
    project.set_clip_pivot(clip, foot, seconds(2.0)).unwrap();
    assert!((offset_at(&montage, 2.0).1 + 300.0).abs() < 0.01);
    let project = &mut montage.project;
    project
        .set_clip_keyframe(clip, StyleParameter::Scale.into(), seconds(2.0), 200.0)
        .unwrap();
    assert!((offset_at(&montage, 2.0).1 + 840.0).abs() < 0.01);
}

#[test]
fn transition_is_centred_on_the_cut_and_overlaps_the_sound() {
    let mut montage = montage();
    for stream in [MediaKind::Video, MediaKind::Audio] {
        let first = montage.add(stream, range(0.0, 2.0), 5.0);
        let second = montage.add(stream, range(2.0, 4.0), 20.0);
        montage
            .project
            .add_transition(
                crate::test_support::cut(first, second),
                seconds(0.5),
                crate::test_support::transition("cross_dissolve"),
            )
            .unwrap();
    }
    let timeline = montage.build();
    let transition = &timeline.visual_tracks[0].transitions[0];
    assert_eq!(transition.range, to_media_range(range(1.75, 2.25)));
    let [first, second] = &timeline.audio_clips[..] else {
        panic!("ожидались два звуковых клипа");
    };
    assert_eq!(first.range, to_media_range(range(0.0, 2.25)));
    assert_eq!(first.fade_out, to_media_time(seconds(0.5)));
    assert_eq!(second.range, to_media_range(range(1.75, 4.0)));
    assert_eq!(second.fade_in, to_media_time(seconds(0.5)));
    assert_eq!(second.segment.source_start, to_media_time(seconds(19.75)));
}

#[test]
fn sound_without_spare_material_does_not_read_before_the_file() {
    let mut montage = montage();
    let first = montage.add(MediaKind::Audio, range(0.0, 2.0), 0.0);
    let second = montage.add(MediaKind::Audio, range(2.0, 4.0), 0.1);
    montage
        .project
        .add_transition(
            crate::test_support::cut(first, second),
            seconds(0.5),
            crate::test_support::transition("cross_dissolve"),
        )
        .unwrap();
    let timeline = montage.build();
    assert_eq!(
        timeline.audio_clips[1].segment.source_start,
        MediaTime::ZERO
    );
    assert_eq!(
        timeline.audio_clips[1].range.start,
        to_media_time(seconds(1.9))
    );
}

#[test]
fn reversed_frozen_disabled_and_faded_clips_reach_the_engine() {
    let mut montage = montage();
    let clip = montage.add(MediaKind::Video, range(2.0, 6.0), 10.0);
    let project = &mut montage.project;
    let start = project.clip(clip).unwrap().start();
    let at = |offset: f64| Time::from_ticks(start.ticks() + seconds(offset).ticks());
    project
        .edit_clip_motion(
            clip,
            MotionEdit::Stretch {
                edge: Edge::In,
                length: seconds(1.0),
            },
        )
        .unwrap();
    project
        .set_clips_reversed(&[clip], true, LinkPolicy::IgnoreLinks)
        .unwrap();
    let material = project.clip(clip).unwrap().source_range();
    let shown = |montage: &Montage, offset: f64| {
        let timeline = montage.build();
        let built = &timeline.visual_tracks[0].clips[0];
        let VisualContent::Media(segment) = &built.content else {
            panic!("ожидался файл");
        };
        let style = built.style.visual_at(to_media_time(at(offset)).into());
        let source = segment.source_time(to_media_time(seconds(offset)));
        (source.ticks(), style.opacity)
    };
    // Обратный клип начинается с последнего мгновения своего материала.
    assert_eq!(shown(&montage, 0.0), (material.end().ticks() - 1, 0.0));
    let (source, opacity) = shown(&montage, 0.5);
    assert_eq!(source, material.end().ticks() - seconds(0.5).ticks() - 1);
    assert_eq!(opacity, 0.5);
    assert_eq!(shown(&montage, 1.5).1, 1.0);

    let links = LinkPolicy::IgnoreLinks;
    montage
        .project
        .set_clips_enabled(&[clip], false, links)
        .unwrap();
    let drawn = &montage.build().visual_tracks[0].clips;
    assert!(drawn.is_empty(), "выключенный клип остался в кадре");
}

#[test]
fn sound_fades_unless_a_transition_already_does_it_and_stills_are_silent() {
    let mut montage = montage();
    let left = montage.add(MediaKind::Audio, range(0.0, 4.0), 10.0);
    let right = montage.add(MediaKind::Audio, range(4.0, 8.0), 20.0);
    let project = &mut montage.project;
    for clip in [left, right] {
        let fades = ClipFades::new(seconds(1.0), seconds(0.5));
        project.set_clip_fades(clip, fades).unwrap();
    }
    let kind = crate::test_support::transition("cross_dissolve");
    project
        .add_transition(crate::test_support::cut(left, right), seconds(2.0), kind)
        .unwrap();
    let fades: Vec<_> = montage
        .build()
        .audio_clips
        .iter()
        .map(|clip| (clip.fade_in.as_secs_f64(), clip.fade_out.as_secs_f64()))
        .collect();
    assert_eq!(fades, [(1.0, 2.0), (2.0, 0.5)]);

    montage
        .project
        .set_clips_enabled(&[right], false, LinkPolicy::IgnoreLinks)
        .unwrap();
    assert_eq!(montage.build().audio_clips.len(), 1);
}

#[test]
fn layers_reach_the_engine_above_what_they_change() {
    use crate::model::{creative::EffectKind, effects::BuiltInEffect};
    let mut montage = montage();
    montage.add(MediaKind::Video, range(0.0, 4.0), 0.0);
    let sound = montage.add(MediaKind::Audio, range(0.0, 4.0), 0.0);
    let project = &mut montage.project;
    let mut add = |stream, effect| {
        let place = project.layer_place(stream, range(1.0, 3.0), None).unwrap();
        let effect = EffectKind::from(effect);
        let layer = project.insert_effect_layer(effect, range(1.0, 3.0), place);
        layer.unwrap().main.clip
    };
    let picture = add(MediaKind::Video, BuiltInEffect::GaussianBlur);
    let voice = add(MediaKind::Audio, BuiltInEffect::LowPass);

    let timeline = montage.build();
    let [_, above] = &timeline.visual_tracks[..] else {
        panic!("слой должен лежать на своей дорожке");
    };
    assert_eq!(above.clips[0].id, picture.value());
    assert!(matches!(above.clips[0].content, VisualContent::Adjustment));
    assert_eq!(above.clips[0].effects.at(MediaTime::ZERO).len(), 1);

    let ([clip], [layer]) = (&timeline.audio_clips[..], &timeline.audio_layers[..]) else {
        panic!("один звук и один слой");
    };
    assert_eq!((clip.id, layer.id), (sound.value(), voice.value()));
    assert!(layer.height > clip.height);
    assert_eq!(layer.effects.at(MediaTime::ZERO).len(), 1);

    let mut disabled = montage;
    disabled
        .project
        .set_clips_enabled(&[picture, voice], false, LinkPolicy::IgnoreLinks)
        .unwrap();
    assert!(disabled.build().audio_layers.is_empty());
}

/// Маски и режим доходят до движка: из процентов в доли, в порядке списка и с анимацией.
#[test]
fn masks_and_blending_reach_the_engine() {
    use crate::model::{
        blend::BlendMode as Blend,
        creative::EffectKind,
        effects::BuiltInEffect,
        ids::MaskId,
        keyframe::KeyframeParameter,
        mask::{MaskOwner, MaskParameter, MaskShape as Shape, MaskTemplate},
        project::{Clip, MaskEdit},
    };
    let mut montage = montage();
    let id = montage.add(MediaKind::Video, range(0.0, 4.0), 0.0);
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    let effect = montage.project.add_clip_effect(id, blur).unwrap();
    let mut style = montage.project.clip(id).unwrap().style().clone();
    style.blend = Blend::Screen;
    montage
        .project
        .set_clip_style(id, style, &Knowledge::default())
        .unwrap();
    for (owner, shape) in [
        (MaskOwner::Clip, Shape::Rectangle),
        (MaskOwner::Effect(effect), Shape::Ellipse),
    ] {
        let template = MaskTemplate::centered(shape, (1000.0, 500.0));
        let edit = MaskEdit::Add { owner, template };
        montage.project.edit_clip_mask(id, edit).unwrap();
    }
    let first = |clip: &Clip, owner| -> MaskId { clip.masks_of(owner).unwrap().masks()[0].id() };
    let mask = first(montage.project.clip(id).unwrap(), MaskOwner::Clip);
    let edit = MaskEdit::Values {
        mask,
        values: vec![
            (MaskParameter::Opacity, 40.0),
            (MaskParameter::Roundness, 25.0),
        ],
    };
    montage.project.edit_clip_mask(id, edit).unwrap();
    let on_effect = first(montage.project.clip(id).unwrap(), MaskOwner::Effect(effect));
    let parameter = KeyframeParameter::Mask {
        mask: on_effect,
        parameter: MaskParameter::Feather,
    };
    for (at, value) in [(0.0, 0.0), (4.0, 80.0)] {
        let project = &mut montage.project;
        project
            .set_clip_keyframe(id, parameter, seconds(at), value)
            .unwrap();
    }
    let timeline = montage.build();
    let clip = &timeline.visual_tracks[0].clips[0];
    assert_eq!(clip.blend, BlendMode::Screen);
    let at = to_media_time(seconds(1.0));
    let own = clip.masks.at(at);
    assert_eq!(own.len(), 1);
    assert!((own[0].opacity - 0.4).abs() < 1e-6);
    let expected = MaskShape::Rectangle {
        size: [500.0, 250.0],
        roundness: 0.25,
    };
    assert_eq!(own[0].shape, expected);
    let effects = clip.effects.at(at);
    assert_eq!(
        effects[0].masks[0].shape,
        MaskShape::Ellipse { size: [250.0; 2] }
    );
    assert!((effects[0].masks[0].feather - 20.0).abs() < 1e-3);
}

fn nested(clip: &VisualClip) -> &Arc<Timeline> {
    let VisualContent::Media(MediaSegment {
        material: Material::Montage(inner),
        ..
    }) = &clip.content
    else {
        panic!("ожидался составной клип")
    };
    inner
}

/// Содержимое составного клипа доходит до движка целиком, а копии делят одну сборку.
#[test]
fn a_compound_becomes_a_montage_inside_a_clip() {
    let mut montage = montage();
    let picture = montage.add(MediaKind::Video, range(0.0, 2.0), 1.0);
    let sound = montage.add(MediaKind::Audio, range(0.0, 2.0), 1.0);
    let folded = montage
        .project
        .fold_into_compound(&[picture, sound], LinkPolicy::IgnoreLinks)
        .unwrap();
    let compound = montage.project.compound(folded.compound).unwrap().clone();
    let copy = ClipSpec::compound(&compound, seconds(5.0)).unwrap();
    montage
        .project
        .add_clip(montage.video, copy.with_stream(MediaKind::Video))
        .unwrap();
    let timeline = montage.build();
    let clips: Vec<_> = timeline
        .visual_tracks
        .iter()
        .flat_map(|track| &track.clips)
        .collect();
    let [first, second] = clips[..] else {
        panic!("ожидались две копии")
    };
    assert!(Arc::ptr_eq(nested(first), nested(second)));
    let inner = nested(first);
    assert_eq!(inner.duration, MediaTime::from_secs_f64(2.0));
    assert_eq!(inner.visual_tracks[0].clips[0].id, picture.value());
    let [heard] = &timeline.audio_clips[..] else {
        panic!("ожидался один общий звук")
    };
    let Material::Montage(sounding) = &heard.segment.material else {
        panic!("ожидался звук составного клипа")
    };
    assert_eq!(sounding.audio_clips[0].id, sound.value());

    // Файл пропал: составной клип остаётся, пустеет только его содержимое.
    let offline = montage.build_offline(&HashSet::from([montage.media]));
    let hole = nested(&offline.visual_tracks[0].clips[0]);
    assert!(matches!(
        hole.visual_tracks[0].clips[0].content,
        VisualContent::Missing
    ));
}

/// Проигрыватель показывает открытый монтаж и замечает правку внутри вложенного.
#[test]
fn the_plan_follows_the_open_sequence_and_its_inside() {
    let mut montage = montage();
    let picture = montage.add(MediaKind::Video, range(1.0, 3.0), 0.0);
    let folded = montage
        .project
        .fold_into_compound(&[picture], LinkPolicy::IgnoreLinks)
        .unwrap();
    let outside = PlaybackPlan::snapshot(&montage.project).unwrap();
    let shown = HashSet::from([montage.media]);
    assert!(outside.shows_any_of(&shown, seconds(1.5)));
    assert!(!outside.shows_any_of(&shown, seconds(0.5)));

    let inside = SequenceId::Compound(folded.compound);
    montage.project.enter_sequence(inside).unwrap();
    let opened = PlaybackPlan::snapshot(&montage.project).unwrap();
    assert_eq!(opened.duration(), seconds(2.0));
    assert!(!opened.has_same_playback_as(&outside));
    montage
        .project
        .set_track_state(
            montage.project.tracks()[0].id(),
            TrackState::Visibility(false),
        )
        .unwrap();
    montage.project.enter_sequence(SequenceId::Root).unwrap();
    let hidden = PlaybackPlan::snapshot(&montage.project).unwrap();
    assert!(!hidden.has_same_playback_as(&outside));
    assert!(!hidden.shows_any_of(&shown, seconds(1.5)));
}

/// Клип с меняющейся скоростью показывает в движке те же моменты файла, что и в документе:
/// вперёд, назад, внутри и чуть за краями, куда заглядывают переходы.
#[test]
fn a_speed_curve_reaches_the_engine_moment_by_moment() {
    use crate::model::speed_curve::{Focus, FrameFill, SoundPitch, SpeedPreset, SpeedRendering};
    use media_engine::timeline::{FrameFill as EngineFill, Pitch};
    for reversed in [false, true] {
        let mut montage = montage();
        let picture = montage.add(MediaKind::Video, range(3.0, 7.0), 2.0);
        let sound = montage.add(MediaKind::Audio, range(3.0, 7.0), 2.0);
        for clip in [picture, sound] {
            let project = &mut montage.project;
            let links = crate::model::project::LinkPolicy::IgnoreLinks;
            project
                .set_clips_reversed(&[clip], reversed, links)
                .unwrap();
            let material = project.clip(clip).unwrap().source_range();
            let curve = SpeedPreset::SpeedRamp.curve(
                material,
                project.clip(clip).unwrap().motion(),
                Focus::At(0.4),
            );
            project.set_clip_speed(clip, curve).unwrap();
            let rendering = SpeedRendering {
                pitch: SoundPitch::FollowSpeed,
                frames: FrameFill::Blend,
            };
            project.set_clip_speed_rendering(clip, rendering).unwrap();
        }
        let timeline = montage.build();
        let built = &timeline.visual_tracks[0].clips[0];
        let VisualContent::Media(shown) = &built.content else {
            panic!("ожидался файл");
        };
        let heard = &timeline.audio_clips[0];
        assert_eq!(shown.frames, EngineFill::Blend);
        assert_eq!(heard.segment.pitch, Pitch::FollowSpeed);
        for (id, start, segment) in [
            (picture, built.range.start, shown),
            (sound, heard.range.start, &heard.segment),
        ] {
            let clip = montage.project.clip(id).unwrap();
            for step in -20..=220 {
                let at = clip.start().as_secs_f64()
                    + clip.duration().as_secs_f64() * f64::from(step) / 200.0;
                let expected = clip.source_time_at(seconds(at)).as_secs_f64();
                let local = to_media_time(seconds(at)).ticks() - start.ticks();
                let local = media_engine::time::MediaTime::from_ticks(local);
                let source = segment.source_time(local).as_secs_f64();
                assert!(
                    (source - expected).abs() < 2e-5,
                    "{reversed} {step}: {source} вместо {expected}"
                );
            }
        }
    }
}

/// Эффект, который движется сам, после разреза и обрезки продолжает с того же места: время
/// шейдера на каждом кадре монтажа прежнее. Файл проекта это помнит.
#[test]
fn cutting_a_clip_does_not_restart_its_effects() {
    use media_engine::effect_cost::EffectCost;
    let effect = crate::test_support::sample_effect();
    let mut permits = EffectPermits::default();
    let fingerprint = effect.settings().unwrap().effect().fingerprint();
    permits.allow(fingerprint, EffectCost::BUILT_IN);
    let mut montage = montage();
    let clip = montage.add(MediaKind::Video, range(1.0, 5.0), 0.0);
    montage.project.add_clip_effect(clip, effect).unwrap();
    // Сколько секунд идёт эффект на месте `at` монтажа.
    let clock = |project: &Project, at: f64| {
        let plan = PlaybackPlan::snapshot(project).unwrap();
        let timeline = build_timeline(
            &plan,
            &HashSet::new(),
            &SoundAutomation::default(),
            &shelf(),
            &permits,
        );
        let at = to_media_time(seconds(at));
        let mut clips = timeline.visual_tracks.iter().flat_map(|track| &track.clips);
        let shown = clips.find(|clip| clip.range.contains(at)).unwrap();
        let effects = shown.effects.at(at);
        let VideoEffect::Catalog { head_start, .. } = effects[0].effect else {
            panic!("{effects:?}");
        };
        (at.saturating_sub(shown.range.start).ticks() + head_start.ticks()) as f64
            / TICKS_PER_SECOND as f64
    };
    assert_eq!(clock(&montage.project, 4.0), 3.0);
    let right = montage.project.split_clip(clip, seconds(3.0)).unwrap();
    assert_eq!(clock(&montage.project, 2.0), 1.0);
    assert_eq!(clock(&montage.project, 4.0), 3.0);

    let saved = crate::project_file::encode(&montage.project).unwrap();
    let opened = crate::project_file::decode(&saved).unwrap();
    assert_eq!(clock(&opened, 4.0), 3.0);

    // Половину обрезали слева и вернули обратно.
    for start in [3.5, 3.0] {
        let edge = crate::model::project::ClipEdge::Start;
        let project = &mut montage.project;
        project.trim_clip(right, edge, seconds(start)).unwrap();
        assert_eq!(clock(&montage.project, 4.0), 3.0, "{start}");
    }
}

/// Графика со своим кадром рисуется в нём, а не в кадре проекта.
#[test]
fn a_compound_with_its_own_frame_is_drawn_in_it() {
    let mut montage = montage();
    let picture = montage.add(MediaKind::Video, range(0.0, 2.0), 1.0);
    let folded = montage
        .project
        .fold_into_compound(&[picture], LinkPolicy::IgnoreLinks)
        .unwrap();
    let own = FrameSize::new(800, 600).unwrap();
    let outer = montage.build().canvas;
    montage.project.set_frame_inside(folded.compound, own);
    let timeline = montage.build();
    assert_eq!(timeline.canvas, outer);
    let inner = nested(&timeline.visual_tracks[0].clips[0]);
    for frame in [inner.canvas, inner.material_frame] {
        assert_eq!((frame.width, frame.height), (800, 600));
    }
}
