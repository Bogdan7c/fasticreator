//! Ручки эффектов в файле: значения всех видов и настройки эффекта, которого в программе нет.
use crate::model::{
    creative::{EffectInstance, EffectKind, FolderContent, FolderEdit, FolderOrder, UnknownEffect},
    effect_name::EffectName,
    effects::BuiltInEffect,
    ids::{ClipId, EffectId},
    keyframe::KeyframeParameter,
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    project::{ClipSpec, MediaPlace, NewTrackPlace, Project, ShareTarget, Speed, TrackKind},
    time::{Time, TimeRange},
};
use crate::project_file::{
    LoadError, as_opened,
    effects::CATALOG_PROVIDER,
    knobs::{KnobValuesFile, knob_values_file, knob_values_of},
    read::decode,
    schema::{EffectKindFile, FORMAT_VERSION},
    write::encode,
};
use crate::test_support::{knob, sample_effect, tuned};
use effect_catalog::{KnobValues, built_in};
use property::{Curve, CurveEnds, Gradient, GradientStop, Grid, Id, KnobValue};
use serde_json::{Value, json};
use std::sync::Arc;

/// Слой эффекта на весь монтаж: ему не нужен файл с картинкой.
pub(super) fn project_with(kind: EffectKind) -> (Project, ClipId, EffectId) {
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
        (
            knob("curve"),
            KnobValue::Curve(Curve::new(vec![[0.0, 0.25], [0.3, -1.0]]).unwrap()),
        ),
        (
            knob("around"),
            KnobValue::Curve(
                Curve::with_ends(vec![[0.0, 0.25], [0.3, -1.0]], CurveEnds::Joined).unwrap(),
            ),
        ),
        (
            knob("gradient"),
            KnobValue::Gradient(
                Gradient::new(vec![
                    GradientStop {
                        at: 0.5,
                        color: [0.1, 0.2, 0.3, 1.0],
                    },
                    GradientStop {
                        at: 0.5,
                        color: [0.7, 0.8, 0.9, 0.5],
                    },
                ])
                .unwrap(),
            ),
        ),
        (
            knob("grid"),
            KnobValue::Grid(Grid::new([2, 3], vec![[0.1, -0.2]; 6]).unwrap()),
        ),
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
    let kind = &mut effect_file(&mut file)["kind"];
    kind["effect"] = json!("star_glow");
    kind.as_object_mut().unwrap().remove("copy");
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

/// Незнакомый программе эффект открывается из проекта сам, со всеми своими файлами.
#[test]
fn a_project_carries_the_effects_it_uses() {
    let blades = KnobValue::Choice(knob("blades"));
    let flare = sample_effect().with_value(knob("shape"), &blades).unwrap();
    let (mut project, clip, _) = project_with(flare.clone());
    project.add_clip_effect(clip, flare).unwrap();
    let file = file_of(&project);
    assert_eq!(file["version"], json!(FORMAT_VERSION));
    let copies = file["project"]["effects"].as_array().unwrap();
    assert_eq!(copies.len(), 1, "два одинаковых эффекта — одна копия");
    assert_eq!(copies[0]["shaders"].as_object().unwrap().len(), 4);

    let reopened = reopen(&file).unwrap();
    assert!(reopened == project);
    let clip = reopened.clips_everywhere().next().unwrap();
    let settings = clip.effects().instances()[0].kind().settings().unwrap();
    assert_eq!(settings.effect().passes().len(), 4);
}

/// Прежний монтаж рисуется прежним шейдером, даже если в программе эффект уже другой.
#[test]
fn a_changed_built_in_effect_does_not_change_an_old_project() {
    let mut file = file_of(&animated_blur());
    let copy = &mut file["project"]["effects"][0];
    let older = copy["shaders"]["blur.wgsl"].as_str().unwrap().to_owned() + "// Прежняя версия\n";
    copy["shaders"]["blur.wgsl"] = json!(older);
    let project = reopen(&file).unwrap();
    let clip = project.clips_everywhere().next().unwrap();
    let effect = clip.effects().instances()[0]
        .kind()
        .settings()
        .unwrap()
        .effect();
    assert_eq!(effect.passes()[0].shader().text(), older);
    let saved = file_of(&project);
    assert_eq!(
        saved["project"]["effects"][0]["shaders"]["blur.wgsl"],
        json!(older)
    );
    assert_eq!(saved["version"], json!(FORMAT_VERSION));
}

/// Нечитаемая копия убирает только свой эффект и сама остаётся в файле нетронутой.
#[test]
fn an_unreadable_copy_waits_in_the_project() {
    let original = animated_blur();
    let mut file = file_of(&original);
    let description = file["project"]["effects"][0]["description"].clone();
    let newer = description
        .as_str()
        .unwrap()
        .replace("format_version = 1", "format_version = 99");
    assert_ne!(json!(newer), description);
    file["project"]["effects"][0]["description"] = json!(newer);
    let without = reopen(&file).unwrap();
    let clip = without.clips_everywhere().next().unwrap();
    assert!(matches!(
        clip.effects().instances()[0].kind(),
        EffectKind::Unknown(_)
    ));

    let mut saved = file_of(&without);
    assert_eq!(saved["project"]["effects"][0]["description"], json!(newer));
    // Программа научилась читать такое описание — эффект вернулся с ключами и маской.
    saved["project"]["effects"][0]["description"] = description;
    assert!(reopen(&saved).unwrap() == original);
}

/// Звуковой эффект считает сама программа: копировать нечего.
#[test]
fn sound_effects_are_not_copied() {
    let kind = EffectKind::from(BuiltInEffect::Compressor);
    let file =
        super::super::effects::effect_file(&EffectInstance::new(EffectId::from_value(1), kind));
    assert!(matches!(
        file.kind,
        EffectKindFile::BuiltIn { copy: None, .. }
    ));
}

#[test]
fn a_name_given_to_a_correction_survives_the_file() {
    let (mut project, clip, effect) = project_with(EffectKind::from(BuiltInEffect::Correction));
    assert!(effect_file(&mut file_of(&project)).get("name").is_none());
    let name = EffectName::new("Skin");
    project.rename_clip_effect(clip, effect, name).unwrap();
    let opened = reopen(&file_of(&project)).unwrap();
    assert_eq!(opened, project);
    let restored = opened.clip(clip).unwrap().effects().instance(effect);
    assert_eq!(restored.unwrap().title(), "Skin");
}

#[test]
fn a_folder_of_corrections_survives_the_file() {
    let (mut project, clip, effect) = project_with(EffectKind::from(BuiltInEffect::Correction));
    let content = FolderContent::Existing(effect);
    let folder = project.add_effect_folder(clip, content).unwrap();
    let name = FolderEdit::Rename(EffectName::new("Skin and sky").unwrap());
    project.edit_effect_folder(clip, folder, name).unwrap();
    let order = FolderEdit::Order(FolderOrder::SideBySide);
    project.edit_effect_folder(clip, folder, order).unwrap();
    let off = FolderEdit::Switch { enabled: false };
    project.edit_effect_folder(clip, folder, off).unwrap();

    let opened = reopen(&file_of(&project)).unwrap();
    assert_eq!(opened, project);
    let stack = opened.clip(clip).unwrap().effects();
    assert_eq!(stack.instance(effect).unwrap().folder(), Some(folder));

    // Правка без своей папки — испорченный файл, а не молчаливая потеря.
    let mut file = file_of(&project);
    effect_file(&mut file)["folder"] = 999.into();
    assert_eq!(reopen(&file).unwrap_err(), LoadError::BrokenEffectFolder);
}

/// Общая правка файла живёт у исходника: новый клип получает её и после открытия проекта.
#[test]
fn shared_corrections_survive_the_file() {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams {
        video: true,
        audio: false,
    };
    let length = Time::try_from_secs_f64(60.0).unwrap();
    let spec = MediaSourceSpec::new("film.mp4", streams, length);
    let media = project.add_source(spec).unwrap();
    let track = project.add_track(TrackKind::Video, "V1");
    let clip_at = |project: &mut Project, start: f64| {
        let [start, end] = [start, start + 2.0].map(|at| Time::try_from_secs_f64(at).unwrap());
        let range = TimeRange::new(start, end).unwrap();
        let video = MediaKind::Video;
        let speed = Speed::NORMAL;
        let spec = ClipSpec::media_stream("clip", media, video, range, Time::ZERO, speed);
        project.add_clip(track, spec).unwrap()
    };
    let [first, second] = [0.0, 2.0].map(|start| clip_at(&mut project, start));
    let kind = tuned(BuiltInEffect::Correction, "exposure", 1.5);
    let effect = project.add_shared_effect(&[first, second], kind).unwrap();
    let mut opened = reopen(&file_of(&project)).unwrap();
    assert_eq!(opened, project);
    opened
        .share_clip_effect(first, effect, ShareTarget::Source)
        .unwrap();
    let mut opened = reopen(&file_of(&opened)).unwrap();
    let later = clip_at(&mut opened, 4.0);
    let received = &opened.clip(later).unwrap().effects().instances()[0];
    let exposure = received.value_at(knob("exposure"), Time::ZERO).unwrap();
    assert_eq!(exposure.number(), Some(1.5));
    // Номер отметки не достаётся никому другому.
    let shared = received.shared().unwrap().id.value();
    assert!(later.value() > shared);
}

/// Неизвестный эффект в памяти и он же после открытия файла — одно и то же: знакомый узнан, а код чужого не хранят.
#[test]
fn an_unknown_effect_is_taken_as_the_file_returns_it() {
    let vignette = built_in::effect(Id::new("vignette").unwrap()).unwrap();
    let stranger = UnknownEffect {
        provider_id: "somebody".to_owned(),
        kind_id: "glow".to_owned(),
        values: KnobValues::default(),
        copy: Some(Arc::new(vignette.files().clone())),
    };
    let EffectKind::Unknown(kept) = as_opened(stranger.clone()) else {
        panic!("чужой эффект узнан");
    };
    assert_eq!(
        kept,
        UnknownEffect {
            copy: None,
            ..stranger.clone()
        }
    );
    let ours = UnknownEffect {
        provider_id: CATALOG_PROVIDER.to_owned(),
        kind_id: "vignette".to_owned(),
        copy: None,
        ..stranger
    };
    assert!(
        matches!(as_opened(ours), EffectKind::Catalog(known) if known.effect().id().as_str() == "vignette")
    );
}
