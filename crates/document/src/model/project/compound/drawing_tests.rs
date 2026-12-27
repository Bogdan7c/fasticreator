use super::*;
use crate::model::{
    drawing::Drawing,
    mask::MaskVector,
    settings::ProjectSettings,
    shape::{ShapeEdit, ShapeKind, ShapeKnob},
};
use property::{Id, KnobValue};

fn color(red: f32) -> KnobValue {
    KnobValue::Color([red, 0.0, 0.0, 1.0])
}

const FILL: ShapeKnob = ShapeKnob::FillColor;

/// Рисунок из деталей: имя, цвет и место.
fn drawing(print: u64, parts: &[(&str, f32, f32)]) -> Drawing {
    let parts = parts.iter().map(|(name, red, x)| {
        let mut shape = Shape::new(ShapeKind::Rectangle);
        shape.edit(ShapeEdit::Values([(FILL.id(), color(*red))].into()));
        DrawnPart {
            name: (*name).to_owned(),
            shape,
            place: MaskVector::new(*x, 0.0),
        }
    });
    let parts: Vec<_> = parts.collect();
    Drawing {
        name: "logo.svg".into(),
        file: DrawingFile {
            path: "/art/logo.svg".into(),
            print,
            is_followed: true,
            scale_millionths: 1_000_000,
            names: parts.iter().map(|part| part.name.clone()).collect(),
        },
        parts,
    }
}

fn length() -> Time {
    Time::try_from_secs_f64(3.0).unwrap()
}

fn imported(parts: &[(&str, f32, f32)]) -> (Project, CompoundId) {
    let mut project = Project::new(ProjectSettings::default());
    let id = project.add_drawing(drawing(1, parts), length()).unwrap();
    (project, id)
}

/// Что лежит внутри, сверху вниз: имя, цвет и место.
fn inside(project: &Project, id: CompoundId) -> Vec<(String, KnobValue, f32)> {
    let montage = project.montage(SequenceId::Compound(id)).unwrap();
    let clips = montage.tracks().iter().flat_map(Track::clips);
    clips
        .map(|clip| {
            let shape = clip.shape().unwrap();
            let fill = shape.constant(FILL.id()).unwrap().clone();
            (clip.name().to_owned(), fill, clip.style().pos_x)
        })
        .collect()
}

fn part(project: &Project, id: CompoundId, name: &str) -> ClipId {
    let montage = project.montage(SequenceId::Compound(id)).unwrap();
    let mut clips = montage.clips();
    clips.find(|clip| clip.name() == name).unwrap().id()
}

fn edit_inside(project: &mut Project, id: CompoundId, edit: impl FnOnce(&mut Project)) {
    project.in_sequence(SequenceId::Compound(id), edit).unwrap();
}

/// Ввезённый рисунок — графика: детали под своими именами, верхняя сверху.
#[test]
fn an_imported_drawing_is_a_graphic() {
    let (mut project, id) = imported(&[("Hills", 0.1, -5.0), ("Sun", 0.2, 5.0)]);
    let names: Vec<_> = inside(&project, id).into_iter().map(|one| one.0).collect();
    assert_eq!(names, ["Sun", "Hills"]);
    let known = project.compound(id).unwrap();
    assert_eq!((known.name(), known.length()), ("logo.svg", length()));
    assert!(project.is_graphic(id) && known.streams().video && !known.streams().audio);
    let twin = project.add_drawing(drawing(1, &[("Sun", 0.2, 0.0)]), length());
    let twin = project.compound(twin.unwrap()).unwrap();
    assert_eq!(twin.name(), "logo.svg 2");
    let nothing = project.add_drawing(drawing(1, &[]), length());
    assert!(nothing.is_err());
}

/// Нетронутое меняется вслед за файлом, а цвет и место, которые поставила рука, остаются.
#[test]
fn an_update_keeps_what_the_hand_changed() {
    let (mut project, id) = imported(&[("Hills", 0.1, -5.0), ("Sun", 0.2, 5.0)]);
    let (hills, sun) = (part(&project, id, "Hills"), part(&project, id, "Sun"));
    edit_inside(&mut project, id, |project| {
        let red = ShapeEdit::Values([(FILL.id(), color(0.9))].into());
        project.edit_clip_shape(hills, red).unwrap();
        let mut style = project.clip(sun).unwrap().style().clone();
        style.pos_x = 77.0;
        project
            .set_clip_style(sun, style, &Knowledge::default())
            .unwrap();
    });
    let fresh = drawing(2, &[("Hills", 0.3, -6.0), ("Sun", 0.4, 6.0)]);
    let update = project
        .update_drawing(id, fresh, &Knowledge::default())
        .unwrap();
    assert_eq!(update, DrawingUpdate::default());
    assert_eq!(
        inside(&project, id),
        [
            ("Sun".into(), color(0.4), 77.0),
            ("Hills".into(), color(0.9), -6.0)
        ]
    );
    assert_eq!(project.compound(id).unwrap().file().unwrap().print, 2);
    // Тот же файл ещё раз: своё по-прежнему своё.
    let again = drawing(3, &[("Hills", 0.5, -6.0), ("Sun", 0.4, 6.0)]);
    project
        .update_drawing(id, again, &Knowledge::default())
        .unwrap();
    assert_eq!(inside(&project, id)[1].1, color(0.9));
}

/// Новая деталь встаёт на своё место в стопке, исчезнувшая уходит, а тронутая остаётся и названа.
#[test]
fn parts_come_and_go_with_the_file() {
    let (mut project, id) = imported(&[("A", 0.1, 0.0), ("B", 0.2, 0.0), ("C", 0.3, 0.0)]);
    let last = part(&project, id, "C");
    edit_inside(&mut project, id, |project| {
        let red = ShapeEdit::Values([(FILL.id(), color(0.9))].into());
        project.edit_clip_shape(last, red).unwrap();
    });
    let fresh = drawing(2, &[("A", 0.1, 0.0), ("New", 0.5, 0.0), ("Top", 0.6, 0.0)]);
    let update = project
        .update_drawing(id, fresh, &Knowledge::default())
        .unwrap();
    assert_eq!((update.added, update.removed), (2, 1));
    assert_eq!(update.orphans, ["C"]);
    let names: Vec<_> = inside(&project, id).into_iter().map(|one| one.0).collect();
    assert_eq!(names, ["C", "Top", "New", "A"]);
    let montage = project.montage(SequenceId::Compound(id)).unwrap();
    assert_eq!(montage.tracks().len(), 4, "пустых дорожек не осталось");
}

/// Деталь, которую человек убрал, обновление не возвращает.
#[test]
fn a_deleted_part_does_not_come_back() {
    let (mut project, id) = imported(&[("A", 0.1, 0.0), ("B", 0.2, 0.0)]);
    let gone = part(&project, id, "B");
    edit_inside(&mut project, id, |project| {
        let (keep, ignore) = (GapPolicy::Keep, LinkPolicy::IgnoreLinks);
        project
            .delete_clips(&[gone], keep, ignore, &Knowledge::default())
            .unwrap();
    });
    let fresh = drawing(2, &[("A", 0.3, 0.0), ("B", 0.2, 0.0)]);
    let update = project
        .update_drawing(id, fresh, &Knowledge::default())
        .unwrap();
    assert_eq!(update, DrawingUpdate::default());
    assert_eq!(inside(&project, id).len(), 1);
}

/// Ключи на детали — это правка рукой: ни они, ни сама деталь от обновления не пропадают.
#[test]
fn keyed_parts_survive() {
    let (mut project, id) = imported(&[("A", 0.1, 0.0)]);
    let clip = part(&project, id, "A");
    let key = |knob: Id| KeyframeParameter::Shape(knob);
    edit_inside(&mut project, id, |project| {
        project
            .set_clip_keyframe(clip, key(FILL.id()), Time::ZERO, color(1.0))
            .unwrap();
    });
    let update = project.update_drawing(id, drawing(2, &[("Z", 0.2, 0.0)]), &Knowledge::default());
    assert_eq!(update.unwrap().orphans, ["A"]);
    let shown = project.montage(SequenceId::Compound(id)).unwrap();
    let kept = shown.clips().find(|one| one.id() == clip).unwrap();
    assert!(kept.keyframe_track(key(FILL.id())).is_some());
}

/// Без файла обновлять нечего, а выключатель меняет только себя.
#[test]
fn only_a_graphic_with_a_file_follows_it() {
    let (mut project, id) = imported(&[("A", 0.1, 0.0)]);
    let before = inside(&project, id);
    assert_eq!(
        project.follow_drawing_file(id, true),
        Ok(EditOutcome::Unchanged)
    );
    assert_eq!(
        project.follow_drawing_file(id, false),
        Ok(EditOutcome::Changed)
    );
    assert!(!project.compound(id).unwrap().file().unwrap().is_followed);
    assert_eq!(inside(&project, id), before);
    project.set_drawing_file(id, None);
    let error = Err(ClipOpError::CompoundNotFound);
    assert_eq!(project.follow_drawing_file(id, true), error);
    let update = project.update_drawing(id, drawing(2, &[("A", 0.1, 0.0)]), &Knowledge::default());
    assert_eq!(update, Err(ClipOpError::CompoundNotFound));
}

/// Точка вращения стоит в середине рисунка и переезжает вместе с ней, но поставленная рукой — нет.
#[test]
fn the_pivot_follows_the_middle() {
    use crate::model::project::{Material, SourceEdit};
    for by_hand in [false, true] {
        let (mut project, id) = imported(&[("A", 0.1, 100.0)]);
        let links = LinkPolicy::IgnoreLinks;
        let placed = project
            .place_material(
                Material::Compound(id),
                SourceEdit::Connect,
                Time::ZERO,
                links,
                &Knowledge::default(),
            )
            .unwrap();
        let clip = placed.main.clip;
        let pivot = |project: &Project| project.clip(clip).unwrap().style().pivot;
        assert_eq!(pivot(&project), MaskVector::new(100.0, 0.0));
        if by_hand {
            let corner = MaskVector::new(7.0, 7.0);
            project
                .set_clip_pivot(clip, corner, Time::ZERO, &Knowledge::default())
                .unwrap();
        }
        project
            .update_drawing(id, drawing(2, &[("A", 0.1, 300.0)]), &Knowledge::default())
            .unwrap();
        let wanted = if by_hand { [7.0, 7.0] } else { [300.0, 0.0] };
        assert_eq!([pivot(&project).x, pivot(&project).y], wanted);
    }
}

/// «Дом» детали — её место и вид в файле, а не середина кадра и заводской цвет.
#[test]
fn a_part_goes_home_to_its_file() {
    let (mut project, id) = imported(&[("A", 0.1, 100.0)]);
    let clip = part(&project, id, "A");
    edit_inside(&mut project, id, |project| {
        let red = ShapeEdit::Values([(FILL.id(), color(0.9))].into());
        project.edit_clip_shape(clip, red).unwrap();
        project.edit_clip_shape(clip, ShapeEdit::Reset).unwrap();
        let home = project.clip(clip).unwrap().home_place();
        assert_eq!(home, MaskVector::new(100.0, 0.0));
    });
    assert_eq!(inside(&project, id), [("A".into(), color(0.1), 100.0)]);
}
