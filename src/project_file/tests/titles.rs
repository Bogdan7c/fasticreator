//! Титры в файле: полный вид возвращается без потерь, простой пишется как в первой версии.
use crate::{
    model::{
        ids::ClipId,
        keyframe::{Easing, KeyframeParameter},
        project::{ClipSpec, Project, TrackKind},
        text::*,
        time::{Time, TimeRange},
    },
    project_file::{
        LoadError,
        read::decode,
        schema::{FORMAT_VERSION_WITHOUT_LAYERS, FORMAT_VERSION_WITHOUT_MIX},
        write::encode,
    },
};
use serde_json::{Value, json};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn titled() -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let clip = project
        .add_clip(track, ClipSpec::text("title", "Раз два три", range))
        .unwrap();
    (project, clip)
}

/// Стиль, у которого каждая ручка стоит не на заводском значении.
fn unusual_style() -> TextStyle {
    let mut style = TextStyle::default();
    let layers = [
        TextLayer::Gradient,
        TextLayer::Outline,
        TextLayer::Glow,
        TextLayer::Shadow,
        TextLayer::Plate,
    ];
    for (index, layer) in layers.into_iter().enumerate() {
        style.look.switch(layer, index % 2 == 0);
        let color = TextColor::rgba(index as u8, 20, 30, 255);
        style.look.set_ink(TextInk::Layer(layer), color);
    }
    for (index, parameter) in TextParameter::ALL.into_iter().enumerate() {
        let (least, most) = parameter.limits();
        let share = 0.03 * (index + 1) as f32;
        parameter.write(&mut style, least + (most - least) * share);
    }
    style.look.plate.shape = PlateShape::Word;
    style.format.alignment = TextAlignment::Right;
    style.format.font = TextFont {
        family: "Шрифт, которого нет".to_owned(),
        weight: 650,
        italic: true,
    };
    style
}

/// Титр, у которого изменено всё, что можно изменить.
fn decorated() -> (Project, ClipId) {
    let (mut project, clip) = titled();
    let motion = TextMotion {
        entrance: Some(MovePreset::Pop.movement()),
        exit: Some(TextMove {
            order: MoveOrder::Random,
            easing: Easing::Hold,
            ..MovePreset::Blur.movement()
        }),
        cycle: Some(TextCycle::new(CycleKind::Wave)),
    };
    let edits = [
        TextEdit::Motion(Box::new(motion)),
        TextEdit::PartFont {
            range: 0..6,
            change: FontChange::Weight(900),
        },
        TextEdit::PartColor {
            range: 7..13,
            color: TextColor::rgba(255, 0, 0, 128),
        },
        TextEdit::PartSize {
            range: 7..13,
            percent: 142.5,
        },
    ];
    for edit in whole_style(unusual_style()).into_iter().chain(edits) {
        project.edit_clip_text(clip, edit).unwrap();
    }
    let glow = KeyframeParameter::Text(TextParameter::GlowRadius);
    for (at, value) in [(0.0, 10.0), (2.0, 90.0)] {
        project
            .set_clip_keyframe(clip, glow, seconds(at), value)
            .unwrap();
    }
    (project, clip)
}

fn file_of(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

#[test]
fn a_fully_decorated_title_survives_the_file() {
    let (project, clip) = decorated();
    assert_eq!(
        file_of(&project)["version"],
        json!(FORMAT_VERSION_WITHOUT_MIX)
    );
    let opened = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(
        opened.clip(clip).unwrap().text_presentation(),
        project.clip(clip).unwrap().text_presentation()
    );
}

#[test]
fn a_simple_title_is_still_readable_by_the_first_version() {
    let (project, _) = titled();
    let file = file_of(&project);
    assert_eq!(file["version"], json!(FORMAT_VERSION_WITHOUT_LAYERS));
    let presentation = &file["project"]["tracks"][0]["clips"][0]["text_presentation"];
    let fields: Vec<&String> = presentation.as_object().unwrap().keys().collect();
    assert_eq!(fields.len(), 2, "{fields:?}");
}

#[test]
fn a_size_with_a_fraction_needs_the_full_record() {
    let (mut project, clip) = titled();
    let edit = TextEdit::Values(vec![(TextParameter::Size, 48.5)]);
    project.edit_clip_text(clip, edit).unwrap();
    let opened = decode(&encode(&project).unwrap()).unwrap();
    let title = opened.clip(clip).unwrap().text_presentation().unwrap();
    assert_eq!(title.style().format.size, 48.5);
}

#[test]
fn parts_that_do_not_fit_the_text_and_keys_outside_the_clip_are_refused() {
    let (project, _) = decorated();
    let mut broken = file_of(&project);
    broken["project"]["tracks"][0]["clips"][0]["content"]["text"] = json!("Раз");
    let decoded = decode(&serde_json::to_vec(&broken).unwrap());
    assert_eq!(decoded.err(), Some(LoadError::BrokenTextPart));
    let mut broken = file_of(&project);
    let presentation = &mut broken["project"]["tracks"][0]["clips"][0]["text_presentation"];
    presentation["animation"][0]["keys"][1]["at_ticks"] = json!(i64::MAX);
    let decoded = decode(&serde_json::to_vec(&broken).unwrap());
    assert!(matches!(decoded.err(), Some(LoadError::Keyframe(_))));

    // Число, которое не помещается в размер, читается бесконечностью.
    let mut broken = file_of(&project);
    let presentation = &mut broken["project"]["tracks"][0]["clips"][0]["text_presentation"];
    assert!(presentation["parts"][0].is_object());
    presentation["parts"][0]["size"] = json!(1e39);
    let decoded = decode(&serde_json::to_vec(&broken).unwrap());
    assert!(matches!(decoded.err(), Some(LoadError::Keyframe(_))));
}
