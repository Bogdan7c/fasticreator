use super::*;
use crate::model::{keyframe::KeyframeTrack, settings::FrameSize};
use property::Span;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

#[test]
fn every_knob_keeps_what_is_written_and_respects_its_limits() {
    for parameter in TextParameter::ALL {
        let Span { least, most } = parameter.described().limits();
        let mut style = TextStyle::default();
        for value in [least, most, least + (most - least) * 0.4] {
            parameter.write(&mut style, value);
            let read = parameter.read(&style);
            // Непрозрачность хранится в одном байте цвета.
            assert!(
                (read - value).abs() <= 0.21,
                "{parameter:?}: {read} != {value}"
            );
        }
        parameter.write(&mut style, most + 1000.0);
        assert_eq!(parameter.read(&style), most, "{parameter:?}");
        assert_eq!(TextParameter::from_key(parameter.key()), Some(parameter));
        let mut others = TextParameter::ALL
            .into_iter()
            .filter(|other| *other != parameter);
        let untouched = TextStyle::default();
        assert!(others.all(|other| other.read(&style) == other.read(&untouched)));
    }
}

#[test]
fn a_new_title_is_sized_by_the_short_side_of_the_frame() {
    let size = |width, height| {
        let frame = FrameSize::new(width, height).unwrap();
        TextPresentation::title()
            .fitted_to(frame)
            .style()
            .format
            .size
    };
    assert_eq!(size(1920, 1080), 108.0);
    assert_eq!(size(1080, 1920), 108.0);
}

#[test]
fn animated_knobs_change_only_the_shown_style() {
    let mut track = KeyframeTrack::default();
    track.upsert(seconds(0.0), 40.0).unwrap();
    track.upsert(seconds(2.0), 80.0).unwrap();
    let title = TextPresentation::title()
        .with_keyframes(TextKeyframes::from_tracks([(TextParameter::Size, track)]));
    assert_eq!(title.style_at(seconds(1.0)).format.size, 60.0);
    assert_eq!(title.style().format.size, 48.0);
}

#[test]
fn a_knob_of_a_switched_off_layer_is_not_listed_as_animated() {
    let mut track = KeyframeTrack::default();
    track.upsert(seconds(0.0), 4.0).unwrap();
    let mut title = TextPresentation::title().with_keyframes(TextKeyframes::from_tracks([(
        TextParameter::OutlineWidth,
        track,
    )]));
    assert_eq!(title.animated_parameters().count(), 0);
    let on = TextEdit::Switch {
        layer: TextLayer::Outline,
        on: true,
    };
    title.edit(&mut String::new(), on).unwrap();
    assert_eq!(title.animated_parameters().count(), 1);
}

#[test]
fn a_part_forgets_what_no_longer_differs_from_the_title() {
    let mut title = TextPresentation::title();
    let mut text = "один два".to_owned();
    let color = |color| TextEdit::PartColor { range: 0..8, color };
    title
        .edit(&mut text, color(TextColor::rgba(1, 2, 3, 255)))
        .unwrap();
    assert_eq!(title.parts().as_slice().len(), 1);
    title.edit(&mut text, color(TextColor::WHITE)).unwrap();
    assert!(title.parts().as_slice().is_empty());
}

#[test]
fn an_edit_outside_the_text_changes_nothing() {
    let mut title = TextPresentation::title();
    let mut text = "Да".to_owned();
    let before = title.clone();
    for range in [0..1, 2..9, 5..6] {
        let edits = [
            TextEdit::ResetPart {
                range: range.clone(),
            },
            TextEdit::Replace {
                range: range.clone(),
                with: "x".to_owned(),
            },
            TextEdit::PartSize {
                range,
                percent: 50.0,
            },
        ];
        for edit in edits {
            assert_eq!(title.edit(&mut text, edit), Err(TextEditError::WrongRange));
        }
    }
    let broken = TextEdit::Values(vec![(TextParameter::Size, f32::NAN)]);
    assert_eq!(
        title.edit(&mut text, broken),
        Err(TextEditError::NotFiniteValue)
    );
    assert_eq!((title, text.as_str()), (before, "Да"));
}
