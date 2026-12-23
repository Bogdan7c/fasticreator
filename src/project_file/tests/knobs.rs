//! Ручки эффектов в файле: значения всех видов и настройки эффекта, которого в программе нет.
use crate::model::{
    creative::EffectKind,
    effects::BuiltInEffect,
    ids::{ClipId, EffectId},
    keyframe::KeyframeParameter,
    project::{MediaPlace, NewTrackPlace, Project},
    time::{Time, TimeRange},
};
use crate::project_file::{
    LoadError,
    knobs::{KnobValuesFile, knob_values_file, knob_values_of},
    read::decode,
    schema::{FORMAT_VERSION, FORMAT_VERSION_WITHOUT_LUTS},
    write::encode,
};
use crate::test_support::{knob, tuned};
use effect_catalog::{KnobValue, KnobValues};
use serde_json::{Value, json};

/// Слой эффекта на весь монтаж: ему не нужен файл с картинкой.
fn project_with(kind: EffectKind) -> (Project, ClipId, EffectId) {
    let mut project = Project::new(Default::default());
    let end = Time::try_from_secs_f64(4.0).unwrap();
    let range = TimeRange::new(Time::ZERO, end).unwrap();
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    let layer = project.insert_effect_layer(kind, range, place).unwrap();
    let clip = project.clip(layer.main.clip).unwrap();
    let effect = clip.effects().instances()[0].id();
    let clip = clip.id();
    (project, clip, effect)
}

fn file_of(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

fn reopen(file: &Value) -> Result<Project, LoadError> {
    decode(&serde_json::to_vec(file).unwrap())
}

fn effect_file(file: &mut Value) -> &mut Value {
    let tracks = file["project"]["tracks"].as_array_mut().unwrap();
    let mut clips = tracks
        .iter_mut()
        .flat_map(|track| track["clips"].as_array_mut());
    &mut clips.find(|clips| !clips.is_empty()).unwrap()[0]["effects"][0]
}

/// Анимированное размытие с маской: теряться здесь есть чему.
fn animated_blur() -> Project {
    let blur = tuned(BuiltInEffect::GaussianBlur, "radius", 44.0);
    let (mut project, clip, effect) = project_with(blur);
    let key = knob("radius");
    let radius = KeyframeParameter::Effect { effect, key };
    let end = Time::try_from_secs_f64(2.0).unwrap();
    project
        .set_clip_keyframe(clip, radius, Time::ZERO, 5.0)
        .unwrap();
    project.set_clip_keyframe(clip, radius, end, 12.5).unwrap();
    project
}

#[test]
fn every_kind_of_value_survives_the_file() {
    let values = KnobValues::from([
        (knob("whole"), KnobValue::Number(-20.0)),
        (knob("fraction"), KnobValue::Number(0.1)),
        // Больше, чем дробное число хранит точно до единицы.
        (knob("huge"), KnobValue::Number(3.0e20)),
        (knob("flag"), KnobValue::Flag(true)),
        (knob("choice"), KnobValue::Choice(knob("blades"))),
        (knob("color"), KnobValue::Color([0.1, 2.5, 0.3, 1.0])),
        (knob("point"), KnobValue::Vector2([0.5, -0.25])),
        (knob("axis"), KnobValue::Vector3([0.0, 1.0, 0.7])),
        // Те же четыре числа, что у цвета, но это не цвет.
        (knob("quad"), KnobValue::Vector4([0.1, 2.5, 0.3, 1.0])),
    ]);
    let text = serde_json::to_string(&knob_values_file(&values)).unwrap();
    let file: KnobValuesFile = serde_json::from_str(&text).unwrap();
    assert_eq!(knob_values_of(&file).unwrap(), values, "{text}");
}

/// Проект открыли там, где такого эффекта нет, сохранили и вернули обратно: настройки, ключи и
/// выключатель на месте.
#[test]
fn an_effect_that_is_missing_here_keeps_everything_until_it_returns() {
    let original = animated_blur();
    let mut file = file_of(&original);
    effect_file(&mut file)["kind"]["effect"] = json!("star_glow");
    let without = reopen(&file).unwrap();
    let clip = without.clips_everywhere().next().unwrap();
    let missing = &clip.effects().instances()[0];
    assert!(matches!(missing.kind(), EffectKind::Unknown(_)));
    assert!(clip.animated_parameters().is_empty(), "показывать нечего");

    let mut saved = file_of(&without);
    assert_eq!(saved["version"], json!(FORMAT_VERSION));
    assert!(reopen(&saved).unwrap() == without);
    let kind = &mut effect_file(&mut saved)["kind"];
    assert_eq!(kind["kind_id"], json!("star_glow"));
    kind["kind_id"] = json!("gaussian_blur");
    assert!(reopen(&saved).unwrap() == original);
}

/// То же с ручкой, которой нет в нынешней версии эффекта.
#[test]
fn a_knob_that_is_missing_here_is_written_back() {
    let mut file = file_of(&animated_blur());
    let effect = effect_file(&mut file);
    effect["kind"]["values"]["edges"] = json!("mirror");
    let mut lost = effect["animation"][0].clone();
    lost["parameter"] = json!("angle");
    effect["animation"].as_array_mut().unwrap().push(lost);
    let expected = effect.clone();

    let project = reopen(&file).unwrap();
    let clip = project.clips_everywhere().next().unwrap();
    assert_eq!(clip.animated_parameters().len(), 1, "видна одна ручка");
    let mut saved = file_of(&project);
    let actual = effect_file(&mut saved);
    assert_eq!(actual["kind"]["values"], expected["kind"]["values"]);
    let names = |effect: &Value| -> Vec<Value> {
        let tracks = effect["animation"].as_array().unwrap().iter();
        tracks.map(|track| track["parameter"].clone()).collect()
    };
    assert_eq!(names(actual), [json!("angle"), json!("radius")]);
}

/// Проект с целыми ручками по-прежнему открывает и прежняя сборка.
#[test]
fn whole_numbers_do_not_raise_the_version() {
    let whole = |value| {
        let blur = tuned(BuiltInEffect::GaussianBlur, "radius", value);
        file_of(&project_with(blur).0)
    };
    let version = |file: &Value| file["version"].as_u64().unwrap();
    assert!(version(&whole(44.0)) < u64::from(FORMAT_VERSION_WITHOUT_LUTS));
    assert_eq!(version(&whole(44.5)), u64::from(FORMAT_VERSION));
}

#[test]
fn a_damaged_value_is_named() {
    let damaged = |change: fn(&mut Value)| {
        let mut file = file_of(&animated_blur());
        change(effect_file(&mut file));
        reopen(&file).unwrap_err()
    };
    let name = damaged(|effect| effect["kind"]["values"]["../x"] = json!(1));
    assert_eq!(
        name,
        LoadError::BrokenKnob {
            name: "../x".into()
        }
    );
    let endless = damaged(|effect| effect["kind"]["values"]["radius"] = json!(1e300));
    assert!(
        matches!(endless, LoadError::BrokenKnob { .. }),
        "{endless:?}"
    );
}
