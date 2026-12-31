//! Строение проекта: монтаж узнаётся, а слов человека в нём нет.
use super::knobs::project_with;
use crate::{
    model::{
        creative::EffectKind,
        drawing::{Drawing, DrawingFile, DrawnPart},
        fixtures::FixtureId,
        knowledge::Knowledge,
        lut::LutSettings,
        mask::{Contour, ContourPoint, MaskOwner, MaskShape, MaskTemplate, MaskVector},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, MaskEdit, Project, TableEdit, TrackKind, TrackingEdit},
        shape::Shape,
        simulation::ParticlePreset,
        table::{TableFile, TableSpec},
        time::{Time, TimeRange},
        tracking::{
            FitEdit,
            scene::{OUTLINE, Scene, seconds as scene_seconds},
        },
    },
    project_file::{blank, decode, encode},
    test_support::{fixture_project, lut_named, sample_effect},
};
use color::LutInput;
use effect_catalog::KnobValues;
use figures::{Knot, Outlines, Piece, Rule, Track};
use serde_json::Value;
use sheets::read_cells;
use std::collections::BTreeSet;

fn count_of_clips(project: &Project) -> usize {
    let tracks = project.tracks().iter();
    tracks.map(|track| track.clips().len()).sum()
}

#[test]
fn a_blank_of_every_fixture_opens_with_the_same_montage() {
    for id in FixtureId::ALL {
        let project = fixture_project(id);
        let text = blank(&project).unwrap().text;
        let read = decode(&text).unwrap_or_else(|error| panic!("{}: {error:?}", id.token()));
        assert_eq!(count_of_clips(&read), count_of_clips(&project));
        assert_eq!(read.media_sources().len(), project.media_sources().len());
        assert_eq!(read.settings(), project.settings());
        let text = String::from_utf8(text).unwrap();
        for source in project.media_sources().iter() {
            assert!(!text.contains(source.name()), "{}", id.token());
        }
    }
}

/// В каждом месте, куда человек может написать слово, стоит узнаваемое. В строении нет ни одного.
#[test]
fn no_word_of_the_person_is_left() {
    let (mut project, ..) = project_with(sample_effect());
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let streams = MediaStreams::only(MediaKind::Video);
    let path = "/home/zebra/zebra.mov";
    let spec = MediaSourceSpec::new("Zebra wedding.mov", streams, seconds(20.0));
    project.add_source(spec.with_path(path)).unwrap();
    let track = project.add_track(TrackKind::Text, "Zebra track");
    let title = ClipSpec::text("Zebra clip", "Дорогая zebra,\nпривет", range);
    project.add_clip(track, title).unwrap();
    let preset = &ParticlePreset::all()[0];
    let frame = project.settings().frame_size();
    let snow = ClipSpec::simulation("Zebra snow", preset.simulation(frame), range);
    let track = project.add_track(TrackKind::Text, "Zebra track 2");
    project.add_clip(track, snow).unwrap();
    let table = TableSpec {
        name: "Zebras".to_owned(),
        sheet: read_cells("Zebra\tAzebr\nZebra Kyiv\t100").unwrap().sheet,
        file: Some(TableFile {
            path: "/data/zebra.csv".to_owned(),
            is_followed: true,
        }),
        ..TableSpec::default()
    };
    let knowledge = Knowledge::default();
    project
        .edit_table(TableEdit::Add(table), &knowledge)
        .unwrap();

    let blanked = blank(&project).unwrap();
    let text = String::from_utf8(blanked.text.clone()).unwrap();
    for word in [
        "ebra",
        "Дорогая",
        "привет",
        "home",
        "Kyiv",
        ".csv",
        "@fragment",
    ] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    let read = decode(&blanked.text).unwrap();
    assert_eq!(count_of_clips(&read), count_of_clips(&project));
    // Колонки с именами одной длины не слились.
    assert!(text.contains("column 1") && text.contains("column 2"));
    // Перенос строки остался: от него зависит, как титр ляжет в кадр.
    assert!(text.contains("\\n"));
    // Чужой эффект назван отпечатком, а не именем папки.
    let file: Value = serde_json::from_slice(&blanked.text).unwrap();
    let copy = &file["project"]["effects"][0];
    assert_eq!(
        copy["shaders"].as_object().unwrap().keys().next().unwrap(),
        "1"
    );
    // Семя частиц стоит со своим местом.
    let [seed] = &blanked.seeds[..] else {
        panic!("{:?}", blanked.seeds);
    };
    assert!(seed.place.starts_with("tracks."), "{seed:?}");
    assert!(seed.value.parse::<f64>().is_ok());
}

/// Все значения под этим именем, где бы они ни лежали.
fn every(name: &str, file: &Value) -> Vec<Value> {
    let inside = |value: &Value| every(name, value);
    match file {
        Value::Object(table) => {
            let own = table.get(name).into_iter().cloned();
            own.chain(table.values().flat_map(inside)).collect()
        }
        Value::Array(list) => list.iter().flat_map(inside).collect(),
        _ => Vec::new(),
    }
}

/// Строение проекта рядом с самим проектом. Открывается оно всегда.
fn both(project: &Project) -> (Value, Value) {
    let blanked = blank(project).unwrap().text;
    let read = decode(&blanked).unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(count_of_clips(&read), count_of_clips(project));
    let whole = encode(project).unwrap();
    let read = |text: &[u8]| serde_json::from_slice(text).unwrap();
    (read(&whole), read(&blanked))
}

/// Под этим именем лежало столько же, а прежнего там нет.
#[track_caller]
fn assert_replaced(name: &str, (whole, blanked): &(Value, Value)) {
    let (own, shown) = (every(name, whole), every(name, blanked));
    assert!(!own.is_empty(), "в проекте нет «{name}»");
    assert_eq!(own.len(), shown.len(), "{name}");
    for (own, shown) in own.iter().zip(&shown) {
        assert_ne!(own, shown, "{name}");
        let length = |value: &Value| value.as_array().map_or(0, Vec::len);
        assert_eq!(length(own), length(shown), "{name}");
    }
}

/// Рисунок из SVG: точек столько же, а где они стояли и какой это был файл — не узнать. То же с контуром маски.
#[test]
fn a_drawing_cannot_be_restored_from_the_outline() {
    let knot = |x: f64, y: f64, bend: f64| Knot {
        at: [x, y],
        before: [-bend, 0.0],
        after: [bend, 0.0],
        lifts: false,
    };
    let knots = vec![
        knot(17.31, 4.77, 0.0),
        knot(93.13, 8.91, 3.37),
        knot(51.71, 66.19, 1.19),
    ];
    let piece = Piece {
        tracks: vec![Track {
            knots: knots.into(),
            is_closed: true,
        }],
        rule: Rule::Winding,
    };
    let (outlines, _) = Outlines::centered(vec![piece]).unwrap();
    let mut project = Project::new(Default::default());
    let print = 1_234_567_890_123;
    let drawing = Drawing {
        name: "Zebra.svg".into(),
        file: DrawingFile {
            path: "/art/Zebra.svg".into(),
            print,
            is_followed: true,
            scale_millionths: 1_000_000,
            names: vec!["Zebra".into()],
        },
        parts: vec![DrawnPart {
            name: "Zebra".into(),
            shape: Shape::traced(outlines),
            place: MaskVector::new(3.0, 4.0),
        }],
    };
    let length = Time::try_from_secs_f64(3.0).unwrap();
    project.add_drawing(drawing, length).unwrap();
    let track = project.add_track(TrackKind::Text, "");
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let title = ClipSpec::text("", "", range);
    let clip = project.add_clip(track, title).unwrap();
    let point = |x, y| ContourPoint {
        position: MaskVector::new(x, y),
        handle_in: MaskVector::new(-7.25, 0.5),
        handle_out: MaskVector::new(7.25, 0.0),
    };
    let contour = vec![point(-13.5, 21.5), point(33.5, 41.5), point(0.5, -51.5)];
    let template = MaskTemplate {
        contour: Contour::new(contour).unwrap(),
        ..MaskTemplate::centered(MaskShape::Contour, (1920.0, 1080.0))
    };
    let owner = MaskOwner::Clip;
    let add = MaskEdit::Add { owner, template };
    project
        .edit_clip_mask(clip, add, &Knowledge::default())
        .unwrap();
    let files = both(&project);
    for name in ["knots", "print", "contour", "names"] {
        assert_replaced(name, &files);
    }
    let text = files.1.to_string();
    for trace in ["1234567890123", "ebra", "13.5", "7.25", "3.37", "1.19"] {
        assert!(!text.contains(trace), "{trace}");
    }
    // Который из контуров замкнут и чем закрашен, видно по-прежнему.
    assert_eq!(every("closed", &files.1), every("closed", &files.0));
}

/// Предмет, за которым следили: кадры и доверие к ним остались, а как он двигался — нет.
#[test]
fn the_way_an_object_moved_is_not_there() {
    let mut scene = Scene::tilting();
    scene.follow_from(1.5, |follow| (follow.size, follow.surface) = (true, true));
    let corners = OUTLINE.corners();
    let edit = TrackingEdit::Surface {
        object: scene.object,
        edit: FitEdit::Put {
            at: scene_seconds(2.0),
            corners,
        },
    };
    let knowledge = Knowledge::default();
    scene.project.edit_tracking(edit, &knowledge).unwrap();
    let files = both(&scene.project);
    for name in ["outline", "corners", "home", "home_corners"] {
        assert_replaced(name, &files);
    }
    let path = |file: &Value| {
        let path = file["project"]["objects"][0]["path"].as_str().unwrap();
        let frames = path.split(';').map(|frame| {
            let parts: Vec<_> = frame.split(' ').map(str::to_owned).collect();
            // Мгновение, доверие и доверие к наклону — и отдельно всё остальное.
            let kept = [&parts[0], &parts[5], &parts[14]].map(String::clone);
            (kept, [&parts[1..5], &parts[6..14]].concat())
        });
        frames.collect::<Vec<_>>()
    };
    let (own, shown) = (path(&files.0), path(&files.1));
    assert!(own.len() > 1 && own.len() == shown.len());
    for (own, shown) in own.iter().zip(&shown) {
        assert_eq!(own.0, shown.0);
    }
    let moved: BTreeSet<_> = own.iter().map(|frame| &frame.1).collect();
    let still: BTreeSet<_> = shown.iter().map(|frame| &frame.1).collect();
    assert!(moved.len() > 1 && still.len() == 1);
}

/// Таблица цвета и копия своего эффекта названы в файле отпечатком содержимого. В строении они пронумерованы, а ссылки на них целы.
#[test]
fn tables_and_copies_are_numbered_and_not_fingerprinted() {
    let (mut project, clip, _) = project_with(sample_effect());
    let lut = LutSettings::restored(lut_named("Zebra"), LutInput::Screen, KnobValues::default());
    project.add_clip_effect(clip, EffectKind::Lut(lut)).unwrap();
    let (whole, blanked) = both(&project);
    let shelf = |file: &Value, shelf: &str| file["project"][shelf][0]["id"].clone();
    assert_eq!(shelf(&blanked, "luts"), "table 1");
    assert_eq!(shelf(&blanked, "effects"), "copy 1");
    assert_eq!(every("table", &blanked), ["table 1"]);
    assert!(every("copy", &blanked).iter().all(|copy| copy == "copy 1"));
    let text = blanked.to_string();
    for name in ["luts", "effects"] {
        let print = shelf(&whole, name);
        assert!(!text.contains(print.as_str().unwrap()), "{print}");
    }
}
