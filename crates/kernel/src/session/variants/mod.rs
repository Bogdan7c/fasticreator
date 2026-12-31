//! Ветки проекта: завести, назвать, убрать, показать, сравнить, принять работу и отменить чужую.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`making`] | Список веток и всё, что меняет его самого |
//! | [`comparing`] | Чем ветки разошлись |
//! | [`accepting`] | Работа из одной ветки входит в другую |
//! | [`past`] | История ветки и отмена чужой работы |
//!
//! Правит ветку общий путь ([`super::package`]): её номер стоит в месте правки. Здесь то, чего командами не сделать.
//!
//! Действия и чтения эти принадлежат самой сессии, поэтому и описаны здесь, а не у программы. Окно зовёт их своими типами,
//! чужой клиент — по имени, а делает и то и другое одна функция.
mod accepting;
mod comparing;
mod making;
mod past;

use super::{
    Session,
    package::{Case, Halt, Since},
    state::Inside,
};
use crate::{
    clients::Link,
    events::{Cause, News},
    operations::{BasedOn, Kept, Reply},
    reasons,
    rights::{Deed, Permit},
    time::Now,
};
use protocol::{
    AcceptWork, AcceptedWork, Action, ActsOn, Capability, CapabilityKind, CompareVariants,
    Comparison, Difference, DocumentState, EventBody, HistoryEffect, MakeVariant, NoInput,
    OneVariant, PageOf, PastEdit, Read, Refusal, RefusalCode, RemoveVariant, RenameVariant,
    RevertWork, RevertedWork, Right, Value, Variant, VariantChange, VariantId, input_schema,
    output_schema,
};
use serde::{Serialize, de::DeserializeOwned};
use std::{convert::Infallible, sync::Arc};

pub(super) const MAKE: &str = "variant.make";
const RENAME: &str = "variant.rename";
const REMOVE: &str = "variant.remove";
const CHOOSE: &str = "variant.choose";
pub(super) const ACCEPT: &str = "variant.accept";
const REVERT: &str = "history.revert";

const LIST: &str = "variant.list";
const COMPARE: &str = "variant.compare";
const PAST: &str = "history.list";

pub(super) fn is_own_action(name: &str) -> bool {
    [MAKE, RENAME, REMOVE, CHOOSE, ACCEPT, REVERT].contains(&name)
}

pub(super) fn is_own_query(name: &str) -> bool {
    [LIST, COMPARE, PAST].contains(&name)
}

/// Дело сессии. Почему оно не вышло, к этому мигу уже рассказано: подробности спора знает тот, кто его готовил.
type Halted = Halt<Infallible>;

/// Всё, что сессия умеет делать с ветками, — для списка возможностей.
pub(super) fn capabilities() -> Vec<Capability> {
    let action =
        |id: &str, summary: &str, schemas: [Value; 2], rights: &[Right], refusals: &[&str]| {
            let [input, output] = schemas;
            Capability {
                id: id.to_owned(),
                kind: CapabilityKind::Action,
                summary: summary.to_owned(),
                input,
                output,
                rights: rights.to_vec(),
                rights_by_input: Vec::new(),
                acts_on: ActsOn::OneVariant,
                history: HistoryEffect::None,
                can_cancel: false,
                refusals: refusals.iter().map(|name| (*name).to_owned()).collect(),
            }
        };
    let nothing = || output_schema::<()>();
    let into_history = |own: Capability| Capability {
        history: HistoryEffect::OneStep,
        ..own
    };
    let query = |own: Capability| Capability {
        kind: CapabilityKind::Query,
        ..own
    };
    let common = [reasons::VARIANT_NOT_FOUND];
    vec![
        action(
            MAKE,
            "Заводит ветку от названной версии другой ветки. Исходные файлы не копируются. Для правки своей ветки нужно право edit_own_variant.",
            [input_schema::<MakeVariant>(), output_schema::<Variant>()],
            &[Right::EditOwnVariant, Right::ReadProject],
            &[
                reasons::VARIANT_NOT_FOUND,
                reasons::VARIANT_NAME,
                reasons::TOO_MANY_VARIANTS,
                reasons::VARIANT_NUMBERS_ENDED,
                reasons::REVISION_FORGOTTEN,
                reasons::REVISION_UNKNOWN,
            ],
        ),
        action(
            RENAME,
            "Называет ветку иначе. Называют версию ветки, которую видели: at.",
            [input_schema::<RenameVariant>(), nothing()],
            &[Right::EditOwnVariant],
            &[
                reasons::VARIANT_NOT_FOUND,
                reasons::VARIANT_NAME,
                reasons::VARIANT_IS_MAIN,
                reasons::VARIANT_UNSEEN,
                reasons::VARIANT_CHANGED_SINCE,
                reasons::REVISION_UNKNOWN,
            ],
        ),
        action(
            REMOVE,
            "Убирает ветку вместе со всем, что в ней не приняли. Жесты, аренды и работы на ней кончаются. Чужую убирает только владелец. Называют версию ветки, которую видели: at. Убирают потому, что нужное уже принято, — и версию той, из которой выросла: into_at.",
            [input_schema::<RemoveVariant>(), nothing()],
            &[Right::EditOwnVariant],
            &[
                reasons::VARIANT_NOT_FOUND,
                reasons::VARIANT_IS_MAIN,
                reasons::VARIANT_HAS_CHILDREN,
                reasons::VARIANT_IN_HAND,
                reasons::VARIANT_NOT_YOURS,
                reasons::VARIANT_UNSEEN,
                reasons::VARIANT_CHANGED_SINCE,
                reasons::REVISION_UNKNOWN,
            ],
        ),
        action(
            CHOOSE,
            "Какую ветку показывать этому клиенту. Документ от этого не меняется.",
            [input_schema::<OneVariant>(), nothing()],
            &[Right::ReadProject],
            &common,
        ),
        into_history(action(
            ACCEPT,
            "Принимает работу из ветки в ту, откуда она выросла, или свежее оттуда в неё: всю или выбранную часть. В истории это одна запись. Чужое поверх не затирается: о том, что поменяли обе, приходит спор.",
            [
                input_schema::<AcceptWork>(),
                output_schema::<AcceptedWork>(),
            ],
            &[Right::Merge, Right::ReadProject],
            &[
                reasons::VARIANT_NOT_FOUND,
                reasons::VARIANT_SAME,
                reasons::VARIANT_NOT_RELATED,
                reasons::VARIANT_WORK_MOVED_ON,
                reasons::VARIANT_UNSEEN,
                reasons::VARIANT_NOT_YOUR_DISPUTE,
                reasons::VARIANT_NOTHING_TO_ACCEPT,
                reasons::VARIANT_PICK_NOT_CHANGED,
                reasons::VARIANT_CANNOT_PART,
                reasons::REVISION_FORGOTTEN,
                reasons::REVISION_UNKNOWN,
                reasons::DOCUMENT_MOVES_ON,
            ],
        )),
        into_history(action(
            REVERT,
            "Отменяет правку, даже если после неё были другие: одну или вместе со всеми следующими того же автора. Чужую отменяет только владелец. Держится за неё что-то более позднее — приходит спор.",
            [
                input_schema::<RevertWork>(),
                output_schema::<RevertedWork>(),
            ],
            &[Right::EditOwnVariant],
            &[
                reasons::VARIANT_NOT_FOUND,
                reasons::HISTORY_NO_SUCH_EDIT,
                reasons::HISTORY_NOT_YOURS,
                reasons::DOCUMENT_MOVES_ON,
            ],
        )),
        query(action(
            LIST,
            "Ветки проекта, которые клиенту видно, главная первой.",
            [input_schema::<NoInput>(), output_schema::<Vec<Variant>>()],
            &[Right::ReadProject],
            &common,
        )),
        query(action(
            COMPARE,
            "Чем ветка из места чтения отличается от той, откуда выросла: по объектам и свойствам, со значениями с обеих сторон и до расхождения. Споры первыми.",
            [
                input_schema::<CompareVariants>(),
                output_schema::<Vec<Difference>>(),
            ],
            &[Right::ReadProject],
            &[
                reasons::VARIANT_NOT_FOUND,
                reasons::VARIANT_SAME,
                reasons::REVISION_FORGOTTEN,
                reasons::REVISION_UNKNOWN,
                reasons::PAGE_MOVED,
            ],
        )),
        query(action(
            PAST,
            "Правки ветки, которые помнит история, от новых к старым.",
            [input_schema::<NoInput>(), output_schema::<Vec<PastEdit>>()],
            &[Right::ReadProject],
            &common,
        )),
    ]
}

/// Названа ли версия ветки, которую видели. Разбор отказал бы и сам, но не сказал бы, зачем она нужна.
fn seen_is_named(input: &Value) -> Result<(), Refusal> {
    if input.get("at").is_some_and(|at| !at.is_null()) {
        return Ok(());
    }
    Err(Refusal::new(RefusalCode::Malformed)
        .because(reasons::VARIANT_UNSEEN)
        .in_field("at"))
}

/// Разбирает вход. Что в нём не так, говорят словами разбора.
fn parsed<T: DeserializeOwned>(input: &Value) -> Result<T, Refusal> {
    // Просьбе без условий входа не присылают.
    let input = if input.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        input.clone()
    };
    serde_json::from_value(input).map_err(|broken| {
        Refusal::new(RefusalCode::Malformed)
            .in_field("input")
            .with("why", broken.to_string())
    })
}

/// Ответ в текст переводится всегда: в нём только имена и числа.
fn printed(answer: &impl Serialize) -> Value {
    serde_json::to_value(answer).unwrap_or_default()
}

impl Inside {
    /// Общее начало дела чужого или своего: не повтор ли это, живо ли подключение и можно ли сейчас что-то менять.
    fn begin_deed<F>(&mut self, case: &Case, now: Now) -> Result<(), Halt<F>> {
        self.recall(case, now)?;
        self.check_here(case.link)?;
        if let Some(Since::Seen(BasedOn::Event(seen))) = case.key.map(|key| key.based_on) {
            self.check_event(seen)?;
        }
        self.check_taken(case.link)?;
        Ok(())
    }

    /// Дело сделано: новость уходит всем, а ответ — в память, под тем же замком.
    fn end_deed(
        &mut self,
        case: &Case,
        permits: &[Permit],
        answer: &impl Serialize,
        body: EventBody,
        now: Now,
    ) {
        self.hub.publish(News::new(case.cause(), body), now);
        if let Some(memo) = self.memo_of(case) {
            let needs = permits.iter().flat_map(Permit::needs).collect();
            // Ответ здесь — одна ветка или ничего: взвесить его ничего не стоит.
            let kept = Kept::done(Arc::new(printed(answer))).on(needs);
            self.hub.remember(case.link, &memo, kept, now);
        }
    }

    /// О ветке рассказывают номером: имя её видно не всем.
    pub(super) fn tell_variant(
        &mut self,
        cause: Cause,
        variant: VariantId,
        change: VariantChange,
        now: Now,
    ) {
        let body = EventBody::VariantsChanged { variant, change };
        self.hub.publish(News::new(cause, body), now);
    }
}

impl Session {
    /// Действие чужого клиента.
    pub(super) fn act_on_variants(
        &self,
        case: &Case,
        action: &Action,
    ) -> Result<Arc<Value>, Halted> {
        // Повтор раньше всего остального, даже раньше разбора: ответ на сделанное — прежний ответ.
        self.within(|inside, now| inside.recall(case, now))?;
        let input = &action.input;
        let answer = match action.action.as_str() {
            MAKE => printed(&self.make(case, &parsed(input)?)?),
            RENAME => {
                seen_is_named(input)?;
                printed(&self.rename(case, &parsed(input)?)?)
            }
            REMOVE => {
                seen_is_named(input)?;
                printed(&self.remove(case, &parsed(input)?)?)
            }
            CHOOSE => printed(&self.choose(case, parsed::<OneVariant>(input)?.variant)?),
            ACCEPT => {
                seen_is_named(input)?;
                printed(&self.accept(case, &parsed(input)?)?)
            }
            REVERT => printed(&self.revert(case, parsed(input)?)?),
            _ => {
                let unknown = Refusal::new(RefusalCode::UnknownOperation);
                return Err(unknown.because(reasons::ACTION_UNKNOWN).into());
            }
        };
        Ok(Arc::new(answer))
    }

    /// Чтение чужого клиента.
    pub(super) fn answer_own(&self, link: Link, read: &Read) -> Result<PageOf, Refusal> {
        if read.state != DocumentState::Confirmed {
            // Проба под рукой и файл — это о самом документе. Молча ответить о другом нельзя.
            return Err(Refusal::new(RefusalCode::Malformed)
                .because(reasons::REVISION_NOT_HERE)
                .in_field("state"));
        }
        match read.query.as_str() {
            LIST => {
                parsed::<NoInput>(&read.input)?;
                self.list_page(link, read)
            }
            COMPARE => self.compare_page(link, read, &parsed(&read.input)?),
            _ => {
                parsed::<NoInput>(&read.input)?;
                self.past_page(link, read)
            }
        }
    }

    /// Дело своего кода: ключа повтора у него нет, а об отказе рассказывают так же.
    fn deed<T>(
        &self,
        link: Link,
        work: impl FnOnce(&Case) -> Result<T, Halted>,
    ) -> Result<T, Refusal> {
        let case = Case::unnamed(link, self.name_an_operation()?, Deed::new("variants", &()));
        let done = self.conclude(&case, work(&case), |never| match never {});
        done.map_err(|reply| match reply {
            Reply::Refused(refusal) => Arc::unwrap_or_clone(refusal),
            Reply::Receipt(_) | Reply::Done(_) => super::typed::unexpected(),
        })
    }

    /// Ветки, которые клиенту видно, главная первой.
    pub fn variants(&self, link: Link) -> Result<Vec<Variant>, Refusal> {
        self.within(|inside, now| inside.variants_for(link, now))
    }

    pub fn make_variant(&self, link: Link, wanted: &MakeVariant) -> Result<Variant, Refusal> {
        self.deed(link, |case| self.make(case, wanted))
    }

    pub fn rename_variant(&self, link: Link, wanted: &RenameVariant) -> Result<(), Refusal> {
        self.deed(link, |case| self.rename(case, wanted))
    }

    /// Убирает ветку вместе с непринятой работой. Вернуть её нечем: спрашивать об этом человека — дело окна.
    pub fn remove_variant(&self, link: Link, wanted: RemoveVariant) -> Result<(), Refusal> {
        self.deed(link, |case| self.remove(case, &wanted))
    }

    /// С этого мига [`Self::view`], жесты, отмена и правки без названной ветки относятся к этой. Пока открыт свой жест, ветку
    /// не меняют.
    pub fn choose_variant(&self, link: Link, variant: VariantId) -> Result<(), Refusal> {
        self.deed(link, |case| self.choose(case, variant))
    }

    /// Чем `variant` отличается от другой ветки: всё сразу, споры первыми, и какие версии для этого взяли.
    pub fn compare_variants(
        &self,
        link: Link,
        variant: VariantId,
        how: &CompareVariants,
    ) -> Result<Comparison, Refusal> {
        self.compare(link, variant, how)
    }

    pub fn accept_work(&self, link: Link, work: &AcceptWork) -> Result<AcceptedWork, Refusal> {
        self.deed(link, |case| self.accept(case, work))
    }

    /// Правки ветки, которые помнит история, от новых к старым.
    pub fn past_of(&self, link: Link, variant: VariantId) -> Result<Vec<PastEdit>, Refusal> {
        self.past_told(link, variant)
    }

    pub fn revert_work(&self, link: Link, work: RevertWork) -> Result<RevertedWork, Refusal> {
        self.deed(link, |case| self.revert(case, work))
    }
}
