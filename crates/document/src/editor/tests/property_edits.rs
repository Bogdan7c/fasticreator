//! Команда меняет только то, что в ней названо. Чужая правка соседнего свойства, случившаяся после того, как команду
//! собрали, остаётся.
use super::*;
use crate::{
    editor::{
        style_edit::{EditMoment, command_for_knob, commands_for_look},
        volume_edit::raised,
    },
    model::{
        blend::BlendMode, clip_style::StyleEdit, effects::BuiltInEffect, keyframe::StyleParameter,
        project::Clip,
    },
    test_support::knob,
};
use effect_catalog::KnobValues;
use property::KnobValue;

fn clip_of(document: &TestDocument, clip: ClipId) -> Clip {
    document.controller.document().clip(clip).unwrap().clone()
}

fn blended(clip: ClipId) -> EditorCommand {
    EditorCommand::EditClipStyle {
        clip,
        edits: vec![StyleEdit::Blend(BlendMode::Screen)],
    }
}

/// Команду собрали по одному снимку, а исполнили уже поверх другого.
#[test]
fn an_edit_made_from_an_older_snapshot_keeps_the_neighbours() {
    let mut test = test_document();
    let clip = test.video_clip;
    let seen = clip_of(&test, clip);
    let moment = EditMoment::new(test.controller.document(), Time::ZERO);
    let mut wanted = seen.style().clone();
    wanted.opacity = 40.0;
    let late = commands_for_look(&seen, moment, &wanted);

    apply_ok(&mut test.controller, blended(clip));
    apply_ok(&mut test.controller, EditorCommand::Group(late));
    let seen = clip_of(&test, clip);
    let style = seen.style();
    assert_eq!((style.opacity, style.blend), (40.0, BlendMode::Screen));
    // И отменяется только своя: чужая правка была отдельным шагом.
    test.controller.undo().unwrap();
    let seen = clip_of(&test, clip);
    let style = seen.style();
    assert_eq!((style.opacity, style.blend), (100.0, BlendMode::Screen));
}

/// Рука держит ползунок, а другой клиент меняет у того же клипа другое свойство. После отпускания остаются обе правки.
#[test]
fn a_gesture_lies_over_a_neighbouring_edit() {
    let mut test = test_document();
    let clip = test.video_clip;
    let fade = |opacity| EditorCommand::EditClipStyle {
        clip,
        edits: vec![StyleEdit::Number(StyleParameter::Opacity, opacity)],
    };
    test.controller.begin_gesture().unwrap();
    test.controller.apply(fade(70.0)).unwrap();
    test.controller.apply_beside_gesture(blended(clip)).unwrap();
    test.controller.apply(fade(30.0)).unwrap();
    test.controller.commit_gesture();
    let seen = clip_of(&test, clip);
    let style = seen.style();
    assert_eq!((style.opacity, style.blend), (30.0, BlendMode::Screen));
    test.controller.undo().unwrap();
    let seen = clip_of(&test, clip);
    let style = seen.style();
    assert_eq!((style.opacity, style.blend), (100.0, BlendMode::Screen));
}

#[test]
fn a_knob_of_an_effect_leaves_the_other_knobs_alone() {
    let mut test = test_document();
    let clip = test.video_clip;
    let kind = BuiltInEffect::Correction.into();
    let placement = crate::model::creative::EffectPlacement::Last;
    apply_ok(
        &mut test.controller,
        EditorCommand::AddClipEffect {
            clip,
            kind,
            placement,
        },
    );
    let seen = clip_of(&test, clip);
    let effect = seen.effects().instances()[0].id();
    let moment = EditMoment::new(test.controller.document(), Time::ZERO);
    let [exposure, contrast] = ["exposure", "contrast"].map(knob);
    let turned = |knob, value: f32| {
        command_for_knob(&seen, effect, knob, moment, value.into()).expect("ручка есть")
    };
    let (first, second) = (turned(exposure, 1.0), turned(contrast, 20.0));
    apply_ok(&mut test.controller, first);
    apply_ok(&mut test.controller, second);
    let now = clip_of(&test, clip);
    let settings = now.effects().instances()[0].kind().settings().unwrap();
    let value = |knob| settings.value(knob).cloned();
    assert_eq!(value(exposure), Some(1.0.into()));
    assert_eq!(value(contrast), Some(20.0.into()));

    // Нет такой ручки, такого эффекта или это не таблица — отказ, и документ прежний.
    let before = test.controller.document().clone();
    let missing = knob("no_such_knob");
    let values = |knob, value: KnobValue| KnobValues::from([(knob, value)]);
    let refused = [
        (
            EditorCommand::SetClipEffectKnobs {
                clip,
                effect,
                values: values(missing, 1.0.into()),
            },
            ClipOpError::EffectKnobNotFound { knob: missing },
        ),
        (
            EditorCommand::SetClipEffectKnobs {
                clip,
                effect,
                values: values(exposure, KnobValue::Flag(true)),
            },
            ClipOpError::EffectKnobNotFound { knob: exposure },
        ),
        (
            EditorCommand::SetClipLutInput {
                clip,
                effect,
                input: LutInput::Screen,
            },
            ClipOpError::LutExpected,
        ),
        (
            EditorCommand::SetClipEffectKnobs {
                clip: test.audio_clip,
                effect,
                values: values(exposure, 1.0.into()),
            },
            ClipOpError::EffectNotFound { effect },
        ),
    ];
    for (command, reason) in refused {
        let refusal = test.controller.apply(command).unwrap_err();
        assert_eq!(refusal, CommandError::Clip(reason));
        assert_eq!(*test.controller.document(), before);
    }
}

/// Общую громкость двигают, пока другой меняет кадр проекта.
#[test]
fn settings_are_edited_one_by_one() {
    let mut test = test_document();
    let quiet = raised(crate::model::sound_mix::Volume::UNITY, -0.1);
    let vertical = FrameSize::new(1080, 1920).unwrap();
    for edits in [
        vec![SettingsEdit::FrameSize(vertical)],
        vec![SettingsEdit::Master(quiet)],
        vec![SettingsEdit::SampleRate(44_100)],
    ] {
        apply_ok(
            &mut test.controller,
            EditorCommand::EditProjectSettings { edits },
        );
    }
    let settings = test.controller.document().settings();
    let audio = settings.audio();
    assert_eq!(settings.frame_size(), vertical);
    assert_eq!((audio.sample_rate_hz(), audio.channels()), (44_100, 2));
    assert_eq!(audio.master(), quiet);
    let edits = vec![
        SettingsEdit::FrameSize(FrameSize::new(640, 480).unwrap()),
        SettingsEdit::Channels(0),
    ];
    let refused = test
        .controller
        .apply(EditorCommand::EditProjectSettings { edits });
    assert!(matches!(refused, Err(CommandError::Model(_))));
    assert_eq!(test.controller.document().settings(), settings);
}
