//! Таблицы цвета внутри файла проекта.
use crate::model::creative::EffectKind;
use crate::model::knowledge::Knowledge;
use crate::model::lut::LutSettings;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::{
    ClipSpec, GapPolicy, LinkPolicy, MediaPlace, NewTrackPlace, Project, ShareTarget, Speed,
};
use crate::model::time::{Time, TimeRange};
use crate::project_file::{LoadError, blank, read::decode, write::encode};
use crate::test_support::knob;
use color::{Domain, Lut, LutInput, Profile, RawStage};
use effect_catalog::KnobValues;
use serde_json::{Value, json};
use std::sync::Arc;

/// Таблица с обеими ступенями, своими границами и числами, которые легко испортить округлением.
fn table() -> Arc<Lut> {
    let number = |index: usize| (index as f32 / 7.0).sin() / 3.0;
    let stage = |side: u32, count: usize| RawStage {
        side,
        domain: Domain {
            low: [-0.1, 0.0, 0.25],
            high: [1.0, 1.7, 0.75],
        },
        colors: (0..count)
            .map(|index| [index * 3, index * 3 + 1, index * 3 + 2].map(number))
            .collect(),
    };
    Arc::new(Lut::new("Look".into(), Some(stage(5, 5)), Some(stage(3, 27))).unwrap())
}

/// Два клипа без эффектов.
fn plain() -> Project {
    let mut project = Project::new(Default::default());
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let streams = MediaStreams::only(MediaKind::Video);
    let spec = MediaSourceSpec::new("clip", streams, seconds(20.0));
    let source = project.add_source(spec).unwrap();
    for start in [0.0, 4.0] {
        let range = TimeRange::new(seconds(start), seconds(start + 4.0)).unwrap();
        let spec = ClipSpec::media("clip", source, range, Time::ZERO, Speed::NORMAL);
        let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
        project.insert_media(spec, place).unwrap();
    }
    project
}

/// Два клипа с одной таблицей; второй спрятан в составной.
fn project() -> Project {
    let mut project = plain();
    let clips: Vec<_> = project.clips_everywhere().map(|clip| clip.id()).collect();
    let settings = LutSettings::restored(
        table(),
        LutInput::Log(Profile::LogC4),
        KnobValues::from([(knob("strength"), 40.0.into())]),
    );
    for clip in &clips {
        let kind = EffectKind::Lut(settings.clone());
        project.add_clip_effect(*clip, kind).unwrap();
    }
    let links = LinkPolicy::PreserveLinks;
    project
        .fold_into_compound(&clips[1..], links, &Knowledge::default())
        .unwrap();
    project
}

fn file_of(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

#[test]
fn a_table_is_stored_once_and_returns_to_the_last_bit() {
    let project = project();
    let file = file_of(&project);
    assert_eq!(file["project"]["luts"].as_array().unwrap().len(), 1);
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    let kinds: Vec<_> = restored
        .clips_everywhere()
        .flat_map(|clip| clip.effects().instances())
        .map(|effect| effect.kind().clone())
        .collect();
    assert_eq!(kinds.len(), 2);
    for kind in kinds {
        let EffectKind::Lut(settings) = kind else {
            panic!("{kind:?}");
        };
        let expected = table();
        assert_eq!(settings.table().curve(), expected.curve());
        assert_eq!(settings.table().cube(), expected.cube());
        assert_eq!(settings.input(), LutInput::Log(Profile::LogC4));
        assert_eq!(
            settings.settings().value(knob("strength")),
            Some(&40.0.into())
        );
    }
}

/// Общую правку файла помнит сам файл. Клипы убрали все до одного, а проект обязан открыться.
#[test]
fn a_table_shared_by_the_whole_file_outlives_its_clips() {
    let mut project = plain();
    let clips: Vec<_> = project.clips_everywhere().map(|clip| clip.id()).collect();
    let settings = LutSettings::restored(table(), LutInput::Screen, KnobValues::default());
    let kind = EffectKind::Lut(settings);
    project.add_clip_effect(clips[0], kind).unwrap();
    let effects = project.clip(clips[0]).unwrap().effects().instances();
    let effect = effects[0].id();
    project
        .share_clip_effect(clips[0], effect, ShareTarget::Source)
        .unwrap();
    let (gap, links) = (GapPolicy::Keep, LinkPolicy::IgnoreLinks);
    project
        .delete_clips(&clips, gap, links, &Knowledge::default())
        .unwrap();
    assert_eq!(project.clip_count(), 0);
    assert_eq!(
        project.media_sources()[0].corrections().instances().len(),
        1
    );
    assert_eq!(decode(&encode(&project).unwrap()).unwrap(), project);
}

/// Без таблиц в файле нет и следа о них.
#[test]
fn a_project_without_tables_does_not_mention_them() {
    let file = file_of(&plain());
    assert!(file["project"].get("luts").is_none());
}

#[test]
fn a_broken_table_is_named() {
    let broken = |change: fn(&mut Value)| {
        let mut file = file_of(&project());
        change(&mut file["project"]["luts"][0]);
        decode(&serde_json::to_vec(&file).unwrap()).unwrap_err()
    };
    let name = || "Look".to_owned();
    for change in [
        (|lut| lut["cube"]["colors"] = json!("не base64")) as fn(&mut Value),
        |lut| lut["cube"]["colors"] = json!("AAAA"),
        |lut| lut["cube"]["side"] = json!(4),
        |lut| lut["curve"]["high"] = json!([-5.0, 1.0, 1.0]),
    ] {
        assert_eq!(broken(change), LoadError::BrokenLut { name: name() });
    }
    // На таблицу ссылаются, а её в файле нет.
    let lost = broken(|lut| lut["id"] = json!("other"));
    assert!(matches!(lost, LoadError::BrokenLut { .. }), "{lost:?}");
}

/// Строение проекта с таблицами цвета открывается, как и всякое другое: чисел таблицы в нём нет, а её размер, вход и место в монтаже
/// остались. Вход у таблиц бывает двух видов, и оба написаны словами самой программы.
#[test]
fn the_outline_of_a_project_with_tables_opens() {
    let mut project = project();
    let first = project.clips_everywhere().next().unwrap().id();
    let on_screen = LutSettings::restored(table(), LutInput::Screen, KnobValues::default());
    project
        .add_clip_effect(first, EffectKind::Lut(on_screen))
        .unwrap();
    let text = blank(&project).unwrap().text;
    let read = decode(&text).unwrap();
    let luts = |project: &Project| -> Vec<(LutInput, u32, Vec<[f32; 3]>)> {
        let kinds = project.effect_kinds_everywhere();
        let tables = kinds.filter_map(|kind| match kind {
            EffectKind::Lut(settings) => {
                let cube = settings.table().cube().unwrap();
                Some((settings.input(), cube.side(), cube.colors().to_vec()))
            }
            _ => None,
        });
        tables.collect()
    };
    let (own, blanked) = (luts(&project), luts(&read));
    assert_eq!(own.len(), 3);
    assert_eq!(blanked.len(), own.len());
    for (own, blanked) in own.iter().zip(&blanked) {
        assert_eq!((own.0, own.1), (blanked.0, blanked.1));
        assert!(blanked.2.iter().flatten().all(|number| *number == 0.0));
    }
    assert!(!String::from_utf8(text).unwrap().contains("Look"));
}
