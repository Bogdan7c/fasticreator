//! Карточка читаемого файла помнит, чья она: какой работы, какой ветки и для кого файл просили.
use super::super::editing_tests::Window;
use crate::{
    editor::EditorCommand,
    model::{
        ids::ClipId,
        project::ClipSpec,
        simulation::{ParticlePicture, ParticlePreset},
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    session::works::fake::FileAnswer,
};
use std::path::Path;

/// Облако частиц в открытом монтаже, с этой секунды.
fn snow(window: &mut Window, at: i64) -> ClipId {
    let app = window.app();
    let preset = ParticlePreset::find(property::Id::new("snow").unwrap()).unwrap();
    let snow = preset.simulation(app.document().settings().frame_size());
    let second = |at| Time::from_ticks(TICKS_PER_SECOND * at);
    let span = TimeRange::new(second(at), second(at + 1)).unwrap();
    let spec = ClipSpec::simulation("Snow", snow, span);
    app.apply_command(EditorCommand::ConnectClip { spec });
    window.settle();
    window.app().state.selection().clips()[0]
}

fn cards(window: &mut Window) -> usize {
    window.app().imports.jobs().len()
}

/// Картинка для частиц не прочиталась, и человек ушёл в другую ветку. Повторил он ту же просьбу, а не новую: файл ложится в прежнюю ветку и достаётся тем же частицам.
#[test]
fn a_repeated_import_keeps_its_variant_and_its_particles() {
    let mut window = Window::new();
    let cloud = snow(&mut window, 20);
    let here = window.app().controller.seat();
    let files = window.app().fake_files.clone();
    files.answer(FileAnswer::Unreadable);
    window
        .app()
        .import_particle_picture(cloud, Path::new("/tmp/leaf.mp4"));
    window.wait_for_files();
    let card = window.app().imports.jobs()[0].id();
    assert!(window.app().imports.jobs()[0].failure().is_some());

    let other = window.app().controller.make_variant("Try").unwrap();
    window.settle();
    assert!(window.app().show_variant(other));
    window.settle();
    let sources = |window: &mut Window| window.app().document().media_sources().iter().count();
    let before = sources(&mut window);
    files.answer(FileAnswer::Read);
    window.app().retry_import(card);
    window.wait_for_files();
    assert_eq!(cards(&mut window), 0);
    assert_eq!(sources(&mut window), before, "лёг в открытую ветку");
    let there = window.app().controller.read_from(here).unwrap();
    let clip = there.clip(cloud).unwrap();
    let picture = clip.simulation().unwrap().picture();
    let Some(ParticlePicture::Media(media)) = picture else {
        panic!("частицы картинки не получили: {picture:?}");
    };
    assert_eq!(there.media_source(*media).unwrap().name(), "leaf.mp4");
}

/// Окно увидело, что просьба кончилась, и тут же пришла посторонняя новость: «готово» о самом файле откладывают до следующего кадра. Просьбу при этом не забывают, и карточка
/// не остаётся читаться навсегда.
#[test]
fn news_between_two_looks_leaves_no_card_behind() {
    let mut window = Window::new();
    let cloud = snow(&mut window, 20);
    window.app().fake_files.answer(FileAnswer::Read);
    window.app().controller.brings_news_after_the_next_end();
    window
        .app()
        .import_particle_picture(cloud, Path::new("/tmp/leaf.mp4"));
    window.wait_for_files();
    let controller = &window.app().controller;
    assert!(
        !controller.still_owes_that_news(),
        "новость так и не пришла"
    );
    assert_eq!(cards(&mut window), 0);
}

/// Один файл нужен двум облакам, и от одной просьбы отказались. Вторая доходит до конца: у каждой своя карточка и своя работа.
#[test]
fn giving_up_one_file_leaves_the_same_file_of_another_alone() {
    let mut window = Window::new();
    let clouds = [20, 30].map(|at| snow(&mut window, at));
    let files = window.app().fake_files.clone();
    files.answer(FileAnswer::Silent);
    for cloud in clouds {
        window
            .app()
            .import_particle_picture(cloud, Path::new("/tmp/leaf.mp4"));
    }
    window.settle();
    assert_eq!(cards(&mut window), 2, "просьбы две");
    let first = window.app().imports.jobs()[0].id();
    window.app().cancel_import(first);
    window.wait_until("первая ушла", |window| cards(window) == 1);
    files.answer(FileAnswer::Read);
    window.wait_for_files();
    let picture = |window: &mut Window, cloud| {
        let clip = window.app().document().clip(cloud).cloned().unwrap();
        clip.simulation().unwrap().picture().cloned()
    };
    assert_eq!(cards(&mut window), 0);
    let given = picture(&mut window, clouds[1]);
    assert!(
        matches!(given, Some(ParticlePicture::Media(_))),
        "{given:?}"
    );
    assert_ne!(picture(&mut window, clouds[0]), given);
}
