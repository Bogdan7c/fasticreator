//! Снег садится на человека глазами того, кто монтирует: выбор в инспекторе, щелчок по картинке, обводка.
use super::{
    cutout_desk::tests::{all_needs, cutting, finishes, makes},
    editing_tests::Window,
    object_desk::tests::{click, hover, is_shown, middle, objects, ready, wait},
};
use crate::{
    editor::{EditorCommand, PhysicsEdit},
    engine::mask_making::fake::MakingProgress,
    library::WorldPiece,
    model::{
        ids::ClipId,
        mask::MaskOwner,
        physics::{Physics, PhysicsKnob, PhysicsRole},
        project::{Clip, MaskEdit},
        simulation::{MeetingKind, ParticlePicture},
    },
    ui::inspector::MaskRequest,
};
use egui::{Key, Modifiers, Vec2};
use egui_kittest::kittest::Queryable as _;
use property::{Id, KnobValue};

/// Над видеоклипом насыпан снег, и он выделен.
fn snowing() -> (Window, ClipId, ClipId) {
    let (mut window, person) = ready();
    window.harness.set_size(Vec2::new(1700.0, 1400.0));
    window.app().create_particles(Id::new("snow").unwrap());
    window.settle();
    let snow = window.app().state.selection().clips()[0];
    assert_ne!(snow, person);
    (window, person, snow)
}

fn clip(window: &Window, id: ClipId) -> &Clip {
    window.harness.state().document().clip(id).unwrap()
}

/// Открывает список с подписью `label` и берёт в нём строку `row`.
pub(super) fn choose(window: &mut Window, label: &str, row: &str) {
    let line = window.harness.get_by_label(label).rect().center().y;
    let lists = window
        .harness
        .get_all_by_role(egui::accesskit::Role::ComboBox);
    let list = lists.min_by(|a, b| {
        let away = |rect: egui::Rect| (rect.center().y - line).abs();
        away(a.rect()).total_cmp(&away(b.rect()))
    });
    list.unwrap().click();
    window.settle();
    let rows = window.harness.get_all_by_label(row);
    let nearest = rows.min_by(|a, b| {
        let away = |rect: egui::Rect| (rect.center().y - line).abs() + (rect.width() - 200.0).abs();
        away(a.rect()).total_cmp(&away(b.rect()))
    });
    nearest.unwrap().click();
    window.settle();
}

#[test]
fn snow_asks_who_it_lands_on_and_keeps_the_selection() {
    let (mut window, person, snow) = snowing();
    let name = clip(&window, person).title().to_owned();
    assert!(
        !is_shown(&window, "Stands at"),
        "ещё ни с кем не встретились"
    );
    choose(&mut window, "Lands on", &name);
    let met = |window: &Window| {
        let own = clip(window, snow).simulation().unwrap();
        MeetingKind::BOTH.map(|kind| own.met(kind).to_vec())
    };
    assert_eq!(met(&window), [vec![person], vec![person]]);
    assert!(is_shown(&window, "Click the object in the viewer"));
    let showing = window.app().state.mask_tool.showing();
    assert_eq!(showing, Some((person, MaskOwner::Silhouette)));

    let at = middle(&window);
    hover(&mut window, at);
    click(&mut window, at, Modifiers::NONE);
    let silhouette = clip(&window, person).silhouette().masks();
    assert_eq!(silhouette.len(), 1);
    assert!(silhouette[0].object().is_some());
    assert_eq!(objects(&window, person), vec![], "сам клип не режут");
    assert_eq!(window.app().state.selection().clips(), [snow]);
    // Маску уже считают, и её ход видно прямо у снега.
    assert_eq!(all_needs(&mut window).len(), 1);
    makes(
        &mut window,
        MakingProgress::Working(0.426),
        "Cutting out… 42%",
    );
    finishes(&mut window);

    // Больше ни на кого: предмет перестаёт и закрывать.
    choose(&mut window, "Lands on", "Nothing");
    assert_eq!(met(&window), [vec![], vec![]]);
}

/// Силуэт правят и на самом клипе: он стоит отдельно от его масок. Удалили — снегу снова не на кого садиться.
#[test]
fn the_silhouette_is_seen_on_the_clip_itself() {
    let (mut window, person, snow) = snowing();
    let name = clip(&window, person).title().to_owned();
    choose(&mut window, "Lands on", &name);
    let at = middle(&window);
    hover(&mut window, at);
    click(&mut window, at, Modifiers::NONE);
    window.app().follow_mask_request(MaskRequest::Close);
    window.app().state.select_clip(person);
    window.settle();
    assert!(is_shown(&window, "Silhouette"));
    window.app().state.select_clip(snow);
    wait(&mut window);
    assert!(!is_shown(&window, "Show the object"));
    let mask = clip(&window, person).silhouette().masks()[0].id();
    window.app().apply_command(EditorCommand::EditClipMask {
        clip: person,
        edit: MaskEdit::Remove { mask },
    });
    window.settle();
    assert!(is_shown(&window, "Show the object"));
}

/// Человек на видео стал препятствием. Рисовать его силуэт незачем, но вырезать надо: иначе падающим не обо что
/// стукаться. А пока никто не падает, видеокарту зря не занимают.
#[test]
fn an_obstacle_in_the_footage_is_cut_out_once_something_falls() {
    let (mut window, person) = ready();
    window.harness.set_size(Vec2::new(1700.0, 1400.0));
    let become_body = |window: &mut Window, clip, role| {
        let edit = PhysicsEdit::Add(Box::new(Physics::new(role)));
        window
            .app()
            .apply_command(EditorCommand::EditPhysics { clip, edit });
        window.settle();
    };
    become_body(&mut window, person, PhysicsRole::Obstacle);
    let owner = MaskOwner::Silhouette;
    window.app().follow_mask_request(MaskRequest::ShowObject {
        clip: person,
        owner,
    });
    window.settle();
    let at = middle(&window);
    hover(&mut window, at);
    click(&mut window, at, Modifiers::NONE);
    window.app().follow_mask_request(MaskRequest::Close);
    window.settle();
    assert_eq!(clip(&window, person).silhouette().masks().len(), 1);
    assert_eq!(cutting(&mut window), None);

    window.app().create_title();
    window.settle();
    let title = window.app().state.selection().clips()[0];
    assert_ne!(title, person);
    become_body(&mut window, title, PhysicsRole::Solid);
    assert!(cutting(&mut window).is_some());
    become_body(&mut window, title, PhysicsRole::Obstacle);
    assert_eq!(cutting(&mut window), None);
}

/// Соседей для «Collides with» выбирают щелчком по картинке. Выделение при этом стоит, а щелчок достаётся верхнему.
#[test]
fn neighbours_are_picked_by_a_click_on_the_picture() {
    let (mut window, person) = ready();
    window.harness.set_size(Vec2::new(1700.0, 1400.0));
    let edit = |window: &mut Window, clip, edit| {
        window
            .app()
            .apply_command(EditorCommand::EditPhysics { clip, edit });
        window.settle();
    };
    let body = |role| PhysicsEdit::Add(Box::new(Physics::new(role)));
    edit(&mut window, person, body(PhysicsRole::Obstacle));
    window.app().create_title();
    window.settle();
    let title = window.app().state.selection().clips()[0];
    edit(&mut window, title, body(PhysicsRole::Solid));
    let rule = PhysicsKnob::Meets.id();
    let except = KnobValue::Choice(Id::new("except").unwrap());
    let values = PhysicsEdit::Values([(rule, except)].into());
    edit(&mut window, title, values);
    window.harness.get_by_label("Pick in the viewer").click();
    wait(&mut window);

    let named = |window: &Window| {
        let physics = clip(window, title).physics().unwrap();
        physics.named().to_vec()
    };
    let label = format!("Collides: {}", clip(&window, person).title());
    let at = window.harness.get_by_label(&label).rect().center();
    hover(&mut window, at);
    click(&mut window, at, Modifiers::NONE);
    assert_eq!(named(&window), [person]);
    assert_eq!(window.app().state.selection().clips(), [title]);
    click(&mut window, at, Modifiers::NONE);
    assert_eq!(named(&window), []);

    // Поверх человека встала стена: щелчок по ней его уже не трогает.
    window.app().create_world_piece(WorldPiece::Wall);
    window.settle();
    let wall = window.app().state.selection().clips()[0];
    window.app().state.select_clip(title);
    wait(&mut window);
    let on_wall = window.harness.get_by_label("Collides: Wall").rect();
    hover(&mut window, on_wall.center());
    click(&mut window, on_wall.center(), Modifiers::NONE);
    assert_eq!(named(&window), [wall]);
}

/// Новая сила сразу открыта, а отменённая своего номера не возвращает: человек видит прежний счёт.
#[test]
fn a_new_force_is_open_at_once() {
    let (mut window, _, snow) = snowing();
    let add = |window: &mut Window| {
        window.harness.get_by_label("Add force").click();
        window.settle();
        let clip = clip(window, snow);
        let open = window.harness.state().state.particles.open_of(clip);
        let force = open.expect("сила открыта");
        (force, clip.simulation().unwrap().force_name(force))
    };
    let (first, name) = add(&mut window);
    assert_eq!(name, "Force 1");
    let (second, name) = add(&mut window);
    assert_eq!(name, "Force 2");
    window.press(Modifiers::CTRL, Key::Z);
    let (again, name) = add(&mut window);
    assert_eq!(name, "Force 2");
    assert!(again != first && again != second);
}

/// Каждая снежинка становится картинкой соседнего клипа или файла: их выбирают из списка, который появляется вместе с «My picture».
#[test]
fn a_particle_takes_the_picture_of_a_clip_or_a_file() {
    let (mut window, person, snow) = snowing();
    let name = clip(&window, person).title().to_owned();
    let media = clip(&window, person).media_source().unwrap();
    window.click("Show Look settings");
    choose(&mut window, "Particle", "My picture");
    // Файл и его клип зовут одинаково: в списке первым стоит файл.
    let take = |window: &mut Window, place: usize| {
        let list = window.harness.get_by_label("Picture").rect();
        window.click("Picture");
        let row = {
            let rows = window.harness.get_all_by_label(&name).map(|row| row.rect());
            let is_in_list =
                |row: &egui::Rect| row.top() > list.bottom() && row.left() > list.left();
            rows.filter(is_in_list).nth(place).unwrap()
        };
        window.click_at(row.center(), egui::PointerButton::Primary, Modifiers::NONE);
    };
    let picture = |window: &Window| {
        let own = clip(window, snow).simulation().unwrap();
        own.picture().cloned()
    };
    take(&mut window, 0);
    assert_eq!(picture(&window), Some(ParticlePicture::Media(media)));
    take(&mut window, 1);
    assert_eq!(picture(&window), Some(ParticlePicture::Clips(vec![person])));
    window.press(Modifiers::CTRL, Key::Z);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(picture(&window), None, "две отмены");
}
