//! Рабочие ветки и файл проекта глазами окна: работа в любой из них — такая же работа. О ней спрашивают, её пишут, берегут копией и не
//! теряют, даже когда на экране другая ветка.
use super::{
    foreign::{asks, foreign, markers_in, save, time_is_up, writer},
    *,
};
use crate::{
    app::{Farewell, window_variants_tests::neighbour_of},
    ending::{AtTheEnd, Kept, LastSave},
    model::project::{Place, Project},
    session::project::{Destination, SafePlaces, write},
    ui::{
        confirm::{CopyAnswer, HomelessAnswer},
        notices,
    },
};
use kernel::{Cause, Link, Refused, Session, reasons};
use protocol::VariantId;
use std::path::Path;

const MAIN: VariantId = VariantId::MAIN;

/// Метки главной и каждой ветки, по порядку.
fn marks_in(path: &Path) -> Vec<usize> {
    let loaded = load_document(path).unwrap();
    let beside = loaded.variants.list.iter().map(|own| &own.document);
    let all = std::iter::once(&loaded.document).chain(beside);
    all.map(|document: &Project| document.markers().len())
        .collect()
}

/// Окно с записанным проектом: одна метка, ветка от неё, на экране главная.
fn saved_with_a_branch(path: &Path) -> (EditorApp, VariantId) {
    let mut app = app_with_files(Some(path.to_owned()), Some(path.to_owned()), writer());
    edit_document(&mut app, 1.0);
    let made = app.controller.make_variant("Bright").unwrap();
    save(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    (app, made)
}

/// Правит ветку и возвращает на экран главную.
fn edit_aside(app: &mut EditorApp, variant: VariantId, at: f64) {
    assert!(app.show_variant(variant));
    edit_document(app, at);
    assert!(app.show_variant(MAIN));
}

/// Правка чужой программы в ветке, которой на экране нет.
fn edit_by_another(
    (session, link): &(Session, Link),
    variant: VariantId,
    at: f64,
) -> Result<(), Refused> {
    session.choose_variant(*link, variant)?;
    let at = Time::try_from_secs_f64(at).unwrap();
    let marker = EditorCommand::AddMarker { at };
    session.apply(*link, Place::MAIN, marker).map(drop)
}

/// На экране сохранённая главная, а правка лежит в ветке. Проект не сохранён: о ней спрашивают и при закрытии, и перед другим проектом, а
/// `Save` пишет обе.
#[test]
fn work_in_a_branch_that_is_not_shown_is_asked_about() {
    let folder = TempDir::new("variant-asked");
    let path = folder.file("film.fcreator");
    let (mut app, made) = saved_with_a_branch(&path);
    edit_aside(&mut app, made, 2.0);
    assert_eq!(app.controller.save_state(), SaveState::Dirty);
    app.request_close();
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    app.apply_unsaved_answer(UnsavedAnswer::Cancel);
    app.apply_file_choice(FileMenuChoice::Open);
    app.wait_for_opening();
    assert_eq!(app.save.question(), Some(PendingIntent::OpenProject));
    app.apply_unsaved_answer(UnsavedAnswer::Save);
    wait_for_save(&mut app);
    assert_eq!(marks_in(&path), [1, 2]);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
}

/// Записали и тут же закрыли: второй вопрос был бы лишним, что бы ни показывали. Автосохранение тоже видит работу в ветке.
#[test]
fn a_saved_branch_is_not_asked_about_again() {
    let folder = TempDir::new("variant-settled");
    let path = folder.file("film.fcreator");
    let (mut app, made) = saved_with_a_branch(&path);
    edit_aside(&mut app, made, 2.0);
    save(&mut app);
    assert_eq!(marks_in(&path), [1, 2]);
    edit_aside(&mut app, made, 3.0);
    time_is_up(&mut app);
    assert_eq!(marks_in(&path), [1, 3], "срок автосохранения вышел");
    app.request_close();
    assert_eq!(app.save.question(), None);
}

/// Файл изменила другая программа, а своя работа — в ветке, которой на экране нет. Перед чужой версией она ложится копией вместе с
/// главной, и открытая копия показывает ту же ветку, что и окно.
#[test]
fn every_branch_is_kept_before_their_version_is_opened() {
    let folder = TempDir::new("variant-theirs");
    let path = folder.file("film.fcreator");
    let (mut app, made) = saved_with_a_branch(&path);
    let places = SafePlaces::within(folder.path());
    app.keep_copies_in(places.clone());
    edit_aside(&mut app, made, 2.0);
    assert!(app.show_variant(made));
    fs::write(&path, foreign(5)).unwrap();
    save(&mut app);
    let context = Context::default();
    assert!(asks(&context, &mut app, notices::CHANGED_OUTSIDE_TITLE));
    app.answer_file_question(FileChoice::OpenTheirs);
    wait_for_save(&mut app);
    assert_eq!(app.document().markers().len(), 5);
    assert_eq!(app.controller.variants().len(), 1, "веток у чужой нет");
    let copy = places.untold(&[]).remove(0);
    assert_eq!(marks_in(&copy), [1, 2]);

    let mut next = app_with_files(None, None, writer());
    next.keep_copies_in(places);
    next.answer_copy_question(CopyAnswer::Open);
    next.wait_for_opening();
    assert_eq!(next.controller.variant(), made);
    assert_eq!(next.document().markers().len(), 2);
}

/// Своя версия уже легла копией, а чужая программа тем временем поправила другую ветку. С этой правкой человек не расставался: файл не
/// открывают, пока о ней не спросят.
#[test]
fn an_edit_in_another_branch_after_the_copy_is_asked_about() {
    let folder = TempDir::new("variant-after-copy");
    let path = folder.file("film.fcreator");
    let (mut app, made) = saved_with_a_branch(&path);
    app.keep_copies_in(SafePlaces::within(folder.path()));
    let helper = neighbour_of(&app);
    edit_document(&mut app, 2.0);
    fs::write(&path, foreign(5)).unwrap();
    save(&mut app);
    app.answer_file_question(FileChoice::OpenTheirs);
    // Писарь положил копию, но окно об этом ещё не знает.
    while app.save.is_writing() {
        std::thread::sleep(Duration::from_millis(1));
    }
    edit_by_another(&helper, made, 3.0).unwrap();
    wait_for_save(&mut app);
    assert_eq!(app.document().markers().len(), 2, "открыт прежний");
    let kept = app.controller.host().work().0.variants.list;
    assert_eq!(kept[0].document.markers().len(), 2, "и правка цела");
    assert_eq!(app.save.question(), Some(PendingIntent::OpenProject));
}

/// Первая запись сорвалась, и до повтора работали только в ветке. Повтор пишет всё.
#[test]
fn a_repeated_first_save_takes_the_branches_along() {
    let folder = TempDir::new("variant-again");
    let path = folder.file("later/film.fcreator");
    let mut app = app_with_files(None, Some(path.clone()), writer());
    edit_document(&mut app, 1.0);
    save(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::SaveFailed);
    let made = app.controller.make_variant("Bright").unwrap();
    edit_aside(&mut app, made, 2.0);
    fs::create_dir(path.parent().unwrap()).unwrap();
    time_is_up(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    assert_eq!(marks_in(&path), [1, 2]);
}

/// Работу положить некуда, и человек согласился закрыть окно без неё. Согласился он с тем, что видел: правка чужой программы, вышедшая в
/// другой ветке мгновением раньше, без вопроса не пропадает. А после его ответа чужих правок уже не берут.
#[test]
fn closing_anyway_does_not_cover_the_next_edit_of_a_branch() {
    use std::os::unix::fs::PermissionsExt as _;
    for is_edited in [false, true] {
        let folder = TempDir::new("variant-homeless");
        let mut app = app_with_files(None, None, writer());
        app.keep_copies_in(SafePlaces::within(folder.path()));
        let made = app.controller.make_variant("Bright").unwrap();
        edit_aside(&mut app, made, 1.0);
        let helper = neighbour_of(&app);
        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o500)).unwrap();
        assert_eq!(app.end_by_system(), Farewell::PersonDecides);
        if is_edited {
            edit_by_another(&helper, made, 2.0).unwrap();
        }
        app.answer_homeless(HomelessAnswer::CloseAnyway);
        assert_eq!(app.save.has_new_work(), is_edited);
        let late = edit_by_another(&helper, made, 3.0).unwrap_err();
        let Refused::ByKernel(late) = late else {
            panic!("{late:?}");
        };
        assert_eq!(late.reason.as_deref(), Some(reasons::WINDOW_BUSY));
    }
}

/// Файл пишут медленно, а в другой ветке выходит ещё одна правка, и просьба системы кладёт всё копией. Запоздавшая запись о правке не знает,
/// и копия остаётся. Легла и она — копии больше нет, даже если самую свежую ветку к этому мигу закрыли.
#[test]
fn a_late_save_does_not_remove_a_copy_with_a_newer_branch() {
    let (folder, own) = (
        TempDir::new("variant-late"),
        TempDir::new("variant-late-own"),
    );
    let film = folder.file("film.fcreator");
    let places = SafePlaces::within(own.path());
    let mut app = app_with_files(None, None, writer());
    app.keep_copies_in(places.clone());
    let made = app.controller.make_variant("Bright").unwrap();
    edit_document(&mut app, 1.0);
    let (host, home) = (app.controller.host().clone(), app.controller.home().clone());
    let (to, cause) = (Destination::free(&film), Cause::kernel());
    let slow = home
        .begin_save(&host, to, host.project_turn(), None, cause)
        .ok()
        .unwrap();
    edit_aside(&mut app, made, 2.0);
    let mut last = LastSave::new(host.clone(), home.clone(), AtTheEnd::AskAutosaving);
    let kept = last.keep(Duration::from_millis(50), &|| false).unwrap();
    let Kept::Aside { copy, .. } = kept else {
        panic!("своего файла ещё нет");
    };
    assert_eq!(marks_in(&copy), [1, 1]);
    let shown_in = |copy: &Path| load_document(copy).unwrap().variants.shown;
    assert_eq!(shown_in(&copy), MAIN.0);
    // Перешли в другую ветку — правки нет, а копия обязана показать её.
    assert!(app.show_variant(made));
    let kept = last.keep(Duration::from_millis(50), &|| false).unwrap();
    assert!(!copy.exists(), "прежняя своя копия больше не нужна");
    let Kept::Aside { copy, .. } = kept else {
        panic!("своего файла ещё нет");
    };
    assert_eq!(shown_in(&copy), made.0);
    assert!(app.show_variant(MAIN));
    slow.carry_out(&host, &AtomicProjectWriter::new()).unwrap();
    assert_eq!(marks_in(&film), [1, 0], "дошла старая версия");
    assert_eq!(marks_in(&copy), [1, 1], "а новая лежит только здесь");
    let wanted = app.controller.removal_of(made);
    app.controller.remove_variant(wanted).unwrap();
    let (to, about) = (Destination::OwnFile, host.project_turn());
    write(&host, &home, to, about, Cause::kernel()).unwrap();
    home.wait_until_tidy();
    assert_eq!(markers_in(&film), 1);
    assert!(places.untold(&[]).is_empty() && !copy.exists());
}

/// Пока файл медленно пишут, перешли в другую ветку, и система попросила закончить: копия открылась бы на новой. Запоздавшая запись о
/// переходе не знает, и копия остаётся. Записали и его — копии больше нет.
#[test]
fn a_late_save_does_not_remove_a_copy_that_shows_another_branch() {
    let (folder, own) = (
        TempDir::new("variant-late-look"),
        TempDir::new("variant-late-look-own"),
    );
    let film = folder.file("film.fcreator");
    let places = SafePlaces::within(own.path());
    let mut app = app_with_files(None, None, writer());
    app.keep_copies_in(places.clone());
    let made = app.controller.make_variant("Bright").unwrap();
    edit_document(&mut app, 1.0);
    let (host, home) = (app.controller.host().clone(), app.controller.home().clone());
    let (to, cause) = (Destination::free(&film), Cause::kernel());
    let slow = home
        .begin_save(&host, to, host.project_turn(), None, cause)
        .ok()
        .unwrap();
    assert!(app.show_variant(made));
    let mut last = LastSave::new(host.clone(), home.clone(), AtTheEnd::AskAutosaving);
    let kept = last.keep(Duration::from_millis(50), &|| false).unwrap();
    let Kept::Aside { copy, .. } = kept else {
        panic!("своего файла ещё нет");
    };
    let shown = |path: &Path| load_document(path).unwrap().variants.shown;
    slow.carry_out(&host, &AtomicProjectWriter::new()).unwrap();
    assert_eq!(shown(&film), MAIN.0, "дошла старая версия");
    assert!(copy.exists(), "а новый выбор лежит только здесь");
    assert_eq!(shown(&copy), made.0);
    let (to, about) = (Destination::OwnFile, host.project_turn());
    write(&host, &home, to, about, Cause::kernel()).unwrap();
    home.wait_until_tidy();
    assert_eq!(shown(&film), made.0);
    assert!(places.untold(&[]).is_empty() && !copy.exists());
}
