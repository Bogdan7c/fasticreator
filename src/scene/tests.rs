//! Сценарий собирает настоящий проект: он сохраняется, открывается и правится, как собранный руками.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::{
    model::{
        keyframe::{KeyframeParameter, StyleParameter},
        mask::MaskVector,
        project::Clip,
        shape::{ShapeFill, ShapeKind},
        time::Time,
    },
    project_file::{decode, encode},
};

/// С чем сценарий собирает сама программа.
fn usual() -> Usual {
    crate::usual_of_scenes()
}

fn built(source: &str) -> Project {
    built_by(source, Path::new("/"), usual()).unwrap_or_else(|reason| panic!("{reason}"))
}

fn refusal(source: &str) -> String {
    built_by(source, Path::new("/"), usual()).expect_err("сценарий с ошибкой собрался")
}

/// Клипы снизу вверх.
fn clips(project: &Project) -> Vec<&Clip> {
    let tracks = project.tracks().iter().rev();
    tracks.flat_map(|track| track.clips()).collect()
}

fn seconds(seconds: f64) -> Time {
    Time::try_from_secs_f64(seconds).unwrap()
}

#[test]
fn a_built_scene_is_an_ordinary_project() {
    let project = built(
        "scene({ width: 1080, height: 1920, fps: 60, length: 4 });
         const plate = rect({ at: [100, -200], size: [600, 200], fill: '#336699', rotation: 10 });
         text('Anna', { start: 1, color: '#fff' }).enter('pop', { length: 0.5, by: 'letter' });",
    );
    assert_eq!(project.settings().frame_size().height(), 1920);
    let clips = clips(&project);
    let [plate, title] = clips.as_slice() else {
        panic!("клипов {}", clips.len());
    };
    let shape = plate.shape().unwrap();
    assert_eq!(shape.kind(), ShapeKind::Rectangle);
    assert_eq!(plate.style().middle(), MaskVector::new(100.0, -200.0));
    assert_eq!(plate.style().rotation, 10.0);
    assert_eq!((plate.start(), plate.end()), (Time::ZERO, seconds(4.0)));
    let fill = shape.form_at(Time::ZERO, MaskVector::default(), &Default::default());
    let Some(ShapeFill::Color(color)) = fill.fill else {
        panic!("заливка не цветом");
    };
    assert_eq!(color, [0.2, 0.4, 0.6, 1.0]);
    assert_eq!(title.name(), "Anna");
    assert_eq!(title.start(), seconds(1.0));
    assert_eq!(title.motions().as_slice().len(), 1);
    // Файл, который запишет сборщик, открывается тем же проектом.
    let again = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(again.tracks(), project.tracks());
}

#[test]
fn what_is_made_later_lies_higher() {
    let project = built("for (let i = 0; i < 4; i++) ellipse({ at: [i * 10, 0] });");
    let places: Vec<_> = clips(&project)
        .iter()
        .map(|clip| clip.style().middle().x)
        .collect();
    assert_eq!(places, [0.0, 10.0, 20.0, 30.0]);
}

#[test]
fn keys_say_where_the_middle_is_even_with_another_pivot() {
    let project = built(
        "const parts = [rect({ at: [300, 0], size: [100, 100] }), ellipse({ at: [500, 0], size: [100, 100] })];
         graphic(parts, { at: [0, 100] }).keys('at', { 0: [0, 100], 1: [50, 100] }).key('scale', 0, 50);",
    );
    let [graphic] = clips(&project)[..] else {
        panic!("в графику сложилось не всё");
    };
    let track = graphic.keyframe_track(KeyframeParameter::Position);
    assert_eq!(track.map(|track| track.keys().len()), Some(2));
    // Видимая середина стояла в 400, а графика целиком сдвинулась так, что середина пришла в ноль.
    let (at_first, later) = (
        graphic.evaluated_style_at(Time::ZERO),
        graphic.evaluated_style_at(seconds(1.0)),
    );
    let place = |style: &crate::model::clip_style::ClipStyle| style.pivot_place();
    assert_eq!(place(&at_first), MaskVector::new(0.0, 100.0));
    assert_eq!(place(&later), MaskVector::new(50.0, 100.0));
    let scale = KeyframeParameter::Style(StyleParameter::Scale);
    assert!(graphic.keyframe_track(scale).is_some());
}

#[test]
fn a_shape_becomes_another_and_a_line_keeps_its_ends() {
    let project = built(
        "ellipse({ size: [200, 200] }).keys('kind', { 0: 'ellipse', 1: 'star' });
         arrow([-300, 50], [100, -150], { line: '#ff0000', outlineWidth: 12 });
         pen([[0, 0], [100, 50], [200, 0]], { smooth: true });",
    );
    let clips = clips(&project);
    let circle = clips[0].shape().unwrap();
    assert_eq!(circle.kind_at(seconds(1.0)), ShapeKind::Star);
    // Середина стрелки — между её концами.
    assert_eq!(clips[1].style().middle(), MaskVector::new(-100.0, -50.0));
    assert_eq!(clips[2].shape().unwrap().path().unwrap().points().len(), 3);
}

#[test]
fn clips_are_tied_to_each_other() {
    let project = built(
        "const name = text('A long name');
         const plate = rect({ fill: '#000000' }).fits(name);
         name.belongsTo(plate);
         const photo = rect({ fill: '#ffffff' }).insideOf(name, { invert: true });",
    );
    let clips = clips(&project);
    let found = |suits: &dyn Fn(&Clip) -> bool| -> &Clip {
        clips.iter().copied().find(|clip| suits(clip)).unwrap()
    };
    let name = found(&|clip| clip.shape().is_none());
    let plate = found(&|clip| clip.shape().is_some_and(|shape| !shape.wraps().is_empty()));
    let photo = found(&|clip| clip.matte().is_some());
    assert_eq!(plate.shape().unwrap().wraps(), [vec![name.id()]]);
    let owner = name.belonging().map(|own| own.pieces.clone());
    assert_eq!(owner, Some(vec![plate.id()]));
    let matte = photo.matte().unwrap();
    assert_eq!(
        (matte.pieces.as_slice(), matte.is_inverted),
        (&[name.id()][..], true)
    );
    // Плашка написана в сценарии позже титра, но закрыть его собой не может.
    let row = |clip: &Clip| {
        let mut tracks = project.tracks().iter();
        tracks.position(|track| track.clip(clip.id()).is_some())
    };
    assert!(row(plate) > row(name));
}

#[test]
fn a_mistake_names_its_line_and_what_would_fit() {
    let cases = [
        (
            "rect();\nrect({ colour: 1 });",
            "line 2: there is no `colour` here, use one of start, length, at",
        ),
        (
            "rect({ corners: 'big' });",
            "line 1: `corners` does not take \"big\", it needs a number",
        ),
        (
            "text('a').enter('fly');",
            "line 1: there is no motion \"fly\", use one of fade",
        ),
        ("text('a').key('opacity', 99, 5);", "line 1:"),
        (
            "rect().belongsTo(5);",
            "line 1: the parent must be something the script has made",
        ),
        (
            "text('a', { style: 'fancy' });",
            "line 1: there is no `fancy` here, use one of plain",
        ),
        (
            "rect({ length: 0 });",
            "line 1: `length` must be longer than nothing",
        ),
        (
            "rect();\n\nscene({});",
            "line 3: scene() must come before everything else",
        ),
        ("file('missing.mp4');", "line 1:"),
        (
            "const a = rect(); graphic([a]);\na.enter('fade');",
            "line 2: this clip is inside a graphic",
        ),
    ];
    for (source, wanted) in cases {
        let reason = refusal(source);
        assert!(reason.starts_with(wanted), "{source}\n→ {reason}");
    }
}

#[test]
fn a_bar_grows_from_its_pivot() {
    let project = built(
        "rect({ at: [50, 300], pivot: [0, 100], size: [80, 200] }).keys('height', { 0: 0, 1: 200 }, 'linear');",
    );
    let [bar] = clips(&project)[..] else {
        panic!("столбик не один");
    };
    for (at, tall) in [(0.0, 0.0), (0.5, 100.0), (1.0, 200.0)] {
        let area =
            crate::engine::area_on_frame(&project, &[bar.id()], seconds(at), &Knowledge::default());
        let Some(area) = area else {
            // Нулевой столбик ничего не занимает.
            assert_eq!(tall, 0.0);
            continue;
        };
        assert!((area.size.y - tall).abs() < 0.5, "{at}: {area:?}");
        assert!(
            (area.center.y + area.size.y / 2.0 - 300.0).abs() < 0.5,
            "{at}: {area:?}"
        );
    }
}

/// Две строки разной длины с одинаковым `at` встают ровно в столбик, а плашка ложится вокруг них.
#[test]
fn texts_line_up_by_their_edges() {
    let project = built(
        "const plate = rect({ fill: '#000000' });
         const name = text('Maria Lopez', { at: [-500, 300], size: 64, align: 'left' });
         const role = text('Marine biologist and diver', { at: [-500, 380], size: 36, align: 'left' });
         plate.fits(name, role, { padding: [40, 20] });
         text('Right', { at: [500, 0], align: 'right' });",
    );
    let ids: Vec<_> = clips(&project).iter().map(|clip| clip.id()).collect();
    let edges = |index: usize| {
        let area = crate::engine::area_on_frame(
            &project,
            &[ids[index]],
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap();
        let half = area.size.x / 2.0;
        (area.center.x - half, area.center.x + half)
    };
    let [plate, name, role, right] = [0, 1, 2, 3].map(edges);
    assert!((name.0 + 500.0).abs() < 1.0, "{name:?}");
    assert!((role.0 + 500.0).abs() < 1.0, "{role:?}");
    assert!((right.1 - 500.0).abs() < 1.0, "{right:?}");
    assert!((plate.0 + 540.0).abs() < 8.0, "{plate:?}");
    assert!(
        (plate.1 - name.1.max(role.1) - 40.0).abs() < 8.0,
        "{plate:?}"
    );
}

/// Прогон на каждую ошибку — это минуты для агента: он видит все сразу, но без повторов о том, что от
/// несделанного зависело.
#[test]
fn every_mistake_is_told_at_once() {
    let reason = refusal(
        "const a = rect({ radius: 5 });
         a.enter('fade');
         graphic([a]).key('opacity', 0, 0);
         text('x', { duration: 5 });
         rect({ corners: 5 });",
    );
    let lines: Vec<_> = reason
        .lines()
        .map(|line| line.split(':').next().unwrap())
        .collect();
    assert_eq!(lines, ["line 1", "line 4"], "{reason}");
}

#[test]
fn a_shape_knows_what_it_will_become() {
    let project = built(
        "ellipse({ start: 1, arcStart: 90, sweep: 180 })
             .keys('kind', { 0: 'ellipse', 1: 'star', 2: 'polygon' })
             .set({ tips: 7, sides: 6 })
             .keys('fill', { 0: '#ff0000', 1: '#0000ff' }, 'linear');",
    );
    let clips = clips(&project);
    let shape = clips[0].shape().unwrap();
    let number = |name: &str| shape.value_at(property::Id::new(name).unwrap(), Time::ZERO);
    assert_eq!(clips[0].start(), seconds(1.0));
    assert_eq!(number("start"), Some(90.0.into()));
    assert_eq!(number("tips"), Some(7.0.into()));
    assert_eq!(shape.kind_at(seconds(2.0)), ShapeKind::Polygon);
    let halfway = shape.value_at(property::Id::new("fill_color").unwrap(), seconds(0.5));
    assert_eq!(
        halfway,
        Some(property::KnobValue::Color([0.5, 0.0, 0.5, 1.0]))
    );
    // Просто круг о лучах не знает и говорит об этом, а не молчит.
    assert!(refusal("ellipse({ tips: 7 });").starts_with("line 1: there is no `tips`"));
}

/// Справка не врёт: всё, что в ней названо ручкой фигуры или титра, сценарий принимает.
#[test]
fn the_handbook_names_only_what_works() {
    let handbook = handbook::handbook();
    let about = |heading: &str| {
        let part = handbook.split(heading).nth(1).unwrap();
        let part = part.split("\n#").next().unwrap();
        let names = part
            .lines()
            .filter_map(|line| line.strip_prefix("- `")?.split('`').next());
        names.map(str::to_owned).collect::<Vec<_>>()
    };
    let mut checked = 0;
    for word in ["rect", "ellipse", "polygon", "star", "callout"] {
        for name in about(&format!("\n### {word}\n")) {
            if name == "also as above" {
                continue;
            }
            // Заведомо негодное значение: имя верное, если отказ говорит о значении, а не об имени.
            let reason = refusal(&format!("{word}({{ {name}: {{}} }});"));
            assert!(reason.contains("does not take"), "{word} {name}: {reason}");
            checked += 1;
        }
    }
    for name in about("\n## Options of text\n") {
        let reason = refusal(&format!("text('a', {{ {name}: {{}} }});"));
        assert!(
            reason.contains("does not take") || reason.contains("needs"),
            "{name}: {reason}"
        );
        checked += 1;
    }
    assert!(checked > 50, "проверено {checked}");
}

/// Примеры из репозитория собираются: по ним учатся и люди, и агенты.
#[test]
fn the_examples_build() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/scenes");
    let files = std::fs::read_dir(&folder)
        .unwrap()
        .map(|file| file.unwrap().path());
    let scripts = files.filter(|path| path.extension().is_some_and(|kind| kind == "js"));
    let mut built = 0;
    for script in scripts {
        let source = std::fs::read_to_string(&script).unwrap();
        let project = built_by(&source, &folder, usual());
        let project = project.unwrap_or_else(|reason| panic!("{}: {reason}", script.display()));
        assert!(clips(&project).len() > 1, "{}", script.display());
        built += 1;
    }
    assert!(built >= 4, "собрано {built}");
}
