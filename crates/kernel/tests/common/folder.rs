//! Папка на диске на одну проверку. Уходит вместе с ней, даже если та упала.
use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        let place = std::env::temp_dir().join(format!("kernel-{name}-{}", std::process::id()));
        fs::create_dir_all(&place).unwrap();
        // Сам временный каталог тоже бывает за ссылкой.
        Self(place.canonicalize().unwrap())
    }

    pub fn place(&self) -> &Path {
        &self.0
    }

    pub fn path(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }

    /// Файл с этим содержимым и путь к нему.
    pub fn file(&self, name: &str, content: &str) -> String {
        fs::write(self.0.join(name), content).unwrap();
        self.path(name)
    }

    /// Ссылка на файл этой же папки. Стояла на другой — переводят на этот.
    pub fn link(&self, name: &str, to: &str) -> String {
        let link = self.0.join(name);
        let _ = fs::remove_file(&link);
        link_to(&self.0.join(to), &link);
        self.path(name)
    }

    pub fn remove(&self, name: &str) {
        fs::remove_file(self.0.join(name)).unwrap();
    }
}

/// Ссылка на файл. Windows различает ссылки на файлы и на папки и заводит их своей дорогой.
pub fn link_to(file: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(file, link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(file, link).unwrap();
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
