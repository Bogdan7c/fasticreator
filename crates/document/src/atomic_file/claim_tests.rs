//! Запасной путь записи в свободное место: для дисков, где неделимого переезда нет.
use super::{claim_and_fill, write_draft};
use crate::test_support::TempDir;
use std::{fs, io, path::Path};

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn fill(path: &Path) -> io::Result<()> {
    claim_and_fill(path, || write_draft(path, b"ours", None)).map(|_| ())
}

#[test]
fn a_free_name_is_claimed_and_filled() {
    let folder = TempDir::new("claim-free");
    let path = folder.file("film.srt");
    fill(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"ours");
    assert_eq!(names(folder.path()), ["film.srt"]);
}

#[test]
fn a_taken_name_is_left_alone() {
    let folder = TempDir::new("claim-taken");
    let path = folder.file("film.srt");
    fs::write(&path, "чужое").unwrap();
    let refused = fill(&path).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(&path).unwrap(), "чужое");
    assert_eq!(names(folder.path()), ["film.srt"]);
}

/// Чужой файл положили уже после того, как имя заняли, но до переезда черновика: он остаётся, а черновик убирают.
#[test]
fn a_file_that_appeared_before_the_move_is_not_replaced() {
    for foreign in ["чужое", ""] {
        let folder = TempDir::new("claim-late");
        let path = folder.file("film.srt");
        let other = folder.file("other");
        let refused = claim_and_fill(&path, || {
            let draft = write_draft(&path, b"ours", None)?;
            // Свой файл кладут переездом: пустой тоже чужой, это другой файл.
            fs::write(&other, foreign)?;
            fs::rename(&other, &path)?;
            Ok(draft)
        });
        // Где номера файла не спросить, два пустых файла одного мига не различить.
        if foreign.is_empty() && cfg!(not(unix)) {
            continue;
        }
        assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&path).unwrap(), foreign);
        assert_eq!(names(folder.path()), ["film.srt"]);
    }
}

#[test]
fn a_failed_write_leaves_no_empty_file() {
    let folder = TempDir::new("claim-failed");
    let path = folder.file("film.srt");
    let refused = claim_and_fill(&path, || Err(io::ErrorKind::StorageFull.into()));
    assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::StorageFull);
    assert_eq!(names(folder.path()), Vec::<String>::new());
}

/// Место, о котором диск не отвечает, свободным не считают: черновик даже не пишут.
#[test]
fn a_place_that_cannot_be_read_is_not_free() {
    let folder = TempDir::new("claim-unread");
    let file = folder.file("not-a-folder");
    fs::write(&file, "x").unwrap();
    let refused = claim_and_fill(&file.join("film.srt"), || panic!("писать некуда"));
    assert_ne!(refused.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(&file).unwrap(), "x");
}
