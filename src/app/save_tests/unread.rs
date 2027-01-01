//! Место с копиями ответило, а прочесть его не вышло. «Копий нет» это не значит, и человек об этом узнаёт.
use super::{
    close::saved_and_edited,
    foreign::{asks, markers_in, writer},
    *,
};
use crate::{app::Farewell, session::project::SafePlaces, ui::notices};
use egui::Context;

/// Две копии прошлых запусков: какая как называется, решает место.
fn two_copies(folder: &TempDir, places: &SafePlaces) -> Vec<std::path::PathBuf> {
    for name in ["One", "Two"] {
        let mut app = saved_and_edited(&folder.file(&format!("{name}.fcreator")), writer());
        app.keep_copies_in(places.clone());
        app.left_over = Default::default();
        assert_eq!(app.end_by_system(), Farewell::Done);
    }
    places.untold(&[])
}

fn damage(copy: &std::path::Path) {
    let whole = fs::read(copy).unwrap();
    fs::write(copy, &whole[..whole.len().min(60)]).unwrap();
}

/// Одна копия испорчена, другая цела. О целой спрашивают, и сказано, что видно не всё. Испорчены обе — спрашивать не о чем, но человек всё равно знает, и где они лежат, ему
/// показывают.
#[test]
fn a_damaged_copy_is_never_passed_over_in_silence() {
    let (folder, own) = (TempDir::new("unread"), TempDir::new("unread-own"));
    let places = SafePlaces::within(own.path());
    let [first, second] = two_copies(&folder, &places).try_into().unwrap();
    damage(&first);
    let mut next = app_with_files(None, None, writer());
    next.keep_copies_in(places.clone());
    assert_eq!(next.left_over.offered().unwrap(), [&*second]);
    let text = next.left_over.question_text();
    assert!(text.contains(&notices::unread_copies_text(1)), "{text}");
    assert!(next.state.last_notice.is_none(), "скажет сам вопрос");
    drop(next);

    let whole = fs::read(&second).unwrap();
    damage(&second);
    let mut blind = app_with_files(None, None, writer());
    blind.keep_copies_in(places.clone());
    assert!(!asks(
        &Context::default(),
        &mut blind,
        notices::KEPT_COPY_TITLE
    ));
    let told = blind.state.last_notice.clone().expect("промолчали");
    assert_eq!(told, notices::unread_copies_text(2));
    drop(blind);

    // Диск починили — копия на месте, и её предлагают.
    fs::write(&second, whole).unwrap();
    assert_eq!(places.untold(&[]), [&*second]);
    assert_eq!(markers_in(&second), 2);
    assert!(first.exists(), "испорченную не трогают");
}
