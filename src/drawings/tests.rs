use super::{DrawingWatch, convert::ReadDrawing, fonts_with, is_drawing, start_watch};
use crate::file_watch::{FileNews, Wanted};
use crate::model::{
    drawing::Drawing,
    settings::FrameSize,
    shape::{ShapeFill, ShapeKnob, ShapeLineInk},
    time::Time,
};
use property::KnobValue;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use svg_picture::Skipped;

fn frame() -> FrameSize {
    FrameSize::new(1920, 1080).unwrap()
}

fn read(sheet: &str, inside: &str) -> ReadDrawing {
    let file = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" {sheet}>{inside}</svg>"##);
    ReadDrawing::read(
        Path::new("/art/summit.svg"),
        file.as_bytes(),
        &fonts_with(None),
    )
    .unwrap()
}

fn square(inside: &str) -> Drawing {
    read(r#"width="100" height="100""#, inside).fitted(frame(), 0.5)
}

/// Квадратный лист встаёт посередине и занимает половину высоты, а детали — свои места на нём.
#[test]
fn a_drawing_fits_the_frame() {
    let drawing = square(r##"<rect id="Dot" x="0" y="0" width="10" height="20" fill="#f00"/>"##);
    assert_eq!(drawing.name, "summit.svg");
    let part = &drawing.parts[0];
    let area = part.shape.own_area();
    assert!((area.size.x - 54.0).abs() < 1e-2 && (area.size.y - 108.0).abs() < 1e-2);
    assert!((part.place.x + 243.0).abs() < 1e-2 && (part.place.y + 216.0).abs() < 1e-2);
}

/// Лист той же формы, что кадр, нарисован под этот кадр: он занимает его весь.
#[test]
fn a_sheet_of_the_same_form_fills_the_frame() {
    let read = read(
        r#"viewBox="0 0 192 108""#,
        r##"<rect width="192" height="108" fill="#f00"/>"##,
    );
    let size = read.fitted(frame(), 0.5).parts[0].shape.own_area().size;
    assert!((size.x - 1920.0).abs() < 0.1 && (size.y - 1080.0).abs() < 0.1);
}

/// Обводка приходит со своими концами, углами и пунктиром, а деталь без заливки пуста.
#[test]
fn a_line_keeps_its_look() {
    let drawing = square(
        r##"<path d="M10 10 L90 90" fill="none" stroke="#0000ff" stroke-width="4"
             stroke-linecap="round" stroke-linejoin="bevel" stroke-dasharray="8 3"/>"##,
    );
    let form = drawing.parts[0]
        .shape
        .form_at(Time::ZERO, Default::default(), &Default::default());
    assert!(form.fill.is_none());
    let outline = form.outline.unwrap();
    assert_eq!(outline.ink, ShapeLineInk::Color([0.0, 0.0, 1.0, 1.0]));
    assert!((outline.line.width - 21.6).abs() < 1e-3);
    assert_eq!(outline.line.cap, figures::Cap::Round);
    assert_eq!(outline.line.join, figures::Join::Cut);
    let dashes = outline.line.dashes.unwrap();
    assert!((dashes.dash - 43.2).abs() < 1e-3 && (dashes.gap - 16.2).abs() < 1e-3);
}

/// Градиент короче детали: у краёв — ровный цвет, а середина перехода там же, где в файле.
#[test]
fn a_short_gradient_keeps_its_place() {
    let drawing = square(
        r##"<linearGradient id="g" gradientUnits="userSpaceOnUse" x1="25" y1="0" x2="75" y2="0">
             <stop offset="0" stop-color="#000"/><stop offset="1" stop-color="#fff"/></linearGradient>
           <rect width="100" height="50" fill="url(#g)"/>"##,
    );
    let form = drawing.parts[0]
        .shape
        .form_at(Time::ZERO, Default::default(), &Default::default());
    let Some(ShapeFill::Linear { colors, angle }) = form.fill else {
        panic!("{:?}", form.fill);
    };
    assert!(angle.abs() < 1e-3);
    let stops: Vec<_> = colors
        .stops()
        .iter()
        .map(|stop| (stop.at, stop.color[0]))
        .collect();
    assert_eq!(stops.len(), 4, "{stops:?}");
    for ((at, tone), (wanted_at, wanted)) in
        stops
            .iter()
            .zip([(0.0, 0.0), (0.25, 0.0), (0.75, 1.0), (1.0, 1.0)])
    {
        assert!(
            (at - wanted_at).abs() < 1e-3 && (tone - wanted).abs() < 1e-3,
            "{stops:?}"
        );
    }
}

/// Градиент длиннее детали обрезан её краями: виден тот же кусок перехода.
#[test]
fn a_long_gradient_is_cut_by_the_edges() {
    let drawing = square(
        r##"<linearGradient id="g" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="100" y2="0">
             <stop offset="0" stop-color="#000"/><stop offset="1" stop-color="#fff"/></linearGradient>
           <rect x="50" width="25" height="50" fill="url(#g)"/>"##,
    );
    let gradient = drawing.parts[0]
        .shape
        .constant(ShapeKnob::FillGradient.id());
    let Some(KnobValue::Gradient(colors)) = gradient else {
        panic!("{gradient:?}");
    };
    let [first, last] = colors.stops() else {
        panic!("{colors:?}");
    };
    assert!((first.color[0] - 0.5).abs() < 0.01 && (last.color[0] - 0.75).abs() < 0.01);
}

/// Круглый градиент сбоку мы ставим посередине и говорим об этом.
#[test]
fn an_off_center_gradient_is_told() {
    let gradient = |x: i32| {
        let inside = format!(
            r##"<radialGradient id="g" gradientUnits="userSpaceOnUse" cx="{x}" cy="50" r="50">
                 <stop offset="0" stop-color="#000"/><stop offset="1" stop-color="#fff"/></radialGradient>
               <rect width="100" height="100" fill="url(#g)"/>"##
        );
        read(r#"width="100" height="100""#, &inside).skipped()
    };
    assert!(gradient(50).is_empty());
    assert!(gradient(20).contains(&Skipped::Gradients));
}

#[test]
fn drawings_are_known_by_their_names() {
    for (name, is_one) in [
        ("a.svg", true),
        ("A.SVG", true),
        ("a.svgz", true),
        ("a.png", false),
    ] {
        assert_eq!(is_drawing(Path::new(name)), is_one, "{name}");
    }
}

fn wait(watch: &DrawingWatch<()>) -> FileNews<ReadDrawing, ()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(news) = watch.news() {
            return news;
        }
        assert!(Instant::now() < deadline, "поток молчит");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Файл перечитывают, когда он изменился, исчез и вернулся, а нетронутый — один раз.
#[test]
fn a_changed_file_is_read_again() {
    let folder = crate::test_support::TempDir::new("drawings");
    let path: PathBuf = folder.path().join("logo.svg");
    let write = |side: u32| {
        let file = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="99" height="99"><rect width="{side}" height="9"/></svg>"##
        );
        std::fs::write(&path, file).unwrap();
    };
    write(5);
    let mut watch =
        start_watch(Duration::from_millis(5), fonts_with(None), Arc::new(|| {})).unwrap();
    watch.watch(vec![path.clone()]);
    let first = wait(&watch).content.unwrap().print();
    std::thread::sleep(Duration::from_millis(40));
    assert!(watch.news().is_none(), "ничего не менялось");
    write(5000);
    let second = wait(&watch);
    assert_eq!((second.wanted, &second.path), (Wanted::Watched, &path));
    assert_ne!(second.content.unwrap().print(), first);
    std::fs::remove_file(&path).unwrap();
    assert!(wait(&watch).content.is_err());
    write(5);
    assert_eq!(wait(&watch).content.unwrap().print(), first);
}

/// Графика из файла: контуры, цвета с ключами, прорисовка и память о самом файле.
#[test]
fn a_drawing_survives_a_round_trip() {
    use crate::model::{
        keyframe::KeyframeParameter,
        motion::{Edge, Leaves, MotionKind, MovePreset, Subject},
        project::{LinkPolicy, Material, MotionEdit, Project, SourceEdit},
        repaint::Shade,
        settings::ProjectSettings,
    };
    use crate::project_file::{decode, encode};
    use crate::test_support::DirectEdits;
    let file = br##"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="60">
        <path id="Ring" fill="#ff0000" fill-rule="evenodd" d="M0 0H40V40H0Z M9 9H30V30H9Z"/>
        <path id="Wave" fill="none" stroke="#00f" d="M0 50 Q45 0 90 50"/></svg>"##;
    let read = ReadDrawing::read(
        std::path::Path::new("/art/logo.svg"),
        file,
        &fonts_with(None),
    )
    .unwrap();
    let mut project = Project::new(ProjectSettings::default());
    let drawing = read.fitted(project.settings().frame_size(), 0.6);
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let id = project.add_drawing(drawing, seconds(3.0)).unwrap();
    let placed = project
        .place_material(
            Material::Compound(id),
            SourceEdit::Connect,
            Time::ZERO,
            LinkPolicy::PreserveLinks,
        )
        .unwrap();
    let clip = placed.main.clip;
    let red = Shade([255, 0, 0]).id().unwrap();
    let blue = KnobValue::Color([0.0, 0.0, 1.0, 0.5]);
    project
        .set_clip_keyframe(clip, KeyframeParameter::Paint(red), seconds(1.0), blue)
        .unwrap();
    let mut movement = MovePreset::Draw.movement(Subject::Graphic);
    movement.draw.leaves = Leaves::Lines;
    movement.draw.pen = 7.5;
    let edge = Edge::In;
    project
        .edit_clip_motion(clip, MotionEdit::Add(MotionKind::Move { edge, movement }))
        .unwrap();
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    let known = restored.compound(id).unwrap().file().unwrap();
    assert_eq!(
        (known.path.as_str(), known.names.len()),
        ("/art/logo.svg", 2)
    );
}
