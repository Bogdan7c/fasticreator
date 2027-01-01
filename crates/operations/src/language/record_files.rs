//! Файлы, которые называет запись проекта внутри входа (шаблон графики). Их прочтёт тот, кто запись примет, поэтому право
//! спрашивают на каждый, как на названный отдельно, и в документ уходит настоящий путь.
use document::project_file::decode;
use serde_json::Value;
use std::collections::BTreeSet;

/// Зовёт `visit` на пути каждого файла внутри записи. Запись без файлов не называет ничего; кусок монтажа называет материал
/// номерами из открытого документа. Нечитаемую запись команда не примет.
pub(super) fn each_record_file(record: &mut Value, visit: &mut dyn FnMut(&mut String)) {
    let Ok(project) = decode(record.to_string().as_bytes()) else {
        return;
    };
    let files: BTreeSet<&str> = project.named_files().collect();
    if files.is_empty() {
        return;
    }
    let mut missed = files.clone();
    each_path(record, &mut |path| {
        if let Some(found) = files.get(path.as_str()) {
            missed.remove(found);
            visit(path);
        }
    });
    // Файл, который запись держит не там, где его ищут, без права всё равно не остаётся.
    for file in missed {
        visit(&mut file.to_owned());
    }
}

/// Пути в записи лежат в полях `path`: у материала, рисунка и таблицы.
fn each_path(value: &mut Value, visit: &mut dyn FnMut(&mut String)) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                match value {
                    Value::String(path) if name == "path" => visit(path),
                    _ => each_path(value, visit),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| each_path(item, visit)),
        _ => {}
    }
}
