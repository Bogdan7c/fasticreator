//! Строение проекта: монтаж узнаётся, а слов человека в нём нет.
use super::knobs::project_with;
use crate::{
    model::{
        creative::EffectKind,
        drawing::{Drawing, DrawingFile, DrawnPart},
        effects::BuiltInEffect,
        fixtures::FixtureId,
        keyframe::{KeyframeParameter, StyleParameter},
        knowledge::Knowledge,
        lut::LutSettings,
        mask::{Contour, ContourPoint, MaskOwner, MaskShape, MaskTemplate, MaskVector},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, MaskEdit, Project, SequenceId, TableEdit, TrackKind, TrackingEdit},
        repaint::Shade,
        shape::{Shape, ShapeEdit, ShapeKind, ShapeKnob},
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
use property::KnobValue;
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

/// Рисунок из SVG: ни его точек, ни того, какой это был файл, не узнать. У контура маски точек столько же, но стоят они иначе.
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
    for name in ["print", "contour", "names"] {
        assert_replaced(name, &files);
    }
    let text = files.1.to_string();
    for trace in ["1234567890123", "ebra", "13.5", "7.25", "3.37", "1.19"] {
        assert!(!text.contains(trace), "{trace}");
    }
}

/// Деталь рисунка: имя, место середины, стороны и цвет. Все детали здесь — отдельные прямоугольники, как в простом SVG.
type Part = (&'static str, [f64; 2], [f64; 2], [f32; 3]);

/// Проект с таким рисунком. Детали в нём ещё и правила рука: одну сдвинули, размыли и раскрасили по ключам, другую к ней привязали, а копию
/// графики перекрасили.
fn poster(parts: [Part; 3]) -> Project {
    let drawn = parts.map(|(name, at, [width, height], [red, green, blue])| {
        let corner = |x: f64, y: f64| Knot {
            at: [width * x, height * y],
            ..Knot::default()
        };
        let corners = vec![
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        ];
        let piece = Piece {
            tracks: vec![Track {
                knots: corners.into(),
                is_closed: true,
            }],
            rule: Rule::Winding,
        };
        let (outlines, _) = Outlines::centered(vec![piece]).unwrap();
        let mut shape = Shape::traced(outlines);
        let color = KnobValue::Color([red, green, blue, 1.0]);
        let fill = ShapeKnob::FillColor.id();
        shape.edit(ShapeEdit::Values([(fill, color)].into()));
        DrawnPart {
            name: name.to_owned(),
            shape,
            place: MaskVector::new(at[0] as f32, at[1] as f32),
        }
    });
    let length = Time::try_from_secs_f64(3.0).unwrap();
    let mut project = Project::new(Default::default());
    let drawing = Drawing {
        name: "Poster".to_owned(),
        file: DrawingFile {
            path: "/art/poster.svg".to_owned(),
            print: 1,
            is_followed: true,
            // Лист вписали в кадр: по масштабу узнают его размер.
            scale_millionths: (parts[0].2[0] * 1e6) as u64,
            names: parts.map(|part| part.0.to_owned()).into(),
        },
        parts: drawn.into(),
    };
    let compound = project.add_drawing(drawing, length).unwrap();
    project
        .enter_sequence(SequenceId::Compound(compound))
        .unwrap();
    let tracks = project.tracks().iter();
    let details: Vec<_> = tracks.map(|track| track.clips()[0].id()).collect();
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    project.add_clip_effect(details[0], blur).unwrap();
    let across = KeyframeParameter::Style(StyleParameter::PositionX);
    let place = parts[1].1[0] as f32;
    project
        .set_clip_keyframe(details[0], across, Time::ZERO, place)
        .unwrap();
    project
        .set_clip_parent(
            details[1],
            Some(details[0]),
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap();
    project.enter_sequence(SequenceId::Root).unwrap();
    let known = project.compound(compound).unwrap();
    let copy = ClipSpec::compound(known, Time::ZERO).unwrap();
    let track = project.add_track(TrackKind::Text, "");
    let copy = project.add_clip(track, copy).unwrap();
    let [red, green, blue] = parts[0].3;
    let own = Shade::of([red, green, blue, 1.0]).id().unwrap();
    let green = KnobValue::Color([0.0, 1.0, 0.0, 1.0]);
    project.repaint_clip(copy, &[(own, green)].into()).unwrap();
    project
}

/// От рисунка остаётся только то, что он есть, сколько в нём деталей и какого они рода. По местам, размерам и цветам деталей его собрали бы
/// заново, поэтому строения двух совсем разных рисунков неотличимы.
#[test]
fn a_drawing_leaves_only_the_count_and_the_kind_of_its_parts() {
    let one = poster([
        ("Roof", [-31.5, 14.25], [120.5, 33.25], [0.9, 0.2, 0.1]),
        ("Wall", [71.75, -9.5], [44.5, 61.75], [0.3, 0.7, 0.2]),
        ("Door", [5.25, 81.5], [17.5, 23.25], [0.1, 0.4, 0.8]),
    ]);
    let other = poster([
        (
            "A long name",
            [211.5, -87.25],
            [9.5, 310.75],
            [0.2, 0.5, 0.6],
        ),
        ("B", [-63.5, 19.75], [205.25, 12.5], [0.8, 0.8, 0.1]),
        ("Third", [47.25, 3.5], [71.5, 90.25], [0.4, 0.1, 0.5]),
    ]);
    let texts = [&one, &other].map(|project| {
        let text = blank(project).unwrap().text;
        String::from_utf8(text).unwrap()
    });
    assert_eq!(texts[0], texts[1]);
    let (_, shown) = both(&one);
    let inside = &shown["project"]["compounds"][0];
    let details = inside["tracks"].as_array().unwrap().iter();
    let kinds = details.map(|track| track["clips"][0]["content"]["shape"].clone());
    assert_eq!(kinds.collect::<Vec<_>>(), ["drawing", "drawing", "drawing"]);
    // Копию графики перекрасили: это видно, а какой цвет был внутри — нет.
    let copy = &shown["project"]["tracks"][0]["clips"][0];
    let painted = copy["repaint"]["values"].as_object().unwrap();
    assert_eq!(painted.keys().collect::<Vec<_>>(), ["paint-000001"]);
}

/// Деталь без своих контуров: узнают её по памяти о файле, а размер и цвет у неё оттуда же.
#[test]
fn a_part_without_outlines_is_still_a_part() {
    let mut shape = Shape::new(ShapeKind::Rectangle);
    let width = (ShapeKnob::Width.id(), KnobValue::from(417.25));
    shape.edit(ShapeEdit::Values([width].into()));
    let drawing = Drawing {
        name: "Poster".to_owned(),
        file: DrawingFile {
            path: "/art/poster.svg".to_owned(),
            print: 1,
            is_followed: true,
            scale_millionths: 1_000_000,
            names: vec!["Roof".to_owned()],
        },
        parts: vec![DrawnPart {
            name: "Roof".to_owned(),
            shape,
            place: MaskVector::new(3.0, 4.0),
        }],
    };
    let mut project = Project::new(Default::default());
    let length = Time::try_from_secs_f64(3.0).unwrap();
    project.add_drawing(drawing, length).unwrap();
    let (whole, shown) = both(&project);
    assert!(whole.to_string().contains("417.25"));
    assert!(!shown.to_string().contains("417.25"), "{shown}");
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
