use super::*;
use crate::model::{
    clip_style::ClipStyle,
    project::{ClipSpec, EditOutcome, GapPolicy, LinkPolicy, TrackKind},
    ruler::untouched_area,
    shape::{Shape, ShapeEdit, ShapeKnob},
    text::{Overflow, TextEdit, TextParameter},
    time::TimeRange,
};
use effect_catalog::KnobValues;
use property::KnobValue;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Плашка, а над ней имя и должность, каждое на своей дорожке.
struct Scene {
    project: Project,
    plate: ClipId,
    name: ClipId,
    role: ClipId,
}

impl Scene {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let range = |from, to| TimeRange::new(secs(from), secs(to)).unwrap();
        let mut title = |text: &str, y: f32, from: f64| {
            let track = project.add_track(TrackKind::Text, "T");
            let mut style = ClipStyle::default();
            style.put_middle(MaskVector::new(-300.0, y));
            let spec = ClipSpec::text(text, text, range(from, 5.0)).with_style(style);
            project.add_clip(track, spec).unwrap()
        };
        let name = title("Anna", 200.0, 0.0);
        let role = title("Editor", 320.0, 1.0);
        let track = project.add_track(TrackKind::Text, "Plate");
        let plate = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range(0.0, 5.0));
        let plate = project.add_clip(track, plate).unwrap();
        Self {
            project,
            plate,
            name,
            role,
        }
    }

    fn wrap(&mut self, titles: &[ClipId]) {
        let at = secs(2.0);
        let frames =
            frames_when_wrapped(&self.project, self.plate, titles, at, &Knowledge::default())
                .unwrap();
        let wrapped =
            self.project
                .wrap_titles(self.plate, titles, frames, at, &Knowledge::default());
        assert_eq!(wrapped, Ok(EditOutcome::Changed));
    }

    /// То же с отступом 26 и 18, какого бы размера буквы ни были.
    fn wrap_tightly(&mut self, titles: &[ClipId]) {
        self.wrap(titles);
        self.set_padding(26.0, 18.0);
    }

    /// Рамка клипа на экране в кадре проекта: середина и размер.
    fn seen(&self, clip: ClipId, at: f64) -> LaidArea {
        let clip = self.project.clip(clip).unwrap();
        let sights = self.project.sights_of(clip.id(), &Knowledge::default());
        let area = match clip.shape() {
            Some(_) => shape_area(clip, secs(at), &sights),
            None => letters_box(clip, secs(at), sights.frame()),
        };
        let style = clip.shown_style_at(secs(at), &sights);
        LaidArea::around(area.unwrap().corners().map(|it| style.on_frame(it))).unwrap()
    }

    fn write(&mut self, clip: ClipId, text: &str) {
        let edit = TextEdit::Write(text.to_owned());
        self.project
            .edit_clip_text(clip, edit, &Knowledge::default())
            .unwrap();
    }

    fn set_padding(&mut self, across: f32, down: f32) {
        let padding = KnobValue::Vector2([across, down]);
        let values = KnobValues::from_iter([(ShapeKnob::Padding.id(), padding)]);
        let edit = ShapeEdit::Values(values);
        self.project.edit_clip_shape(self.plate, edit).unwrap();
    }
}

fn near(one: f32, other: f32) {
    assert!((one - other).abs() < 0.1, "{one} вместо {other}");
}

/// Плашка держит отступы 26 и 18 от букв, а имя длиннее — и она шире.
#[test]
fn a_plate_grows_with_its_text() {
    let mut scene = Scene::new();
    scene.wrap_tightly(&[scene.name]);
    let (plate, name) = (scene.seen(scene.plate, 2.0), scene.seen(scene.name, 2.0));
    near(plate.size.x, name.size.x + 52.0);
    near(plate.size.y, name.size.y + 36.0);
    near(plate.center.x, name.center.x);
    near(plate.center.y, name.center.y);

    scene.write(scene.name, "Anna Konstantinopolskaya");
    let (longer, name) = (scene.seen(scene.plate, 2.0), scene.seen(scene.name, 2.0));
    assert!(
        longer.size.x > plate.size.x * 2.0,
        "{longer:?} против {plate:?}"
    );
    near(longer.size.x, name.size.x + 52.0);
    near(longer.size.y, plate.size.y);

    scene.set_padding(40.0, 10.0);
    near(scene.seen(scene.plate, 2.0).size.x, name.size.x + 80.0);
}

/// Хвосты букв середину не сдвигают: плашка вокруг «Anna» и «Aggy» одной высоты.
#[test]
fn tails_of_letters_do_not_move_the_plate() {
    let mut scene = Scene::new();
    scene.wrap_tightly(&[scene.name]);
    let plain = scene.seen(scene.plate, 2.0);
    scene.write(scene.name, "Aggypq");
    let tailed = scene.seen(scene.plate, 2.0);
    near(plain.size.y, tailed.size.y);
    near(plain.center.y, tailed.center.y);
}

/// Двух титров хватает на одну плашку, и пока второй ещё не появился, она уже для обоих.
#[test]
fn a_plate_holds_two_titles_from_the_first_frame() {
    let mut scene = Scene::new();
    scene.wrap_tightly(&[scene.name, scene.role]);
    let (name, role) = (scene.seen(scene.name, 2.0), scene.seen(scene.role, 2.0));
    let both = LaidArea::around(name.corners().into_iter().chain(role.corners())).unwrap();
    let plate = scene.seen(scene.plate, 2.0);
    near(plate.size.y, both.size.y + 36.0);
    near(plate.center.y, both.center.y);
    assert_eq!(scene.seen(scene.plate, 0.0), plate);
}

/// Плашку двигают, поворачивают и увеличивают — титр едет вместе с ней, а она всё так же облегает его.
#[test]
fn the_text_goes_with_the_plate_and_still_fits() {
    let mut scene = Scene::new();
    scene.wrap_tightly(&[scene.name]);
    let before = scene.seen(scene.plate, 2.0);
    let mut style = scene.project.clip(scene.plate).unwrap().style().clone();
    style.pos_x += 200.0;
    style.set_scale_axes(150.0, 150.0);
    scene
        .project
        .set_clip_style(scene.plate, style, &Knowledge::default())
        .unwrap();
    let (plate, name) = (scene.seen(scene.plate, 2.0), scene.seen(scene.name, 2.0));
    near(plate.size.x, before.size.x * 1.5);
    near(plate.size.x, name.size.x + 52.0 * 1.5);
    near(plate.center.x, before.center.x + 200.0);
    near(plate.center.x, name.center.x);
    near(plate.center.y, name.center.y);
}

/// Титр подвинули — плашка за ним. Размер вернули в руки — плашка и титр остались, где были.
#[test]
fn the_plate_follows_a_moved_title_until_it_is_let_go() {
    let mut scene = Scene::new();
    scene.wrap_tightly(&[scene.name]);
    let mut style = scene.project.clip(scene.name).unwrap().style().clone();
    style.pos_x += 120.0;
    scene
        .project
        .set_clip_style(scene.name, style, &Knowledge::default())
        .unwrap();
    let (plate, name) = (scene.seen(scene.plate, 2.0), scene.seen(scene.name, 2.0));
    near(plate.center.x, name.center.x);
    scene.wrap(&[]);
    let (kept, still) = (scene.seen(scene.plate, 2.0), scene.seen(scene.name, 2.0));
    near(kept.center.x, plate.center.x);
    near(kept.center.y, plate.center.y);
    near(kept.size.x, plate.size.x);
    near(still.center.x, name.center.x);
    scene.write(scene.name, "Anna Konstantinopolskaya");
    near(scene.seen(scene.plate, 2.0).size.x, plate.size.x);
}

/// Титр удалили — плашка снова сама по себе. Разрезали — она облегает ту половину, что на экране.
#[test]
fn edits_of_the_title_do_not_break_the_plate() {
    let mut scene = Scene::new();
    scene.wrap_tightly(&[scene.name]);
    let mut without = scene.project.clone();
    without
        .delete_clips(
            &[scene.name],
            GapPolicy::Keep,
            LinkPolicy::IgnoreLinks,
            &Knowledge::default(),
        )
        .unwrap();
    without.tie_together(&Knowledge::default());
    let plate = without.clip(scene.plate).unwrap();
    assert!(plate.shape().unwrap().wraps().is_empty());
    assert!(
        shape_area(
            plate,
            secs(2.0),
            &without.sights_of(plate.id(), &Knowledge::default())
        )
        .is_some()
    );

    let right = scene.project.split_clip(scene.name, secs(3.0)).unwrap();
    scene.write(right, "Anna Konstantinopolskaya");
    let (short, long) = (scene.seen(scene.plate, 2.0), scene.seen(scene.plate, 4.0));
    assert!(long.size.x > short.size.x * 2.0);
}

/// Копия плашки вместе с титром живёт своей жизнью.
#[test]
fn a_copied_plate_fits_the_copied_title() {
    let mut scene = Scene::new();
    scene.wrap_tightly(&[scene.name]);
    let fragment = [scene.name, scene.plate];
    let fragment = scene.project.copy_clip_fragment(&fragment).unwrap();
    let pasted = scene
        .project
        .paste_clip_fragment(&fragment, secs(10.0), LinkPolicy::IgnoreLinks)
        .unwrap();
    let is_plate = |id: &ClipId| scene.project.clip(*id).unwrap().shape().is_some();
    let (plate, title): (Vec<ClipId>, Vec<ClipId>) = pasted.into_iter().partition(is_plate);
    scene.write(title[0], "Anna Konstantinopolskaya");
    let own = scene.seen(scene.plate, 2.0);
    assert!(scene.seen(plate[0], 12.0).size.x > own.size.x * 2.0);
}

/// Круг описан вокруг текста: углы строки не вылезают за его край.
#[test]
fn an_ellipse_leaves_room_for_the_corners_of_the_text() {
    let mut scene = Scene::new();
    let become_round = ShapeEdit::Become(ShapeKind::Ellipse);
    scene
        .project
        .edit_clip_shape(scene.plate, become_round)
        .unwrap();
    scene.wrap_tightly(&[scene.name]);
    let (round, name) = (scene.seen(scene.plate, 2.0), scene.seen(scene.name, 2.0));
    let (x, y) = (name.size.x / round.size.x, name.size.y / round.size.y);
    assert!(x * x + y * y < 1.0);
}

/// Рамка графики — вокруг её деталей, а не весь кадр.
#[test]
fn a_graphic_is_as_big_as_what_is_inside() {
    let mut scene = Scene::new();
    scene.wrap_tightly(&[scene.name]);
    let plate = scene.seen(scene.plate, 2.0);
    let clips = [scene.name, scene.plate];
    let folded = scene
        .project
        .fold_into_compound(&clips, LinkPolicy::IgnoreLinks, &Knowledge::default())
        .unwrap();
    assert!(scene.project.is_graphic(folded.compound));
    assert_eq!(
        scene.project.compound(folded.compound).unwrap().name(),
        "Graphic 1"
    );
    let clip = scene.project.clip(folded.clips[0]).unwrap();
    let area = untouched_area(&scene.project, clip, secs(2.0), &Knowledge::default()).unwrap();
    near(area.center.x, plate.center.x);
    near(area.size.x, plate.size.x);
}

/// Отступ подобран к буквам: у крупного титра он больше, а выбранный человеком остаётся.
#[test]
fn the_first_padding_suits_the_size_of_the_letters() {
    let mut scene = Scene::new();
    let size = TextEdit::Values(vec![(TextParameter::Size, 96.0)]);
    scene
        .project
        .edit_clip_text(scene.name, size, &Knowledge::default())
        .unwrap();
    let mut chosen = Scene::new();
    chosen.set_padding(5.0, 6.0);
    scene.wrap(&[scene.name]);
    chosen.wrap(&[chosen.name]);
    let padding = |scene: &Scene| {
        let plate = scene.project.clip(scene.plate).unwrap();
        plate.padding_at(secs(2.0))
    };
    assert_eq!(padding(&scene), MaskVector::new(52.0, 36.0));
    assert_eq!(padding(&chosen), MaskVector::new(5.0, 6.0));
}

/// Длинное имя ужимается по своей ширине, и плашка обнимает его таким, каким оно видно.
#[test]
fn a_plate_hugs_a_name_that_had_to_shrink() {
    let mut scene = Scene::new();
    scene.wrap_tightly(&[scene.name]);
    for edit in [
        TextEdit::Overflow(Overflow::Shrink),
        TextEdit::Values(vec![
            (TextParameter::Longest, 20.0),
            (TextParameter::Smallest, 30.0),
        ]),
    ] {
        scene
            .project
            .edit_clip_text(scene.name, edit, &Knowledge::default())
            .unwrap();
    }
    let short = scene.seen(scene.name, 2.0);
    scene.write(scene.name, "Alexandra Konstantinopolskaya");
    let (name, plate) = (scene.seen(scene.name, 2.0), scene.seen(scene.plate, 2.0));
    let room = 1920.0 * 0.2;
    assert!(name.size.x <= room && name.size.x > room * 0.97, "{name:?}");
    assert!(name.size.y < short.size.y, "буквы стали ниже");
    near(plate.size.x, name.size.x + 52.0);
    near(plate.center.x, name.center.x);
}
