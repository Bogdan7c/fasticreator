//! Рабочие ветки проекта рядом с ним в файле.
//!
//! Главная ветка — сам проект, и записан он как прежде. Остальные записаны отличиями ([`super::patch`]): начало ветки — от
//! главной, а её нынешнее состояние — от начала. Поэтому проект без веток не меняется ни на байт, а ветка весит столько, сколько
//! в ней сделано.
use super::{
    error::{LoadError, WriteError},
    patch::{ChangeFile, change, changes_between},
    schema::ProjectFile,
};
use crate::model::project::Project;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Номер главной ветки. Не настройка: по нему её узнают в каждом файле.
pub const MAIN_VARIANT: u64 = 1;

/// Больше веток в файле не бывает: столько из него читают, столько в него и пишут. Не настройка: каждая ветка — ещё два
/// документа в памяти, и файл с миллионом веток повесил бы программу раньше, чем человек понял бы почему. Предел один и у того,
/// кто ветки заводит, поэтому записанное открывается всегда, что бы ни стояло в настройках.
pub const MOST_VARIANTS: usize = 4_000;

/// Дальше этого номера веток не выдают. Не настройка: у программ, чьи числа — дроби двойной точности, большие целые
/// сливаются с соседними, и две ветки стали бы одной.
pub const LAST_VARIANT: u64 = (1 << 53) - 1;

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
    /// По порядку номеров. Родитель бывает и позже выросшей из него: порядок ничего не значит.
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
) -> Result<Option<VariantsFile>, WriteError> {
    if *variants == Variants::default() {
        return Ok(None);
    }
    if variants.list.len() > MOST_VARIANTS {
        return Err(WriteError::TooManyVariants {
            found: variants.list.len(),
            most: MOST_VARIANTS,
        });
    }
    let value =
        |record: &ProjectFile| serde_json::to_value(record).map_err(WriteError::not_serializable);
    let mut list = Vec::with_capacity(variants.list.len());
    if !variants.list.is_empty() {
        let main = value(main)?;
        for variant in &variants.list {
            let base = value(&record(&variant.base))?;
            let now = value(&record(&variant.document))?;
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

impl VariantsFile {
    /// Сходятся ли ветки друг с другом: номера разные и уже выданы, родители на месте, никто не вырос сам из себя. Проверяют
    /// всё сразу и раньше, чем прочитают хоть один документ.
    fn check(&self) -> Result<(), LoadError> {
        if self.list.len() > MOST_VARIANTS {
            return Err(LoadError::TooManyVariants {
                found: self.list.len(),
                most: MOST_VARIANTS,
            });
        }
        if self.next > LAST_VARIANT {
            return Err(LoadError::VariantNumbersEnded { next: self.next });
        }
        let mut parents: HashMap<u64, &VariantFile> = HashMap::with_capacity(self.list.len());
        for variant in &self.list {
            let is_issued = variant.id > MAIN_VARIANT && variant.id < self.next;
            if !is_issued || parents.insert(variant.id, variant).is_some() {
                return Err(variant.broken());
            }
        }
        // Ветки, от которых дошли до главной. Пройденное второй раз не обходят.
        let mut rooted: HashSet<u64> = HashSet::from([MAIN_VARIANT]);
        for variant in &self.list {
            let (mut way, mut at) = (HashSet::new(), variant);
            while !rooted.contains(&at.id) {
                if !way.insert(at.id) {
                    return Err(at.broken());
                }
                if at.parent == MAIN_VARIANT {
                    break;
                }
                at = parents.get(&at.parent).ok_or_else(|| at.broken())?;
            }
            rooted.extend(way);
        }
        Ok(())
    }
}

impl VariantFile {
    fn broken(&self) -> LoadError {
        LoadError::BrokenVariant {
            name: self.name.clone(),
        }
    }
}

/// Собирает ветки. `main` — запись главной из этого же файла, `document` — прочитанный из неё документ.
pub(super) fn variants_of(
    mut file: VariantsFile,
    main: &Value,
    document: &Project,
    restore: impl Fn(ProjectFile) -> Result<Project, LoadError>,
) -> Result<Variants, LoadError> {
    file.check()?;
    file.list.sort_unstable_by_key(|variant| variant.id);
    let is_shown = |variant: &VariantFile| variant.id == file.shown;
    // Взгляд — мелочь: ради него проект не отнимают.
    let is_known = file.list.iter().any(is_shown);
    let shown = if is_known { file.shown } else { MAIN_VARIANT };
    let mut list: Vec<SavedVariant> = Vec::with_capacity(file.list.len());
    for variant in file.list {
        let read = |record: Value| -> Result<Project, LoadError> {
            let record = serde_json::from_value(record).map_err(|_| variant.broken())?;
            restore(record).map_err(|_| variant.broken())
        };
        // Разошедшегося нет — это тот же самый документ, и читать его второй раз незачем.
        let is_from_main = variant.base.is_empty();
        let changed = (!is_from_main || !variant.changes.is_empty())
            .then(|| change(main.clone(), &variant.base).map_err(|_| variant.broken()))
            .transpose()?;
        let base = match &changed {
            Some(record) if !is_from_main => read(record.clone())?.sharing_with(document),
            _ => document.clone(),
        };
        let own = match changed {
            Some(record) if !variant.changes.is_empty() => {
                let now = change(record, &variant.changes).map_err(|_| variant.broken())?;
                read(now)?.sharing_with(&base)
            }
            _ => base.clone(),
        };
        list.push(SavedVariant {
            id: variant.id,
            name: variant.name,
            parent: variant.parent,
            made_by: variant.made_by,
            base,
            document: own,
        });
    }
    Ok(Variants {
        shown,
        next: file.next.max(MAIN_VARIANT + 1),
        list,
    })
}
