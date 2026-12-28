//! Окно, которое не рисуют: свёрнутое, закрытое другим или на соседнем столе. Рабочий стол не просит у него кадров, и ничего,
//! что ждёт кадра, в нём не происходит.
use super::*;
use crate::saving::Autosaving;
use std::time::Instant;

/// Ждёт, пока в файле окажется столько меток, и ни одного кадра при этом не рисует.
fn wait_for_markers(path: &std::path::Path, wanted: usize) {
    let until = Instant::now() + Duration::from_secs(5);
    let markers = || load_document(path).map_or(0, |loaded| loaded.document.markers().len());
    while markers() != wanted {
        assert!(Instant::now() < until, "в файле меток: {}", markers());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Человек свернул окно сразу после правки. Срок автосохранения вышел — работа в файле, хотя кадров с тех пор не было.
#[test]
fn a_window_that_is_not_drawn_saves_itself() {
    let directory = TempDir::new("unseen-autosave");
    let path = directory.file("film.fcreator");
    let writer = Box::new(AtomicProjectWriter::new());
    let mut app = app_with_files(None, Some(path.clone()), writer);
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    let often = Autosaving {
        is_on: true,
        every: Duration::from_millis(20),
    };
    app.save.save_itself(often);
    edit_document(&mut app, 2.0);
    wait_for_markers(&path, 2);
}
