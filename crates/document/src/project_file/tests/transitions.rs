//! Переходы в файле: ручки, копия своего перехода и то, чего программа не знает.
use crate::model::{
    creative::EffectKind,
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    project::{ClipSpec, Project, Speed, TrackKind},
    time::{Time, TimeRange},
};
use crate::project_file::{read::decode, schema::FORMAT_VERSION, write::encode};
use crate::test_support::{knob, sample_effect, sample_transition_files, transition};
use effect_catalog::Effect;
use property::{Curve, KnobValue};
use serde_json::{Value, json};
use std::sync::Arc;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Два клипа, соединённые переходом.
fn joined_by(kind: EffectKind) -> Project {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Video, "V1");
    let picture = MediaStreams::only(MediaKind::Video);
    let film = MediaSourceSpec::new("film.mp4", picture, seconds(20.0));
    let film = project.add_source(film).unwrap();
    let [first, second] = [0.0, 3.0].map(|start| {
        let range = TimeRange::new(seconds(start), seconds(start + 3.0)).unwrap();
        let spec = ClipSpec::media("film.mp4", film, range, seconds(5.0), Speed::NORMAL);
        project.add_clip(track, spec).unwrap()
    });
    project
        .add_transition(crate::test_support::cut(first, second), seconds(1.0), kind)
        .unwrap();
    project
}

fn own_transition() -> EffectKind {
    let effect = Effect::from_files(sample_transition_files()).unwrap();
    EffectKind::from(&Arc::new(effect))
}

fn file_of(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

fn reopen(file: &Value) -> Project {
    decode(&serde_json::to_vec(file).unwrap()).unwrap()
}

#[test]
fn the_knobs_of_a_transition_and_its_own_code_travel_with_the_project() {
    let late = Curve::new(vec![[0.0, 0.0], [0.7, 0.1], [1.0, 1.0]]).unwrap();
    for (kind, name) in [
        (transition("wipe"), "softness"),
        (own_transition(), "softness"),
    ] {
        let tuned = kind
            .with_value(knob(name), &37.0_f32.into())
            .and_then(|kind| kind.with_value(knob("pace"), &KnobValue::Curve(late.clone())))
            .unwrap();
        let project = joined_by(tuned);
        let file = file_of(&project);
        assert_eq!(file["version"], json!(FORMAT_VERSION));
        let copies = file["project"]["effects"].as_array().unwrap();
        assert_eq!(copies.len(), 1, "код лежит в проекте");
        assert!(reopen(&file) == project);
    }
}

/// Пропажа перехода не мешает открыть проект, а его ручки ждут, пока он вернётся.
#[test]
fn a_missing_transition_keeps_its_place_and_its_knobs() {
    let project = joined_by(own_transition());
    let whole = file_of(&project);
    let mut file = whole.clone();
    file["project"]["effects"] = json!([]);
    let opened = reopen(&file);
    let kept = &opened.transitions()[0];
    assert!(matches!(kept.kind(), EffectKind::Unknown(_)));
    assert_eq!(kept.duration(), seconds(1.0));
    let mut saved = file_of(&opened);
    saved["project"]["effects"] = whole["project"]["effects"].clone();
    let copy = &whole["project"]["transitions"][0]["kind"]["copy"];
    saved["project"]["transitions"][0]["kind"]["copy"] = copy.clone();
    assert!(reopen(&saved) == project);
}

/// Файл мог править кто угодно: эффект для клипа склейку не займёт, а переход не ляжет на клип.
#[test]
fn an_effect_in_the_wrong_place_is_kept_but_not_used() {
    let mut project = joined_by(own_transition());
    let clip = project.transitions()[0].joint().outgoing().unwrap();
    project.add_clip_effect(clip, sample_effect()).unwrap();
    let mut file = file_of(&project);
    let joined = file["project"]["transitions"][0]["kind"].clone();
    let track = &mut file["project"]["tracks"][0]["clips"][0]["effects"][0]["kind"];
    let placed = std::mem::replace(track, joined);
    file["project"]["transitions"][0]["kind"] = placed;
    let opened = reopen(&file);
    let placed = &opened.clip(clip).unwrap().effects().instances()[0];
    for kind in [opened.transitions()[0].kind(), placed.kind()] {
        assert!(matches!(kind, EffectKind::Unknown(effect) if effect.copy.is_some()));
    }
}

/// Файл правят и руками: два перехода на одной склейке или длиннее клипа — такого не бывает.
#[test]
fn a_crowded_or_an_overlong_cut_is_refused() {
    let project = joined_by(transition("wipe"));
    let whole = file_of(&project);
    let refused = |file: &Value| decode(&serde_json::to_vec(file).unwrap()).is_err();
    assert!(!refused(&whole));
    let mut twice = whole.clone();
    let transitions = twice["project"]["transitions"].as_array_mut().unwrap();
    let mut second = transitions[0].clone();
    second["id"] = json!(9_000);
    transitions.push(second);
    assert!(refused(&twice));
    let mut long = whole;
    long["project"]["transitions"][0]["duration_ticks"] = json!(seconds(900.0).ticks());
    assert!(refused(&long));
}
