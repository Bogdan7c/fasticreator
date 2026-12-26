//! Кнопки «Prepare now» и «Keep with project» от нажатия до файла и обратно.
#![allow(clippy::unwrap_used)]
use super::*;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let own = format!("fasticreator-physics-desk-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(own);
        // Следы прошлого запуска, если он упал.
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn put(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, name).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Не убралась — не беда: это временная папка.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// «Save As» забирает закреплённое с собой, а открытый другой проект чужого не получает.
#[test]
fn kept_physics_follows_the_project_file() {
    let folder = Folder::new("follow");
    let [one, two, three] =
        ["one.fcreator", "two.fcreator", "three.fcreator"].map(|name| folder.0.join(name));
    folder.put("one Physics/00000000000000aa.physics");
    let mut desk = PhysicsDesk::default();
    let mut go = |path: &Path, is_same_document: bool| {
        let (woken, wakes) = channel();
        desk.move_to(Some(path), is_same_document, move || {
            woken.send(()).unwrap()
        });
        // Без копирования будить некому, и ждать не приходится.
        wakes.recv().ok().map(|()| desk.copied().unwrap().unwrap())
    };
    assert_eq!(go(&one, false), None);
    assert_eq!(go(&two, true), Some(()));
    let copied = folder.0.join("two Physics/00000000000000aa.physics");
    assert!(copied.is_file(), "сохранили под другим именем");
    assert_eq!(go(&three, false), None);
    assert!(!folder.0.join("three Physics").exists(), "открыли другой");
}

/// Удаляется только своё, а папка — лишь когда опустела.
#[test]
fn removing_takes_only_our_files() {
    let folder = Folder::new("remove");
    let own = folder.put("film Physics/00000000000000aa.physics");
    let foreign = folder.put("film Physics/notes.txt");
    let gone = folder.0.join("film Physics/00000000000000bb.physics");
    remove(&[own.clone(), gone]).unwrap();
    assert!(!own.exists() && foreign.is_file());
    fs::remove_file(&foreign).unwrap();
    let last = folder.put("film Physics/00000000000000cc.physics");
    remove(&[last]).unwrap();
    assert!(!folder.0.join("film Physics").exists());
}
