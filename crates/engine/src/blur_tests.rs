//! Смаз движения от документа до готового кадра.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    ids::ClipId,
    keyframe::StyleParameter,
    motion::{Edge, MotionKind, MovePreset, Subject},
    motion_blur::{BlurSamples, ClipBlur, MotionBlur, ShutterAngle},
    project::MotionEdit,
};
use crate::test_support::DirectEdits;
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{Pixels, gpu, read_pixels},
};

fn shutters(timeline: &Timeline) -> Vec<Option<LayerShutter>> {
    let clips = timeline.visual_tracks.iter().flat_map(|track| &track.clips);
    clips.map(|clip| clip.shutter).collect()
}

fn grow(montage: &mut Montage, clip: ClipId) {
    for (at, value) in [(1.0, 40.0), (1.2, 100.0)] {
        montage
            .project
            .set_clip_keyframe(clip, StyleParameter::Scale.into(), seconds(at), value)
            .unwrap();
    }
}

#[test]
fn the_shutter_comes_from_the_project_or_from_the_clip_itself() {
    let mut montage = montage();
    let clip = montage.add(MediaKind::Video, range(0.0, 4.0), 0.0);
    // Стоящему клипу затвор не нужен: движок не тратит на него ни одного лишнего вопроса.
    assert_eq!(shutters(&montage.build()), [None]);
    grow(&mut montage, clip);
    let usual = LayerShutter {
        share: 0.5,
        most_samples: 96,
    };
    assert_eq!(shutters(&montage.build()), [Some(usual)]);

    let settings = montage.project.settings().with_motion_blur(MotionBlur {
        enabled: false,
        angle: ShutterAngle::new(360),
        samples: BlurSamples::new(20),
    });
    let before = PlaybackPlan::snapshot(&montage.project).unwrap();
    montage.project.set_settings(settings);
    let after = PlaybackPlan::snapshot(&montage.project).unwrap();
    assert!(!before.has_same_playback_as(&after));
    assert_eq!(shutters(&montage.build()), [None]);

    let own = ClipBlur::Own(ShutterAngle::new(90));
    montage.project.set_clips_blur(&[clip], own).unwrap();
    let own = PlaybackPlan::snapshot(&montage.project).unwrap();
    assert!(!after.has_same_playback_as(&own));
    let expected = LayerShutter {
        share: 0.25,
        most_samples: 20,
    };
    assert_eq!(shutters(&montage.build()), [Some(expected)]);
}

const FRAME: PixelSize = PixelSize {
    width: 640,
    height: 360,
};

fn shoot(montage: &Montage, at: f64) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let at = to_media_time(seconds(at));
    let frame = renderer.render(&montage.build(), at, FRAME).unwrap();
    assert_eq!(frame.issues, []);
    read_pixels(&frame)
}

/// На сколько отличаются половины кадра: верхняя и нижняя.
fn halves(one: &Pixels, other: &Pixels) -> [u32; 2] {
    let (one, other) = (one.tight(), other.tight());
    let middle = one.len() / 2;
    [0..middle, middle..one.len()].map(|half| {
        let pairs = one[half.clone()].iter().zip(&other[half]);
        pairs.map(|(a, b)| u32::from(a.abs_diff(*b))).sum()
    })
}

/// Быстрый Slide смазан, а титр, который стоит рядом, остаётся резким до последнего бита.
#[test]
fn a_fast_slide_is_blurred_and_a_standing_title_is_sharp() {
    let mut montage = montage();
    let mut title = |text: &str, height: f32| {
        let track = montage.project.add_track(TrackKind::Text, text);
        let spec = ClipSpec::text(text, text, range(0.0, 3.0));
        let clip = montage.project.add_clip(track, spec).unwrap();
        let mut style = montage.project.clip(clip).unwrap().style().clone();
        style.pos_y = height;
        montage
            .project
            .set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
        clip
    };
    let (flying, _standing) = (title("FLYING", -270.0), title("STANDING", 270.0));
    let mut movement = MovePreset::Slide.movement(Subject::Letters);
    (movement.pose.x, movement.duration) = (-600.0, seconds(0.2));
    let slide = MotionKind::Move {
        edge: Edge::In,
        movement,
    };
    montage
        .project
        .edit_clip_motion(flying, MotionEdit::Add(slide))
        .unwrap();
    let shots = |montage: &Montage| [0.1, 2.0].map(|at| shoot(montage, at));
    let blurred = shots(&montage);
    let all = montage.project.settings().motion_blur();
    let off = MotionBlur {
        enabled: false,
        ..all
    };
    let settings = montage.project.settings().with_motion_blur(off);
    montage.project.set_settings(settings);
    let sharp = shots(&montage);
    let [flight, stand] = halves(&blurred[0], &sharp[0]);
    assert!(
        flight > 20_000,
        "летящий титр не смазан: {flight}, стоящий: {stand}"
    );
    assert_eq!(stand, 0);
    // Титр долетел: оба стоят, и смаза нет нигде.
    assert_eq!(halves(&blurred[1], &sharp[1]), [0, 0]);
}
