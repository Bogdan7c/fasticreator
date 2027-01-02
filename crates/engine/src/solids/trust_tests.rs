//! Можно ли положиться на то, что лежит рядом с проектом: говорят только о том файле, который прочли, а чего не прочли, того не называют ни целым, ни отсутствующим.
#![allow(clippy::unwrap_used)]
use super::{
    CountedOn, KeptStanding, KeptTrouble,
    kept::spoil,
    kept_tests::{Desk, Folder},
    tests::Stage,
};
use crate::model::{physics::PhysicsRole, project::Project};
use std::{cell::Cell, fs, io, path::Path};

/// Пять секунд падения: кусков ленты в файле несколько.
fn falling() -> Project {
    let mut stage = Stage::new();
    stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    stage.project
}

fn nothing_but(trouble: KeptTrouble) -> KeptStanding {
    KeptStanding {
        trouble: Some(trouble),
        ..KeptStanding::default()
    }
}

/// Кладёт на место файла его копию с испорченным поздним куском. Описание у неё цело.
fn swap_for_a_spoiled_one(path: &Path) {
    let other = path.with_extension("other");
    fs::copy(path, &other).unwrap();
    spoil(&other, 1);
    fs::rename(&other, path).unwrap();
}

/// Пока файл читали, на его место положили другой, и тот испорчен. Целым называют только то, что прочли: про новый узнают, прочитав его.
#[test]
fn a_file_swapped_while_it_is_read_is_not_called_whole() {
    let folder = Folder::new("swapped");
    let project = falling();
    let path = Desk::open(&project, &folder).keep();
    let desk = Desk::open(&project, &folder);
    let asked = Cell::new(0);
    let standing = desk.standing_while(&|| {
        // Первый кусок прежнего файла уже читают.
        if asked.replace(asked.get() + 1) == 1 {
            swap_for_a_spoiled_one(&path);
        }
        false
    });
    assert!(asked.get() > 2, "читали не до конца");
    let damaged = nothing_but(KeptTrouble::Damaged(CountedOn::ThisComputer));
    assert_eq!(standing, damaged);
    // И запись не ответит «уже сохранено».
    let shelf = &desk.stock.shelves.physics;
    assert!(desk.bodies().kept_on(shelf).unwrap().is_none());
}

/// То же, но сохранять просят из файла, который уже раз прочли до конца: помнят это о нём, а не о месте.
#[test]
fn what_is_known_of_a_file_is_not_said_of_the_next_one() {
    let folder = Folder::new("swapped-later");
    let project = falling();
    let path = Desk::open(&project, &folder).keep();
    let desk = Desk::open(&project, &folder);
    assert!(desk.standing().kept.is_some());
    let bodies = desk.bodies();
    let kept = bodies.kept_on(&desk.stock.shelves.physics).unwrap();
    swap_for_a_spoiled_one(&path);
    assert!(kept.unwrap().is_whole(&|| false).is_err());
    let damaged = nothing_but(KeptTrouble::Damaged(CountedOn::ThisComputer));
    assert_eq!(desk.standing(), damaged);
}

/// Права, с которыми ничего не прочесть. `None` — хозяину машины их не убавить, и проверять нечего.
#[cfg(unix)]
fn locked(path: &Path) -> Option<Locked<'_>> {
    use std::os::unix::fs::PermissionsExt as _;
    let before = fs::metadata(path).unwrap().permissions();
    fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    let locked = Locked { path, before };
    let is_readable = if path.is_dir() {
        fs::read_dir(path).is_ok()
    } else {
        fs::File::open(path).is_ok()
    };
    (!is_readable).then_some(locked)
}

/// Права возвращаются, чем бы проверка ни кончилась: иначе папку было бы не убрать.
#[cfg(unix)]
struct Locked<'a> {
    path: &'a Path,
    before: fs::Permissions,
}

#[cfg(unix)]
impl Drop for Locked<'_> {
    fn drop(&mut self) {
        fs::set_permissions(self.path, self.before.clone()).unwrap();
    }
}

/// Папку не прочесть. Пустой её не зовут, а сохранять рядом второй такой же файл не берутся.
#[cfg(unix)]
#[test]
fn an_unreadable_folder_is_not_an_empty_one() {
    let folder = Folder::new("locked-folder");
    let project = falling();
    let path = Desk::open(&project, &folder).keep();
    {
        let Some(_locked) = locked(path.parent().unwrap()) else {
            return;
        };
        let desk = Desk::open(&project, &folder);
        let unread = nothing_but(KeptTrouble::FolderUnreadable);
        assert_eq!(desk.standing(), unread);
        let refused = desk.bodies().kept_on(&desk.stock.shelves.physics);
        assert_eq!(
            refused.err().unwrap().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
    assert!(Desk::open(&project, &folder).standing().kept.is_some());
}

/// Файл с этим самым именем не открыть, и никто из него ещё не играл. Сказать «ничего не лежит» нельзя.
#[cfg(unix)]
#[test]
fn a_file_that_was_never_opened_is_not_absent() {
    let folder = Folder::new("locked-file");
    let project = falling();
    let path = Desk::open(&project, &folder).keep();
    {
        let Some(_locked) = locked(&path) else {
            return;
        };
        let desk = Desk::open(&project, &folder);
        assert_eq!(desk.standing(), nothing_but(KeptTrouble::Unreadable));
        let refused = desk.bodies().kept_on(&desk.stock.shelves.physics);
        assert_eq!(
            refused.err().unwrap().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
    assert!(Desk::open(&project, &folder).standing().kept.is_some());
}

/// Файл прежнего вида: ни сумм, ни края предметов в нём нет, и то ли это падение, не узнать. Из него не играют.
#[test]
fn a_file_of_the_former_kind_is_not_played() {
    let folder = Folder::new("former-kind");
    let project = falling();
    let path = Desk::open(&project, &folder).keep();
    for mark in ["FASTICUT-FL1", "FASTICUT-FL2"] {
        let mut whole = fs::read(&path).unwrap();
        whole[..mark.len()].copy_from_slice(mark.as_bytes());
        fs::write(&path, whole).unwrap();
        let desk = Desk::open(&project, &folder);
        assert!(!desk.is_read(1.0), "{mark}");
        assert_eq!(desk.standing().kept, None, "{mark}");
    }
}
