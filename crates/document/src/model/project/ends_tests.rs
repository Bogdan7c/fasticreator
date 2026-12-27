use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    keyframe::{KeyframeParameter, StyleParameter},
    media::{MediaSourceSpec, MediaStreams},
    project::{ClipSpec, LinkPolicy, Speed, TrackKind},
    text::TextParameter,
    time::TimeRange,
};

const SCALE: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Scale);
const SIZE: KeyframeParameter = KeyframeParameter::Text(TextParameter::Size);

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

/// Титр со второй секунды по седьмую.
fn title() -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let spec = ClipSpec::text("title", "Раз", range(2.0, 7.0));
    let clip = project.add_clip(track, spec).unwrap();
    (project, clip)
}

fn picture(is_still: bool) -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams::only(MediaKind::Video);
    let source = MediaSourceSpec::new("film", streams, seconds(30.0));
    let source = if is_still {
        source.into_still_image()
    } else {
        source
    };
    let source = project.add_source(source).unwrap();
    let track = project.add_track(TrackKind::Video, "V1");
    let spec = ClipSpec::media("film", source, range(2.0, 7.0), seconds(5.0), Speed::NORMAL);
    let clip = project.add_clip(track, spec).unwrap();
    (project, clip)
}

fn key(project: &mut Project, clip: ClipId, parameter: KeyframeParameter, at: &[f64]) {
    for (index, at) in at.iter().enumerate() {
        let value = 50.0 + index as f32 * 10.0;
        project
            .set_clip_keyframe(clip, parameter, seconds(*at), value)
            .unwrap();
    }
}

/// Моменты ключей от начала клипа, с точностью до миллисекунды.
fn moments(project: &Project, clip: ClipId, parameter: KeyframeParameter) -> Vec<f64> {
    let track = project.clip(clip).unwrap().keyframe_track(parameter);
    let keys = track.unwrap().keys().into_iter();
    keys.map(|key| (key.at.as_secs_f64() * 1000.0).round() / 1000.0)
        .collect()
}

fn trim(project: &mut Project, clip: ClipId, edge: ClipEdge, at: f64) {
    project.trim_clip(clip, edge, seconds(at)).unwrap();
}

#[test]
fn a_longer_title_keeps_the_speed_of_its_entrance_and_exit() {
    let (mut project, clip) = title();
    key(&mut project, clip, SCALE, &[0.0, 0.5, 4.5, 5.0]);
    key(&mut project, clip, SIZE, &[0.2, 4.8]);
    trim(&mut project, clip, ClipEdge::End, 12.0);
    assert_eq!(moments(&project, clip, SCALE), [0.0, 0.5, 9.5, 10.0]);
    assert_eq!(moments(&project, clip, SIZE), [0.2, 9.8]);
    // Начало клипа ушло влево: появление ушло вместе с ним, уход остался у конца.
    trim(&mut project, clip, ClipEdge::Start, 0.0);
    assert_eq!(moments(&project, clip, SCALE), [0.0, 0.5, 11.5, 12.0]);
    trim(&mut project, clip, ClipEdge::End, 3.0);
    assert_eq!(moments(&project, clip, SCALE), [0.0, 0.5, 2.5, 3.0]);
}

/// Наезд на фото от края до края идёт от края до края и у клипа другой длины.
#[test]
fn a_slow_push_in_covers_the_whole_photo_again() {
    let (mut project, clip) = picture(true);
    key(&mut project, clip, SCALE, &[0.0, 5.0]);
    trim(&mut project, clip, ClipEdge::End, 11.0);
    assert_eq!(moments(&project, clip, SCALE), [0.0, 9.0]);
}

#[test]
fn an_entrance_alone_stays_at_the_start() {
    let (mut project, clip) = title();
    key(&mut project, clip, SCALE, &[0.0, 1.0]);
    trim(&mut project, clip, ClipEdge::End, 10.0);
    assert_eq!(moments(&project, clip, SCALE), [0.0, 1.0]);
    let (mut project, clip) = title();
    key(&mut project, clip, SCALE, &[4.0, 5.0]);
    trim(&mut project, clip, ClipEdge::End, 10.0);
    assert_eq!(moments(&project, clip, SCALE), [7.0, 8.0]);
}

/// Клип короче появления и ухода: оба ужались одинаково, ни один ключ не потерян.
#[test]
fn a_short_clip_squeezes_both_ends_alike() {
    let (mut project, clip) = title();
    key(&mut project, clip, SCALE, &[0.0, 1.0, 4.0, 5.0]);
    trim(&mut project, clip, ClipEdge::End, 3.0);
    let squeezed = moments(&project, clip, SCALE);
    assert_eq!(squeezed, [0.0, 0.5, 1.0]);
}

/// У съёмки движение привязано к тому, что снято, и ключи стоят на своих кадрах.
#[test]
fn keys_of_footage_stay_on_their_frames() {
    let (mut project, clip) = picture(false);
    key(&mut project, clip, SCALE, &[0.0, 0.5, 4.5, 5.0]);
    trim(&mut project, clip, ClipEdge::End, 10.0);
    assert_eq!(moments(&project, clip, SCALE), [0.0, 0.5, 4.5, 5.0]);
    // Одному клипу можно велеть иначе, и всем разом тоже.
    project
        .set_clip_ends(clip, ClipEnds::Kept(EndMarks::Auto))
        .unwrap();
    trim(&mut project, clip, ClipEdge::End, 11.0);
    assert_eq!(moments(&project, clip, SCALE), [0.0, 0.5, 5.5, 6.0]);
    let (mut project, clip) = picture(false);
    let settings = project.settings().with_keep_ends(KeepEnds::Everything);
    project.set_settings(settings);
    key(&mut project, clip, SCALE, &[0.0, 0.5, 4.5, 5.0]);
    trim(&mut project, clip, ClipEdge::End, 10.0);
    assert_eq!(moments(&project, clip, SCALE), [0.0, 0.5, 7.5, 8.0]);
}

#[test]
fn a_loose_title_and_the_never_habit_leave_the_keys_alone() {
    for by_setting in [false, true] {
        let (mut project, clip) = title();
        key(&mut project, clip, SCALE, &[0.0, 0.5, 4.5, 5.0]);
        if by_setting {
            let settings = project.settings().with_keep_ends(KeepEnds::Nothing);
            project.set_settings(settings);
        } else {
            project.set_clip_ends(clip, ClipEnds::Loose).unwrap();
        }
        trim(&mut project, clip, ClipEdge::End, 9.0);
        assert_eq!(moments(&project, clip, SCALE), [0.0, 0.5, 4.5, 5.0]);
    }
}

/// Движение, записанное рукой, идёт подряд: спокойной середины нет, и рвать его негде.
#[test]
fn an_even_row_of_keys_has_no_calm_middle() {
    let (mut project, clip) = title();
    let row = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
    key(&mut project, clip, SCALE, &row);
    assert_eq!(
        project
            .clip(clip)
            .unwrap()
            .kept_ends(KeepEnds::Graphics, Picture::Other),
        None
    );
    trim(&mut project, clip, ClipEdge::End, 9.0);
    assert_eq!(moments(&project, clip, SCALE), row);
}

/// Отметки, поставленные рукой: середина между ними тянется вместе с клипом.
#[test]
fn placed_marks_stretch_the_middle() {
    let (mut project, clip) = title();
    key(&mut project, clip, SCALE, &[0.5, 2.5, 4.5]);
    let lengths = EndLengths {
        entrance: seconds(1.0),
        exit: seconds(1.0),
    };
    let ends = ClipEnds::Kept(EndMarks::Placed(lengths));
    project.set_clip_ends(clip, ends).unwrap();
    trim(&mut project, clip, ClipEdge::End, 12.0);
    assert_eq!(moments(&project, clip, SCALE), [0.5, 5.0, 9.5]);
    assert_eq!(project.clip(clip).unwrap().ends(), ends);
    let right = project
        .split_clips(&[clip], seconds(7.0), LinkPolicy::IgnoreLinks)
        .unwrap()[0];
    let marks = |clip| {
        project
            .clip(clip)
            .unwrap()
            .kept_ends(KeepEnds::Graphics, Picture::Other)
    };
    let at = |entrance, exit| {
        Some(EndLengths {
            entrance: seconds(entrance),
            exit: seconds(exit),
        })
    };
    assert_eq!((marks(clip), marks(right)), (at(1.0, 0.0), at(0.0, 1.0)));
}

/// Рука увела край и вернула, не отпуская: каждый кадр жеста считается от начала, и ключи прежние.
/// А ключи масок и эффектов держатся за те же края, что и вид.
#[test]
fn masks_and_effects_share_the_ends() {
    use crate::model::{
        effects::BuiltInEffect,
        mask::{MaskOwner, MaskParameter, MaskShape, MaskTemplate},
        project::MaskEdit,
    };
    let (mut project, clip) = picture(true);
    let effect = project
        .add_clip_effect(clip, BuiltInEffect::GaussianBlur.into())
        .unwrap();
    let template = MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0));
    let owner = MaskOwner::Clip;
    project
        .edit_clip_mask(
            clip,
            MaskEdit::Add { owner, template },
            &Knowledge::default(),
        )
        .unwrap();
    let mask = project.clip(clip).unwrap().masks().masks()[0].id();
    let feather = KeyframeParameter::Mask {
        mask,
        parameter: MaskParameter::Feather,
    };
    let radius = KeyframeParameter::Effect {
        effect,
        key: crate::test_support::knob("radius"),
    };
    for parameter in [feather, radius] {
        key(&mut project, clip, parameter, &[0.0, 0.5, 4.5, 5.0]);
    }
    trim(&mut project, clip, ClipEdge::End, 12.0);
    for parameter in [feather, radius] {
        assert_eq!(moments(&project, clip, parameter), [0.0, 0.5, 9.5, 10.0]);
    }
    project.clip(clip).unwrap().validate_animation().unwrap();
}
