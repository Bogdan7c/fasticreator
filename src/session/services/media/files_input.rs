//! Просьба ввезти файлы. У всех ввозов она одна: картинки, рисунки и таблицы отличаются тем, что из файла выходит, а не тем, как о нём просят.
use protocol::{Refusal, RefusalCode, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilesInput {
    /// Полные пути. На каждый файл — своя работа, в том же порядке: один не прочитался — остальные лягут всё равно.
    paths: Vec<String>,
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

impl FilesInput {
    /// Та же просьба от своего кода.
    pub fn of(paths: Vec<String>, variant: VariantId) -> Self {
        Self {
            paths,
            variant: Some(variant),
        }
    }

    pub(super) const fn variant(&self) -> Option<VariantId> {
        self.variant
    }

    /// По просьбе на файл.
    pub(super) fn one_by_one(self) -> Vec<Self> {
        let variant = self.variant;
        let each = self.paths.into_iter();
        let each = each.map(|path| Self {
            paths: vec![path],
            variant,
        });
        each.collect()
    }

    /// Единственный файл такой просьбы.
    pub(super) fn sole(self) -> Result<NamedFile, Refusal> {
        NamedFile::sole(self.paths)
    }
}

/// Файл, каким его назвал заказчик.
pub(super) struct NamedFile(pub String);

impl NamedFile {
    pub fn sole(paths: Vec<String>) -> Result<Self, Refusal> {
        let [path] = <[String; 1]>::try_from(paths)
            .map_err(|_| Refusal::new(RefusalCode::Malformed).in_field("paths"))?;
        Ok(Self(path))
    }
}
