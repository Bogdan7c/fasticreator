//! Вещи проекта, которые берут из файла целиком: рисунки SVG и таблицы.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`importing`] | Ввоз: `drawing.import`, `table.import` |
//! | [`refreshing`] | Вслед за файлом: `drawing.refresh`, `table.refresh` и чтения `drawing.problems`, `table.problems` |
//! | [`followed`] | За какими файлами следят и почему какой-нибудь не читается |
//! | [`drawings`], [`tables`] | Чем виды различаются |
//!
//! Дорога у обоих видов одна, а различия называет [`Page`].
pub mod drawings;
pub mod followed;
pub mod importing;
pub mod refreshing;
pub mod tables;

use crate::{
    editor::{DocumentChange, EditorCommand},
    file_watch::{MOST_BYTES, Unreadable, read_whole},
    model::project::{Place, Project},
    session::works::{
        craft::Edit,
        tools::{Chosen, Tools},
        underway::{Underway, left},
    },
};
use kernel::{WhileInHand, reasons};
use operations::wire::ids::{Numbered, Ref};
use protocol::{Refusal, RefusalCode, Value, VariantId};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::{Map, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

/// Под каким именем в ответе лежит, изменился ли проект.
pub const CHANGED: &str = "changed";

/// Чем вид вещей отличается от другого.
pub(super) trait Page: Send + Sync + 'static {
    /// Номер вещи в документе.
    type Id: Numbered + Copy + Send + Sync;
    /// Прочитанный файл.
    type Content: Send + Sync;
    type RefreshInput: DeserializeOwned + JsonSchema + Into<Refresh<Self::Id>>;

    const IMPORT: Words;
    const REFRESH: Words;
    /// Чтение о том, какие файлы не читаются.
    const PROBLEMS: Words;
    /// Под каким именем вещь лежит в ответах и просьбах: «graphic», «table».
    const THING: &'static str;
    /// Чем отказывают обе службы.
    const REFUSALS: &'static [&'static str];

    fn variant_of(input: &Self::RefreshInput) -> Option<VariantId>;

    /// Годится ли файл, судя по имени. Об этом говорят раньше, чем его читают.
    fn check_name(path: &Path) -> Result<(), Refusal>;
    /// `path` — под каким именем файл запишут в документ.
    fn read(path: &Path, content: &[u8], tools: &Tools) -> Result<Self::Content, Refusal>;
    /// Вещи этого вида, у которых есть файл.
    fn filed(document: &Project) -> Vec<(Self::Id, OwnFile)>;
    /// Новая вещь из этого файла.
    fn new_thing(content: &Self::Content, chosen: &Chosen, document: &Project) -> EditorCommand;
    /// Прежняя вещь теперь из этого файла. `None` — брать её из файлов нельзя.
    fn from_now_on(
        content: &Self::Content,
        id: Self::Id,
        document: &Project,
    ) -> Option<EditorCommand>;
    /// Файл прежний, а содержимое другое. `None` — менять нечего.
    fn renewed(content: &Self::Content, id: Self::Id, document: &Project) -> Option<EditorCommand>;
    /// Номер вещи, которая появилась.
    fn added(change: &DocumentChange) -> Option<Self::Id>;
    /// Что рассказать о прочитанном и о том, чем стала вещь.
    fn told(content: &Self::Content, change: Option<&DocumentChange>) -> Map<String, Value>;

    #[cfg(test)]
    fn trial_of_import() -> crate::session::works::proof::Trial;
    #[cfg(test)]
    fn trial_of_refresh() -> crate::session::works::proof::Trial;
}

/// Файл вещи.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct OwnFile {
    pub path: PathBuf,
    /// Идёт ли вещь за ним.
    pub is_followed: bool,
}

/// Как зовётся служба или чтение и что о них сказать.
pub(super) struct Words {
    pub id: &'static str,
    pub summary: &'static str,
    pub doing: &'static str,
}

/// Просьба перечитать файл вещи или дать ей другой.
pub(super) struct Refresh<Id> {
    pub thing: Ref<Id>,
    pub path: Option<String>,
}

/// Читает файл `real`: куда ведёт путь и пускают ли туда, уже проверено. В документе он останется под именем `named`.
fn taken_from<Kind: Page>(
    (real, named): (&Path, &Path),
    underway: &Underway<'_>,
) -> Result<Kind::Content, Refusal> {
    let steps = underway.steps();
    let content = read_whole(real, || steps.should_stop()).map_err(unreadable)?;
    let read = Kind::read(named, &content, underway.tools())?;
    // Разбор большого файла — тоже время.
    underway.step();
    Ok(read)
}

fn unreadable(why: Unreadable) -> Refusal {
    let failed = |reason| Refusal::new(RefusalCode::Failed).because(reason);
    match why {
        Unreadable::Stopped => left(),
        Unreadable::Missing => {
            Refusal::new(RefusalCode::NotFound).because(reasons::MEDIA_FILE_MISSING)
        }
        Unreadable::NoPermission => failed(reasons::MEDIA_FILE_CLOSED),
        Unreadable::NotAFile => failed(reasons::MEDIA_NOT_A_FILE),
        Unreadable::TooLarge => failed(reasons::MEDIA_FILE_TOO_LARGE).with("most", MOST_BYTES),
        Unreadable::Changed => failed(reasons::MEDIA_FILE_CHANGED),
        Unreadable::Disk(kind) => {
            failed(reasons::MEDIA_FILE_UNREADABLE).with("why", kind.to_string())
        }
    }
}

/// Одна правка из прочитанного. `command` составляют по документу, на который она ляжет; `None` — в нём всё уже так.
fn edit<Kind: Page>(
    content: Arc<Kind::Content>,
    thing: Option<Kind::Id>,
    command: impl Fn(&Project) -> Result<Option<EditorCommand>, Refusal> + Send + 'static,
) -> Edit {
    // Пакет собирают не один раз, и рассказывают о том, что вышло в последний.
    let laid = Arc::new(Mutex::new(None::<DocumentChange>));
    let last = Arc::clone(&laid);
    let told = move |_: &Project| {
        let change = laid.lock().unwrap_or_else(PoisonError::into_inner);
        let thing = thing.or_else(|| change.as_ref().and_then(Kind::added));
        let mut told = Kind::told(&content, change.as_ref());
        told.insert(Kind::THING.to_owned(), json!(thing.map(|own| own.name())));
        told.insert(CHANGED.to_owned(), json!(change.is_some()));
        told
    };
    Edit {
        // Таблицы и графики у проекта одни на все монтажи.
        place: Place::MAIN,
        // Пока клип тянут, документ меняет рука: файл подождёт.
        while_in_hand: WhileInHand::Waits,
        completes: None,
        told: Box::new(told),
        // Прочитанное — то, каким файл был, когда о нём просили. Сменится он потом — за тем, за которым следят, придёт обновление.
        last_look: Box::new(|| Ok(())),
        commands: Box::new(move |batch| {
            let command = command(batch.document()?)?;
            let change = match command {
                Some(command) => Some(batch.take(command)?.clone()),
                None => None,
            };
            *last.lock().unwrap_or_else(PoisonError::into_inner) = change;
            Ok(())
        }),
    }
}
