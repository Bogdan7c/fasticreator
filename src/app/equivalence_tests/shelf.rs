//! Что лежит на полках исполнителя и с какой записью связана графика документа. Ключ шаблона — случайная личность,
//! новая при каждом сохранении, поэтому вместо числа ставят то, на какую запись полки оно указывает.
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Cursor, path::Path};
use template_file::{AttachedFile, Folder, Limits, TemplateFile};

/// Полки по именам файлов.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Shelved {
    pub(super) files: BTreeMap<String, Value>,
    /// Ключ шаблона и его издание, и запись, в которой они лежат.
    keys: Vec<(String, String, String)>,
}

impl Shelved {
    pub(super) fn read(folder: &Path) -> Self {
        let mut shelved = Self::default();
        shelved.walk(folder, folder);
        // Внутри самой записи её ключ тоже случаен.
        let keys = shelved.keys.clone();
        for file in shelved.files.values_mut() {
            name_keys(file, &keys);
        }
        shelved
    }

    fn walk(&mut self, root: &Path, folder: &Path) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                self.walk(root, &path);
                continue;
            }
            let name = path.strip_prefix(root).unwrap().display().to_string();
            let bytes = std::fs::read(&path).unwrap();
            let content = self.content(&name, bytes);
            self.files.insert(name, content);
        }
    }

    /// Шаблон — архив: сравнивают то, что в нём, а не то, как его сжали. Остальное — как лежит.
    fn content(&mut self, name: &str, bytes: Vec<u8>) -> Value {
        let limits = Limits {
            attachments: u64::MAX / 2,
        };
        let Ok(mut template) = TemplateFile::open(Cursor::new(&bytes), limits) else {
            return match String::from_utf8(bytes) {
                Ok(text) => json!(text),
                Err(binary) => json!(binary.into_bytes()),
            };
        };
        let manifest = template.manifest().clone();
        let (key, edition) = (manifest.key.clone(), manifest.edition.clone());
        self.keys.push((key, edition, name.to_owned()));
        let project = template.project().unwrap();
        let project: Value = serde_json::from_slice(&project).unwrap();
        let media = manifest.media.iter();
        let media: Vec<Value> = media
            .map(|file| unpacked(&mut template, Folder::Media, file))
            .collect();
        let fonts = manifest.fonts.iter().map(|font| {
            let files = font.files.iter();
            let files: Vec<Value> = files
                .map(|file| unpacked(&mut template, Folder::Fonts, file))
                .collect();
            json!({ "family": font.family, "files": files })
        });
        let fonts: Vec<Value> = fonts.collect();
        json!({
            "edition": manifest.edition,
            "media": media,
            "fonts": fonts,
            "project": project,
        })
    }

    /// Заменяет ключи шаблонов во всём, что о них говорит, на названия записей.
    pub(super) fn name_keys(&self, document: &mut Value) {
        name_keys(document, &self.keys);
    }
}

/// Приложение распаковывают, а не верят описи: имя файла — отпечаток содержимого, и распаковка сверяет одно с другим.
fn unpacked(
    template: &mut TemplateFile<Cursor<&Vec<u8>>>,
    folder: Folder,
    file: &AttachedFile,
) -> Value {
    let content = match template.unpack(folder, file, std::io::sink()) {
        Ok(()) => "цело".to_owned(),
        Err(why) => why.to_string(),
    };
    json!({ "name": file.name(), "content": content })
}

pub(super) fn name_keys(value: &mut Value, keys: &[(String, String, String)]) {
    match value {
        Value::Object(fields) => {
            if let Some(mark) = fields.get_mut("template").and_then(Value::as_object_mut)
                && let Some(key) = mark.get("key").and_then(Value::as_str)
            {
                let edition = mark.get("edition").and_then(Value::as_str);
                let entry = keys.iter().find(|(own, ..)| *own == key);
                let named = match entry {
                    Some((_, own, name)) if Some(own.as_str()) == edition => {
                        format!("запись {name}")
                    }
                    Some((_, _, name)) => format!("другое издание записи {name}"),
                    None => "ключ без записи на полке".to_owned(),
                };
                mark.insert("key".to_owned(), json!(named));
            }
            fields.values_mut().for_each(|inner| name_keys(inner, keys));
        }
        Value::Array(items) => items.iter_mut().for_each(|item| name_keys(item, keys)),
        _ => {}
    }
}
