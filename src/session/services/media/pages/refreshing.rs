//! Вслед за файлом: вещь перечитывают из её файла или дают ей другой.
//!
//! За файлами, за которыми вещи идут, служба следит сама и заказывает себя, когда какой-нибудь изменился. Работа своя у каждой ветки: и вещь в ней своя.
use super::{OwnFile, Page, Refresh, edit, taken_from};
use crate::{
    engine::ports::input,
    model::{knowledge::Knowledge, project::Project},
    session::works::{
        craft::{
            About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, Replaced,
            SignsOfLife, Telling, Wanted,
        },
        standing::Situation,
        tools::Memory,
        underway::Underway,
    },
};
use kernel::{Reading, ReadingAsked, reasons};
use operations::wire::{Around, ids::Numbered as _};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, VariantId};
use serde_json::{Map, json};
use std::{
    collections::BTreeSet,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    marker::PhantomData,
    path::PathBuf,
    sync::Arc,
};

/// `drawing.refresh`, `table.refresh`.
pub(in crate::session::services::media) struct Refreshing<Kind>(PhantomData<Kind>);

impl<Kind> Refreshing<Kind> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

pub(in crate::session::services::media) struct RefreshErrand<Id> {
    thing: Id,
    from: Source,
}

/// Откуда вещь берут на этот раз.
enum Source {
    /// Из её же файла. Путь — как в документе.
    Own(PathBuf),
    /// Из другого, и дальше она идёт за ним. Путь — каким его прислали.
    Other(String),
}

/// Файл этой вещи.
fn file_of<Kind: Page>(document: &Project, thing: Kind::Id) -> Option<OwnFile> {
    let mut filed = Kind::filed(document).into_iter();
    let own = filed.find(|(own, _)| own.name() == thing.name());
    own.map(|(_, file)| file)
}

/// Вещь сделана в редакторе: перечитывать нечего.
fn has_no_file(field: &str) -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotAllowedHere);
    refusal.because(reasons::MEDIA_NO_FILE).in_field(field)
}

impl<Kind: Page> Craft for Refreshing<Kind> {
    type Input = Kind::RefreshInput;
    type Errand = RefreshErrand<Kind::Id>;

    fn described(&self) -> Described {
        Described {
            id: Kind::REFRESH.id,
            summary: Kind::REFRESH.summary,
            doing: Kind::REFRESH.doing,
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly, Right::ReadFiles],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::OneStep,
            answer: Map::new(),
            refusals: Kind::REFUSALS,
        }
    }

    fn variant_of(&self, input: &Self::Input) -> Option<VariantId> {
        Kind::variant_of(input)
    }

    fn order(
        &self,
        input: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<Ordered<Self::Errand>, Refusal> {
        let input: Refresh<Kind::Id> = input.into();
        let frozen = asking.frozen()?;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let thing = input::field(input.thing, &around, Kind::THING)?;
        let from = match input.path {
            Some(path) => Source::Other(path),
            None => {
                let own = file_of::<Kind>(&frozen.document, thing);
                Source::Own(own.ok_or_else(|| has_no_file(Kind::THING))?.path)
            }
        };
        Ok(Ordered::about(frozen, RefreshErrand { thing, from }))
    }

    /// Файл другой — чего ни коснись, хоть содержимого, хоть одного времени записи, — за дело берутся один раз: ключ называет сам файл, а не то, чем он отличается от
    /// документа. Поэтому возвращённое через «Отменить» не перечитывают, пока файл не сменится снова.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, Self::Errand>> {
        let mut followed = Vec::new();
        for frozen in &now.open.documents {
            let filed = Kind::filed(&frozen.document).into_iter();
            let filed = filed.filter(|(_, file)| file.is_followed);
            followed.extend(filed.map(|(thing, file)| (frozen, thing, file.path)));
        }
        let paths = followed.iter().map(|(.., path)| path.clone());
        let paths: BTreeSet<PathBuf> = paths.collect();
        let pages = &now.memory.media.pages;
        pages.follow(
            Kind::REFRESH.id,
            paths,
            now.settings.media.files_checked_every,
        );
        // Сначала — ветка, на которую смотрят.
        followed.sort_by_key(|(frozen, ..)| frozen.variant != now.open.shown);
        let wanted = followed.into_iter().filter_map(|(frozen, thing, path)| {
            let standing = pages.standing(&path)?;
            let (variant, name) = (frozen.variant.0, thing.name());
            let key = format!("{variant}/{name}/{}@{standing}", path.display());
            Some(Wanted::new(key, move || {
                let from = Source::Own(path);
                Ordered::ahead(frozen.clone(), RefreshErrand { thing, from })
            }))
        });
        wanted.collect()
    }

    /// О неудаче чтения работа говорит сама, а «идёт» здесь не отвечают никому: вещь остаётся прежней, пока файл не сменится снова.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Тот же ли у вещи файл и идёт ли она за ним: дали другой — эта работа опоздала. Содержимое сверяют, когда правка ложится.
    fn inputs(&self, errand: &Self::Errand, document: &Project, _: &Knowledge) -> Inputs {
        let mut print = DefaultHasher::new();
        file_of::<Kind>(document, errand.thing).hash(&mut print);
        Inputs::of([("file".to_owned(), print.finish())])
    }

    /// За каким файлом вещь идёт и идёт ли. Велели тем временем не следить — дальше её правят рукой, и повтор принёс бы поверх содержимое файла. А правленное рукой внутри графики обновление бережёт само.
    fn replaces(&self, errand: &Self::Errand, document: &Project, _: &Knowledge) -> Vec<Replaced> {
        let file = file_of::<Kind>(document, errand.thing);
        let file = file.map(|own| Replaced::of("file", &own));
        file.into_iter().collect()
    }

    fn make(&self, errand: &Self::Errand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let thing = errand.thing;
        let pages = &underway.tools().media.memory.pages;
        match &errand.from {
            Source::Own(named) => {
                let real = underway.enter(Right::ReadFiles, &named.to_string_lossy())?;
                let content = taken_from::<Kind>((real.as_path(), named), underway);
                let content = content.inspect_err(|refusal| {
                    // Работу бросили — о файле это не говорит ничего.
                    if !underway.should_stop() {
                        pages.is_in_trouble(underway.project(), named, refusal);
                    }
                })?;
                pages.is_read(named);
                let content = Arc::new(content);
                let page = Arc::clone(&content);
                Ok(Made::edit(edit::<Kind>(
                    content,
                    Some(thing),
                    move |document| Ok(Kind::renewed(&page, thing, document)),
                )))
            }
            Source::Other(path) => {
                let real = underway.enter(Right::ReadFiles, path)?;
                let path = real.as_path();
                Kind::check_name(path)?;
                let content = Arc::new(taken_from::<Kind>((path, path), underway)?);
                pages.is_read(path);
                let page = Arc::clone(&content);
                Ok(Made::edit(edit::<Kind>(
                    content,
                    Some(thing),
                    move |document| {
                        let command = Kind::from_now_on(&page, thing, document);
                        command.map(Some).ok_or_else(|| has_no_file(Kind::THING))
                    },
                )))
            }
        }
    }

    fn readings(&self) -> Vec<Telling> {
        vec![Telling {
            id: Kind::PROBLEMS.id,
            summary: Kind::PROBLEMS.summary,
            input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            output: json!({
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        Kind::THING: { "type": "string" },
                        "path": { "type": "string" },
                        "refusal": {
                            "type": "object",
                            "description": "Та же причина, какой отказала бы работа.",
                        },
                    },
                },
            }),
            rights: &[Right::ReadContent],
            acts_on: ActsOn::OneVariant,
            refusals: &[],
        }]
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        let filed = Kind::filed(&asked.frozen.document).into_iter();
        let troubles = filed.filter_map(|(thing, file)| {
            let refusal = memory.media.pages.trouble(&file.path)?;
            Some(json!({
                Kind::THING: thing.name(),
                "path": file.path.display().to_string(),
                "refusal": refusal,
            }))
        });
        Ok(Reading {
            items: troubles.collect(),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        Kind::trial_of_refresh()
    }
}
