//! Снег садится на человека глазами того, кто монтирует: выбор в инспекторе, щелчок по картинке, обводка.
use super::{
    editing_tests::Window,
    object_desk::tests::{click, hover, is_shown, middle, objects, ready, wait},
};
use crate::{
    editor::{EditorCommand, PhysicsEdit},
    model::{
        ids::ClipId,
        mask::MaskOwner,
        physics::{Physics, PhysicsRole},
        project::{Clip, MaskEdit},
        simulation::MeetingKind,
    },
    ui::inspector::MaskRequest,
};
use egui::{Modifiers, Vec2};
use egui_kittest::kittest::Queryable as _;
use media_engine::cutouts::CutoutProgress;
use property::Id;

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
fn choose(window: &mut Window, label: &str, row: &str) {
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
    assert_eq!(window.app().fake_cutouts.state().wanted.len(), 1);
    window.app().fake_cutouts.state().progress = Some(CutoutProgress::Working(0.426));
    window.settle();
    assert!(is_shown(&window, "Cutting out… 42%"));
    window.app().fake_cutouts.state().progress = Some(CutoutProgress::Ready);
    window.settle();
    assert!(!is_shown(&window, "Cutting out"));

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
    assert_eq!(window.app().fake_cutouts.state().wanted.len(), 0);

    window.app().create_title();
    window.settle();
    let title = window.app().state.selection().clips()[0];
    assert_ne!(title, person);
    become_body(&mut window, title, PhysicsRole::Solid);
    assert_eq!(window.app().fake_cutouts.state().wanted.len(), 1);
    become_body(&mut window, title, PhysicsRole::Obstacle);
    assert_eq!(window.app().fake_cutouts.state().wanted.len(), 0);
}
