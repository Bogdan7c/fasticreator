//! Запасной путь записи в свободное место: для дисков, где неделимого переезда нет.
use super::{Look, claim_and_fill, fill_the_claim, is_our_claim, write_draft};
use crate::test_support::TempDir;
use std::{
    fs, io,
    path::Path,
    time::{Duration, SystemTime},
};

/// Передумывать некому.
const ALWAYS: &dyn Fn() -> io::Result<()> = &|| Ok(());

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn fill(path: &Path) -> io::Result<()> {
    claim_and_fill(path, || write_draft(path, b"ours", None), ALWAYS).map(|_| ())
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
        let refused = claim_and_fill(
            &path,
            || {
                let draft = write_draft(&path, b"ours", None)?;
                // Чужой файл кладут переездом: пустой тоже чужой, это другой файл. Время ему задано явно: на грубых часах он
                // был бы ровесником пустышки.
                fs::write(&other, foreign)?;
                let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
                fs::File::options()
                    .write(true)
                    .open(&other)?
                    .set_modified(long_ago)?;
                fs::rename(&other, &path)?;
                Ok(draft)
            },
            ALWAYS,
        );
        assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&path).unwrap(), foreign);
        assert_eq!(names(folder.path()), ["film.srt"]);
    }
}

/// Имя заняли, а спросить у диска, какая она, своя пустышка, не вышло: он отвечал долго, и человек успел положить туда своё. Чей это файл, уже не узнать — его
/// не трогают.
#[test]
fn a_file_nobody_can_tell_is_not_removed() {
    let folder = TempDir::new("claim-unknown");
    let path = folder.file("film.srt");
    fs::write(&path, "чужое").unwrap();
    let unknown = Err(io::ErrorKind::TimedOut.into());
    let refused = fill_the_claim(&path, unknown, || panic!("писать уже незачем"), ALWAYS);
    assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(fs::read_to_string(&path).unwrap(), "чужое");
}

#[test]
fn a_failed_write_leaves_no_empty_file() {
    let folder = TempDir::new("claim-failed");
    let path = folder.file("film.srt");
    let refused = claim_and_fill(&path, || Err(io::ErrorKind::StorageFull.into()), ALWAYS);
    assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::StorageFull);
    assert_eq!(names(folder.path()), Vec::<String>::new());
}

/// Место, о котором диск не отвечает, свободным не считают: черновик даже не пишут.
#[test]
fn a_place_that_cannot_be_read_is_not_free() {
    let folder = TempDir::new("claim-unread");
    let file = folder.file("not-a-folder");
    fs::write(&file, "x").unwrap();
    let refused = claim_and_fill(&file.join("film.srt"), || panic!("писать некуда"), ALWAYS);
    assert_ne!(refused.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(&file).unwrap(), "x");
}

/// Номер файла после закрытия сменился, как бывает в облачной и сетевой папке: время то же, файл пуст — он свой. Чужой
/// отличается обоими, а непустой не свой ни с чем.
#[test]
fn a_claim_is_known_by_its_number_or_its_time() {
    let folder = TempDir::new("claim-look");
    let path = folder.file("film.srt");
    fs::write(&path, "").unwrap();
    let ours = Look::of(&path.symlink_metadata().unwrap());
    let later = ours.modified.map(|at| at + Duration::from_secs(1));
    let renumbered = Look {
        number: Some((u64::MAX, u64::MAX)),
        ..ours
    };
    assert!(is_our_claim(&ours, &renumbered));
    let touched = Look {
        modified: later,
        ..ours
    };
    assert_eq!(is_our_claim(&ours, &touched), ours.number.is_some());
    let foreign = Look {
        modified: later,
        ..renumbered
    };
    assert!(!is_our_claim(&ours, &foreign));
    assert!(!is_our_claim(&ours, &Look { length: 1, ..ours }));
    assert!(!is_our_claim(
        &ours,
        &Look {
            is_file: false,
            ..ours
        }
    ));
}
