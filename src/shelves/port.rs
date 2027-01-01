//! Личные полки для чужих программ: что на них лежит, прочесть, положить, переименовать, убрать, взять файл снаружи и отдать наружу.
//! Это порт ядра: права оно проверило, а исполняет просьбу тот же хозяин, что и у окна.
//!
//! Вещь на проводе — на том же языке, каким правят проект: прочитанный набор сразу годится для `effect.set_values`, стиль — для вида
//! титра, код — для эффекта `own`. Разбирают и описывают вход в [`input`], ответы собирают в [`told`].
mod input;
mod told;

use super::{
    from_document::Source,
    home::ShelvesHome,
    order::{Deed, Exported, NotDone, Order, named},
};
use crate::engine::ports::input::{read, schema_of};
use input::{ExportInput, GetInput, ImportInput, ListInput, PutInput, RemoveInput, RenameInput};
use kernel::{
    Acted, Actions, Asked, Cause, Frozen, Host, Reading, ReadingAsked, Readings, reasons,
};
use operations::Access;
use protocol::{
    ActsOn, Capability, CapabilityKind, HistoryEffect, Refusal, RefusalCode, Right, ShelfItem,
    ShelfName, Value, VariantId,
};
use serde::Serialize;
use serde_json::json;
use std::path::Path;

const LIST: &str = "shelf.list";
const GET: &str = "shelf.get";
const PUT: &str = "shelf.put";
const RENAME: &str = "shelf.rename";
const REMOVE: &str = "shelf.remove";
const IMPORT: &str = "shelf.import";
const EXPORT: &str = "shelf.export";

/// Порт полок. Ядру он даёт и чтения, и действия.
pub struct ShelvesPort {
    home: ShelvesHome,
}

/// Чего у полки вообще просят.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Ability {
    Put,
    Rename,
    Remove,
    Import,
    Export,
}

/// Что умеет полка. Окно с ней делает то же самое, и ничего сверх этого чужая программа не получает: эффекты, таблицы и шрифты человек
/// убирает руками в папке, а отдавать шрифты наружу не позволяют лицензии многих из них.
const fn abilities(shelf: ShelfName) -> &'static [Ability] {
    use Ability::{Export, Import, Put, Remove, Rename};
    match shelf {
        ShelfName::EffectPresets | ShelfName::Curves | ShelfName::TitleStyles => {
            &[Put, Rename, Remove]
        }
        ShelfName::Effects => &[Put, Import, Export],
        ShelfName::Luts => &[Import, Export],
        ShelfName::Templates => &[Put, Rename, Remove, Import, Export],
        ShelfName::Fonts => &[Import],
        _ => &[],
    }
}

/// Можно ли велеть полке заменить лежащее. В папках эффектов, таблиц и шрифтов программа чужого не трогает никогда.
const fn replaces(shelf: ShelfName) -> bool {
    matches!(
        shelf,
        ShelfName::EffectPresets
            | ShelfName::Curves
            | ShelfName::TitleStyles
            | ShelfName::Templates
    )
}

impl ShelvesPort {
    pub fn new(home: ShelvesHome) -> Self {
        Self { home }
    }

    /// Вещи одной полки страницей или все полки списком.
    fn list(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let ListInput { shelf, effect } = read(asked.input)?;
        let Some(shelf) = shelf else {
            let shelves = ShelfName::ALL.map(|shelf| told::shelf(&self.home.shown(shelf), shelf));
            let version = self.home.seen().version;
            let items = json!({ "version": version, "shelves": shelves });
            return Ok(Reading { items, next: None });
        };
        let seen = self.home.shown(shelf);
        let after = asked.page.and_then(|page| page.after.as_deref());
        // Вещи, после которой продолжают, могло уже и не стать: продолжают с той, что стояла бы за ней.
        let after = after.map(serde_json::from_str::<ShelfItem>).transpose();
        let after = after.map_err(|_| {
            let refusal = Refusal::new(RefusalCode::Malformed);
            refusal
                .because(reasons::MESSAGE_MALFORMED)
                .in_field("page.after")
        })?;
        let most = asked.page.map_or(usize::MAX, |page| page.most as usize);
        let mut rest = told::items(&seen.contents, shelf);
        rest.retain(|(item, _)| {
            let is_wanted = effect.is_none() || item.effect == effect;
            is_wanted && after.as_ref().is_none_or(|after| item > after)
        });
        let next = (rest.len() > most).then(|| most.checked_sub(1).map(|last| &rest[last].0));
        let next = next
            .flatten()
            .and_then(|item| serde_json::to_string(item).ok());
        rest.truncate(most);
        let list: Vec<_> = rest.into_iter().map(|(_, told)| told).collect();
        let mut items = json!({ "version": seen.version, "shelf": shelf, "items": list });
        told::trouble(&mut items, seen.troubles.get(&shelf));
        Ok(Reading { items, next })
    }

    fn get(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let GetInput {
            shelf,
            name,
            effect,
        } = read(asked.input)?;
        let item = ShelfItem { effect, name };
        let seen = self.home.shown(shelf);
        let known = told::items(&seen.contents, shelf).into_iter();
        let mut known = known.filter(|(own, _)| *own == item);
        let Some((_, mut told)) = known.next() else {
            // Полку, которую не прочесть, пустой не называют.
            let why = seen.troubles.get(&shelf).cloned();
            return Err(refusal(shelf, why.unwrap_or(NotDone::NotThere(item))));
        };
        let content = told::content(&self.home, &seen.contents, shelf, &item);
        if let Some(content) = content.map_err(|why| refusal(shelf, why))? {
            told["content"] = content;
        }
        told["version"] = seen.version.into();
        Ok(Reading {
            items: told,
            next: None,
        })
    }

    fn carry_out(&self, shelf: ShelfName, asked: &Asked, order: Order) -> Result<Acted, Refusal> {
        let cause = Cause::operation(asked.client, asked.operation.clone());
        let done = self.home.carry_out_for_client(order, cause);
        let done = done.map_err(|why| refusal(shelf, why))?;
        Ok(Acted::Done(told::done(shelf, &done)))
    }

    fn put(&self, asked: &Asked, input: PutInput) -> Result<Acted, Refusal> {
        let shelf = input.shelf;
        let (expected, if_taken) = (input.expected, input.if_exists.into());
        let (item, content) = match input.from {
            Some(_) => self.taken(asked, input)?,
            None => self.sent(asked, input)?,
        };
        let deed = Deed::Put {
            item,
            content: Box::new(content),
            if_taken,
        };
        self.carry_out(shelf, asked, Order { deed, expected })
    }

    /// Вещь из монтажа: подтверждённая, на миг просьбы.
    fn taken(
        &self,
        asked: &Asked,
        input: PutInput,
    ) -> Result<(ShelfItem, super::Content), Refusal> {
        let shelf = input.shelf;
        let (from, at) = input.place()?;
        let host = self.home.host().ok_or_else(closing)?;
        // Проект и ветку берут у ядра: права проверены именно в них.
        let frozen = host.frozen(asked.project, asked.variant)?;
        let source = Source {
            document: &frozen.document,
            knowledge: &frozen.knowledge,
        };
        let taken = source.take(shelf, &from, at);
        let taken = taken.map_err(|why| refusal(shelf, why).in_field("from"))?;
        let effect = taken.effect.filter(|_| shelf == ShelfName::EffectPresets);
        // Чей это набор, говорит сам монтаж: названное иначе — ошибка, а не желание.
        let own = effect.map(|id| id.as_str().to_owned());
        if input.effect.is_some() && input.effect != own {
            return Err(input::malformed("effect"));
        }
        let item = ShelfItem {
            effect: own,
            name: input.name,
        };
        Ok((item, taken.content))
    }

    /// Вещь, которую прислали. Монтаж нужен только набору эффекта, который лежит в самом проекте, а знать о таком можно лишь тому, кому проект
    /// открыт.
    fn sent(&self, asked: &Asked, input: PutInput) -> Result<(ShelfItem, super::Content), Refusal> {
        let host = self.home.host().ok_or_else(closing)?;
        let effects = self.home.shown(ShelfName::Effects).contents.effects;
        let may_look = host.lets(asked.client, Right::ReadProject.into());
        let montage = may_look.then(|| open_now(&host, input.variant));
        let content = input.content(montage.transpose()?.as_ref(), &effects)?;
        let item = ShelfItem {
            effect: input.effect,
            name: input.name,
        };
        Ok((item, content))
    }

    fn export(&self, asked: &Asked, input: ExportInput) -> Result<Acted, Refusal> {
        let into = real(asked, &input.path)?;
        let what = match (&input.name, input.from.is_some()) {
            (Some(name), false) => Exported::Item {
                shelf: input.shelf,
                item: named(name),
            },
            (None, true) if input.shelf == ShelfName::Effects => {
                let host = self.home.host().ok_or_else(closing)?;
                let frozen = host.frozen(asked.project, asked.variant)?;
                let source = Source {
                    document: &frozen.document,
                    knowledge: &frozen.knowledge,
                };
                let from = input.from()?;
                let taken = source.take(input.shelf, &from, None);
                let taken = taken.map_err(|why| refusal(input.shelf, why).in_field("from"))?;
                let (super::Content::Effect(files), Some(id)) = (taken.content, taken.effect)
                else {
                    return Err(refusal(input.shelf, NotDone::NothingToTake).in_field("from"));
                };
                Exported::Effect { id, files }
            }
            _ => return Err(input::malformed("name")),
        };
        let deed = Deed::Export { what, into };
        self.carry_out(input.shelf, asked, deed.into())
    }
}

/// Ветка того проекта, который открыт сейчас, каким бы он ни был: присланной вещи смена проекта не мешает.
fn open_now(host: &Host, variant: VariantId) -> Result<Frozen, Refusal> {
    loop {
        match host.frozen(host.project_turn(), variant) {
            // Сменили между двумя вопросами: спрашивают о новом.
            Err(refusal) if refusal.reason.as_deref() == Some(reasons::PROJECT_REPLACED) => {}
            frozen => return frozen,
        }
    }
}

/// Сессии ещё нет или уже нет.
fn closing() -> Refusal {
    Refusal::new(RefusalCode::Unavailable).because(reasons::SESSION_CLOSING)
}

/// Настоящий путь. Право на него проверило ядро, и другого оно не раскрывало.
fn real(asked: &Asked, sent: &str) -> Result<std::path::PathBuf, Refusal> {
    let real = asked.real(sent).map(|real| real.as_path().to_owned());
    real.ok_or_else(|| input::malformed("path"))
}

impl Readings for ShelvesPort {
    fn list(&self) -> Vec<Capability> {
        let reading = |id: &str, summary: &str, input: Value, refusals: &[&str]| Capability {
            kind: CapabilityKind::Query,
            ..capability(id, summary, input, Right::ReadContent, refusals)
        };
        vec![
            reading(
                LIST,
                "Личные полки человека, общие для всех его проектов. Без имени полки — какие они и что умеют, с именем — что на ней лежит, страницами.",
                schema_of::<ListInput>(),
                &[],
            ),
            reading(
                GET,
                "Одна вещь целиком: на том же языке, каким правят проект, и с версией, которую ждут действия.",
                schema_of::<GetInput>(),
                &[
                    reasons::SHELF_ITEM_UNKNOWN,
                    reasons::SHELF_FILE_DAMAGED,
                    reasons::SHELF_NOT_READ,
                    reasons::SHELF_WRONG_FILE,
                ],
            ),
        ]
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        match asked.query {
            LIST => self.list(asked),
            GET => self.get(asked),
            _ => Err(Refusal::new(RefusalCode::UnknownOperation)),
        }
    }
}

impl Actions for ShelvesPort {
    fn list(&self) -> Vec<Capability> {
        const USUAL: [&str; 7] = [
            reasons::SHELF_CANNOT,
            reasons::SHELF_NOWHERE,
            reasons::SHELF_FILE_DAMAGED,
            reasons::SHELF_NOT_READ,
            reasons::SHELF_NOT_WRITTEN,
            reasons::SHELF_MOVED_ON,
            reasons::SESSION_CLOSING,
        ];
        let action = |id: &str, summary: &str, input: Value, more: &[&str]| {
            let refusals = [&USUAL[..], more].concat();
            capability(id, summary, input, Right::ChangeShelves, &refusals)
        };
        vec![
            action(
                PUT,
                "Кладёт вещь на полку: присланную в content или взятую из монтажа, из места from. Ответ приходит, когда она уже на диске. На присланный эффект нужно ещё право compile_shaders, на взятое из монтажа — read_project и read_content.",
                schema_of::<PutInput>(),
                &[
                    reasons::SHELF_BAD_NAME,
                    reasons::SHELF_NAME_TAKEN,
                    reasons::SHELF_NOTHING_TO_TAKE,
                    reasons::SHELF_WRONG_FILE,
                    operations::reasons::EFFECT_UNKNOWN,
                    operations::reasons::EFFECT_CODE_BROKEN,
                    operations::reasons::KNOB_UNKNOWN,
                    operations::reasons::KNOB_VALUE_WRONG,
                ],
            ),
            action(
                RENAME,
                "Даёт вещи другое имя. Занятое имя не отнимают.",
                schema_of::<RenameInput>(),
                &[
                    reasons::SHELF_BAD_NAME,
                    reasons::SHELF_ITEM_UNKNOWN,
                    reasons::SHELF_NAME_TAKEN,
                ],
            ),
            action(
                REMOVE,
                "Убирает вещь с полки. Набор, плавность и стиль — насовсем, шаблон уходит в папку Removed рядом с остальными.",
                schema_of::<RemoveInput>(),
                &[reasons::SHELF_ITEM_UNKNOWN],
            ),
            action(
                IMPORT,
                "Кладёт на полку копию файла: шаблон, шрифт, таблицу .cube или папку с эффектом. Нужно ещё право read_files на этот путь, а шаблону и эффекту — compile_shaders: в них бывает код.",
                schema_of::<ImportInput>(),
                &[
                    reasons::SHELF_NAME_TAKEN,
                    reasons::SHELF_BAD_NAME,
                    reasons::SHELF_WRONG_FILE,
                ],
            ),
            action(
                EXPORT,
                "Кладёт копию вещи в папку path. Чужого там не трогает: занятое имя получает номер. Где легло, сказано в ответе. Нужны ещё права read_content и write_files на эту папку.",
                schema_of::<ExportInput>(),
                &[
                    reasons::SHELF_ITEM_UNKNOWN,
                    reasons::SHELF_NOTHING_TO_TAKE,
                    reasons::SHELF_WRONG_FILE,
                ],
            ),
        ]
    }

    fn variant_of(&self, action: &str, input: &Value) -> Option<VariantId> {
        match action {
            PUT => read::<PutInput>(input).ok().map(|input| input.variant),
            EXPORT => read::<ExportInput>(input).ok().map(|input| input.variant),
            _ => None,
        }
    }

    /// Личная полка у всех веток одна: присланное на неё и взятое с неё ни к одной не относится.
    fn is_beside_variants(&self, action: &str, input: &Value) -> bool {
        matches!(action, PUT | EXPORT) && input["from"].is_null()
    }

    /// Взятое из монтажа берут из того монтажа, который клиент видел: после смены проекта под тем же номером стоит чужое.
    fn is_about_project(&self, action: &str, input: &Value) -> bool {
        matches!(action, PUT | EXPORT) && !input["from"].is_null()
    }

    fn access(&self, action: &str, input: &Value) -> Result<Vec<Access>, Refusal> {
        let mut needed = Vec::new();
        let at = |right, path: String| Access {
            right,
            path: Some(path),
        };
        // Код, который принёс клиент, программа соберёт и запустит на видеокарте. Взятый из монтажа здесь уже работает.
        let brings_code = match action {
            PUT => {
                let input: PutInput = read(input)?;
                if input.from.is_some() {
                    needed.extend([Right::ReadProject.into(), Right::ReadContent.into()]);
                }
                input.shelf == ShelfName::Effects && input.from.is_none()
            }
            IMPORT => {
                let input: ImportInput = read(input)?;
                needed.push(at(Right::ReadFiles, input.path));
                // Шаблон везёт свои эффекты с собой, поэтому и право на него то же, что у `template.accept`.
                matches!(input.shelf, ShelfName::Effects | ShelfName::Templates)
            }
            EXPORT => {
                let input: ExportInput = read(input)?;
                needed.push(at(Right::WriteFiles, input.path));
                // Отданное наружу клиент прочтёт, поэтому и право ему нужно такое же, как на чтение.
                needed.push(Right::ReadContent.into());
                false
            }
            _ => false,
        };
        if brings_code {
            needed.push(Right::CompileShaders.into());
        }
        Ok(needed)
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        match action {
            PUT => self.put(asked, read(input)?),
            RENAME => {
                let input: RenameInput = read(input)?;
                let deed = Deed::Rename {
                    shelf: input.shelf,
                    item: ShelfItem {
                        effect: input.effect,
                        name: input.name,
                    },
                    to: input.to,
                    if_taken: crate::personal_file::IfTaken::Refuse,
                };
                let expected = input.expected;
                self.carry_out(input.shelf, asked, Order { deed, expected })
            }
            REMOVE => {
                let input: RemoveInput = read(input)?;
                let item = ShelfItem {
                    effect: input.effect,
                    name: input.name,
                };
                let shelf = input.shelf;
                let deed = Deed::Remove { shelf, item };
                let expected = input.expected;
                self.carry_out(shelf, asked, Order { deed, expected })
            }
            IMPORT => {
                let input: ImportInput = read(input)?;
                let from = real(asked, &input.path)?;
                let deed = Deed::Import {
                    shelf: input.shelf,
                    from,
                    if_taken: input.if_exists.into(),
                };
                let expected = input.expected;
                self.carry_out(input.shelf, asked, Order { deed, expected })
            }
            EXPORT => self.export(asked, read(input)?),
            _ => Err(Refusal::new(RefusalCode::UnknownOperation).because(reasons::ACTION_UNKNOWN)),
        }
    }
}

/// Отказ хозяина словами языка. Путей в нём нет: где лежат полки человека, чужой программе знать незачем.
fn refusal(shelf: ShelfName, why: NotDone) -> Refusal {
    let told = |code, reason: &str| Refusal::new(code).because(reason);
    let of = |refusal: Refusal, item: &ShelfItem| refusal.with("name", item.name.clone());
    match why {
        NotDone::BadName => told(RefusalCode::Malformed, reasons::SHELF_BAD_NAME).in_field("name"),
        NotDone::NotThere(item) => of(
            told(RefusalCode::NotFound, reasons::SHELF_ITEM_UNKNOWN).in_field("name"),
            &item,
        ),
        NotDone::Taken(item) => {
            let refusal = told(RefusalCode::Conflict, reasons::SHELF_NAME_TAKEN);
            of(refusal.with("replaces", replaces(shelf)), &item)
        }
        NotDone::MovedOn { version, item } => {
            let refusal = told(RefusalCode::Conflict, reasons::SHELF_MOVED_ON);
            of(refusal.in_field("expected").with("version", version), &item)
        }
        NotDone::Cannot => {
            let refusal = told(RefusalCode::NotAllowedHere, reasons::SHELF_CANNOT);
            refusal
                .in_field("shelf")
                .with("can", json!(abilities(shelf)))
        }
        NotDone::NothingToTake => {
            told(RefusalCode::NotFound, reasons::SHELF_NOTHING_TO_TAKE).in_field("from")
        }
        // Слова разбора повторили бы кусок файла: ему место в окне человека.
        NotDone::Damaged { .. } => told(RefusalCode::Unavailable, reasons::SHELF_FILE_DAMAGED),
        NotDone::NotRead { why, .. } => {
            told(RefusalCode::Failed, reasons::SHELF_NOT_READ).with("why", why)
        }
        NotDone::NotWritten { why, .. } | NotDone::NotPacked(why) => {
            told(RefusalCode::Failed, reasons::SHELF_NOT_WRITTEN).with("why", why)
        }
        NotDone::Nowhere => told(RefusalCode::Unavailable, reasons::SHELF_NOWHERE),
        NotDone::WrongFile { file, why } => {
            let what = NotDone::WrongFile {
                file: file.file_name().map(Path::new).unwrap_or(&file).to_owned(),
                why,
            };
            let refusal = told(RefusalCode::Malformed, reasons::SHELF_WRONG_FILE);
            refusal.with("why", super::words::not_done(&what))
        }
        NotDone::Ending => closing(),
        NotDone::Broken => told(RefusalCode::Failed, reasons::CRASHED),
    }
}

/// Права, которых сверх права на полку может потребовать вход этого действия: их спрашивает [`ShelvesPort::access`].
fn rights_of_input(id: &str) -> Vec<Right> {
    match id {
        PUT => vec![
            Right::ReadProject,
            Right::ReadContent,
            Right::CompileShaders,
        ],
        IMPORT => vec![Right::ReadFiles, Right::CompileShaders],
        EXPORT => vec![Right::WriteFiles, Right::ReadContent],
        _ => Vec::new(),
    }
}

fn capability(
    id: &str,
    summary: &str,
    input: Value,
    right: Right,
    refusals: &[&str],
) -> Capability {
    Capability {
        id: id.to_owned(),
        kind: CapabilityKind::Action,
        summary: summary.to_owned(),
        input,
        output: told::output_of(id),
        rights: vec![right],
        rights_by_input: rights_of_input(id),
        // Полка одна на все ветки, а взять вещь можно и из монтажа одной.
        acts_on: match id {
            PUT | EXPORT => ActsOn::OneVariant,
            _ => ActsOn::Whole,
        },
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: refusals.iter().map(|name| (*name).to_owned()).collect(),
    }
}

#[cfg(test)]
mod tests;
