//! Сокет Unix: чья папка, чей сокет и сколько места у имени.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use channel::{LocalPlace, OpenError};
use common::*;
use std::{
    fs,
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::PathBuf,
};

/// Своя папка проверки; кончится вместе с ней.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("fcu-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Self(folder)
    }

    fn place(&self) -> LocalPlace {
        LocalPlace {
            folder: self.0.clone(),
            name: "editor.sock".to_owned(),
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mode(path: &std::path::Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn the_socket_and_its_folder_are_for_the_owner_only() {
    let bench = Bench::new();
    let folder = Folder::new("private");
    let local = bench.door.open_local(&folder.place()).unwrap();
    assert_eq!(mode(&folder.0), 0o700);
    assert_eq!(mode(local.path()), 0o600);
}

/// Папку, куда могут зайти другие, дверь не исправляет молча, а называет.
#[test]
fn a_folder_open_to_others_is_refused() {
    let bench = Bench::new();
    let folder = Folder::new("open");
    fs::create_dir(&folder.0).unwrap();
    fs::set_permissions(&folder.0, fs::Permissions::from_mode(0o755)).unwrap();
    let refused = bench.door.open_local(&folder.place()).err().unwrap();
    assert!(matches!(refused, OpenError::NotPrivate(named) if named == folder.0));
    assert_eq!(mode(&folder.0), 0o755);
    // Ссылка на закрытую папку — тоже не она.
    let link = Folder::new("link");
    fs::set_permissions(&folder.0, fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(&folder.0, &link.0).unwrap();
    let refused = bench.door.open_local(&link.place()).err().unwrap();
    assert!(matches!(refused, OpenError::NotPrivate(_)));
    fs::remove_file(&link.0).unwrap();
}

/// Имя сокета у системы короткое. Длинному пути отказывают словами о длине, а не загадочным «invalid argument», и папок ради
/// него не заводят. Самый длинный из возможных при этом работает.
#[test]
fn a_path_too_long_for_a_socket_is_named_so() {
    let bench = Bench::new();
    let folder = Folder::new("long");
    let place = |bytes: usize| {
        let name = "editor.sock";
        let around = folder.0.as_os_str().len() + name.len() + 2;
        LocalPlace {
            folder: folder.0.join("n".repeat(bytes - around)),
            name: name.to_owned(),
        }
    };
    let longest = if cfg!(target_os = "linux") { 107 } else { 103 };
    let refused = bench.door.open_local(&place(longest + 1)).err().unwrap();
    assert!(
        matches!(refused, OpenError::TooLong { bytes, most, .. } if (bytes, most) == (longest + 1, longest)),
        "{refused}"
    );
    assert!(refused.to_string().contains("choose a shorter folder"));
    assert!(!folder.0.exists());
    let local = bench.door.open_local(&place(longest)).unwrap();
    UnixStream::connect(local.path()).unwrap();
}
