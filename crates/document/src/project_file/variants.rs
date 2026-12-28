//! Рабочие ветки проекта рядом с ним в файле.
//!
//! Главная ветка — сам проект, и записан он как прежде. Остальные записаны отличиями ([`super::patch`]): начало ветки — от
//! главной, а её нынешнее состояние — от начала. Поэтому проект без веток не меняется ни на байт, а ветка весит столько, сколько
//! в ней сделано.
use super::{
    error::LoadError,
    patch::{ChangeFile, change, changes_between},
    schema::ProjectFile,
};
use crate::model::project::Project;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Номер главной ветки. Не настройка: по нему её узнают в каждом файле.
pub const MAIN_VARIANT: u64 = 1;

/// Рабочая ветка: что в ней сделано и от чего это отсчитано.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedVariant {
    pub id: u64,
    pub name: String,
    /// От какой ветки она выросла и куда её принимают.
    pub parent: u64,
    /// Коннектор, который её завёл. `None` — человек.
    pub made_by: Option<String>,
    /// Документ родителя, от которого отсчитана работа. Принятая её часть сюда уже входит.
    pub base: Project,
    pub document: Project,
}

/// Все ветки проекта, кроме главной.
#[derive(Debug, Clone, PartialEq)]
pub struct Variants {
    /// Какую показывало окно.
    pub shown: u64,
    /// Номер, который получит следующая. Номера убранных веток не возвращаются: по ним помнят прежние ответы и ссылки.
    pub next: u64,
    /// По порядку появления: родитель раньше выросшей из него.
    pub list: Vec<SavedVariant>,
}

impl Variants {
    /// Проект с одной главной веткой.
    pub const NONE: Self = Self {
        shown: MAIN_VARIANT,
        next: MAIN_VARIANT + 1,
        list: Vec::new(),
    };
}

impl Default for Variants {
    fn default() -> Self {
        Self::NONE
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VariantsFile {
    pub shown: u64,
    pub next: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub list: Vec<VariantFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VariantFile {
    pub id: u64,
    pub name: String,
    pub parent: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_by: Option<String>,
    /// Чем начало ветки отличается от главной.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub base: Vec<ChangeFile>,
    /// Чем ветка отличается от своего начала.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<ChangeFile>,
}

/// Описывает ветки. `record` — как описывают один документ. `None` — веток нет и не было.
pub(super) fn variants_file(
    main: &ProjectFile,
    variants: &Variants,
    record: impl Fn(&Project) -> ProjectFile,
) -> serde_json::Result<Option<VariantsFile>> {
    if *variants == Variants::default() {
        return Ok(None);
    }
    let mut list = Vec::with_capacity(variants.list.len());
    if !variants.list.is_empty() {
        let main = serde_json::to_value(main)?;
        for variant in &variants.list {
            let base = serde_json::to_value(record(&variant.base))?;
            let now = serde_json::to_value(record(&variant.document))?;
            list.push(VariantFile {
                id: variant.id,
                name: variant.name.clone(),
                parent: variant.parent,
                made_by: variant.made_by.clone(),
                changes: changes_between(&base, &now),
                base: changes_between(&main, &base),
            });
        }
    }
    Ok(Some(VariantsFile {
        shown: variants.shown,
        next: variants.next,
        list,
    }))
}

/// Собирает ветки. `main` — запись главной из этого же файла, `document` — прочитанный из неё документ.
pub(super) fn variants_of(
    file: VariantsFile,
    main: &Value,
    document: &Project,
    restore: impl Fn(ProjectFile) -> Result<Project, LoadError>,
) -> Result<Variants, LoadError> {
    let mut list: Vec<SavedVariant> = Vec::with_capacity(file.list.len());
    for variant in file.list {
        let broken = || LoadError::BrokenVariant {
            name: variant.name.clone(),
        };
        let is_known = |id| id == MAIN_VARIANT || list.iter().any(|known| known.id == id);
        if is_known(variant.id) || !is_known(variant.parent) || variant.id >= file.next {
            return Err(broken());
        }
        let base = change(main.clone(), &variant.base).map_err(|_| broken())?;
        let now = change(base.clone(), &variant.changes).map_err(|_| broken())?;
        let read = |record: Value| -> Result<Project, LoadError> {
            let record = serde_json::from_value(record).map_err(|_| broken())?;
            restore(record).map_err(|_| broken())
        };
        let base = read(base)?.sharing_with(document);
        let own = read(now)?.sharing_with(&base);
        list.push(SavedVariant {
            id: variant.id,
            name: variant.name,
            parent: variant.parent,
            made_by: variant.made_by,
            base,
            document: own,
        });
    }
    let is_known = file.shown == MAIN_VARIANT || list.iter().any(|known| known.id == file.shown);
    Ok(Variants {
        // Взгляд — мелочь: ради него проект не отнимают.
        shown: if is_known { file.shown } else { MAIN_VARIANT },
        next: file.next.max(MAIN_VARIANT + 1),
        list,
    })
}
