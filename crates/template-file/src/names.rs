//! Шаблон ли это, судя по имени файла. Диска здесь нет.
use std::path::Path;

/// Расширение файла шаблона. Не настройка: по нему файл узнают при вставке.
pub const EXTENSION: &str = "fcreatortemplate";
/// Всё, что открывается: последним стоит расширение прежнего имени программы.
pub const EXTENSIONS: [&str; 2] = [EXTENSION, "fcuttemplate"];

pub fn is_template(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.is_some_and(|own| {
        EXTENSIONS
            .iter()
            .any(|known| own.eq_ignore_ascii_case(known))
    })
}
