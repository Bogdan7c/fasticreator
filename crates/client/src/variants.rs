//! Рабочие ветки: свой вариант проекта рядом с тем, что правит человек.
//!
//! Обычный порядок такой: завести ветку, править её как всегда — номер ветки стоит в [`Place`] правки, — сравнить с той, откуда
//! она выросла, и принять работу самому, если дано право `merge`, или оставить это человеку.
use crate::{Client, Error, reading::read_whole};
use protocol::{
    AcceptWork, AcceptedWork, CompareVariants, Comparison, Difference, MakeVariant, NoInput,
    OneVariant, PastEdit, Place, RemoveVariant, RenameVariant, RevertWork, RevertedWork, Revision,
    Value, Variant, VariantId, VariantVersion,
};
use serde::{Serialize, de::DeserializeOwned};

impl Client {
    /// Ветки, которые вам видно, главная первой.
    pub fn variants(&self) -> Result<Vec<Variant>, Error> {
        self.whole_list("variant.list", &NoInput {}, VariantId::MAIN)
    }

    /// Заводит ветку от названной версии. Править её можно по праву `edit_own_variant`.
    pub fn make_variant(&self, wanted: &MakeVariant) -> Result<Variant, Error> {
        self.act_on("variant.make", wanted)
    }

    /// Называет ветку иначе. `at` — версия, в которой ветку видели ([`Variant::revision`]): номера веток в каждом проекте
    /// начинаются заново. Появилось в ней с тех пор новое — имя остаётся прежним.
    pub fn rename_variant(
        &self,
        variant: VariantId,
        name: &str,
        at: Revision,
    ) -> Result<(), Error> {
        let name = name.to_owned();
        self.act_on("variant.rename", &RenameVariant { variant, name, at })
    }

    /// Убирает ветку вместе со всем, чего из неё не приняли. Вернуть её нельзя. `at` — версия, в которой ветку видели
    /// ([`Variant::revision`] из [`variants`](Self::variants)): появилось в ней с тех пор новое — она останется.
    pub fn remove_variant(&self, variant: VariantId, at: Revision) -> Result<(), Error> {
        let into_at = None;
        self.act_on(
            "variant.remove",
            &RemoveVariant {
                variant,
                at,
                into_at,
            },
        )
    }

    /// Убирает ветку, потому что нужное из неё уже принято в ту, из которой она выросла. `into_at` — версия той, в которой это
    /// видели: принятое с тех пор отменили или она ушла дальше — ветка остаётся.
    pub fn remove_taken_variant(
        &self,
        variant: VariantId,
        at: Revision,
        into_at: Revision,
    ) -> Result<(), Error> {
        let wanted = RemoveVariant {
            variant,
            at,
            into_at: Some(into_at),
        };
        self.act_on("variant.remove", &wanted)
    }

    /// О какой ветке дальше рассказывает [`situation`](Self::situation). Правок это не касается: они называют ветку сами.
    pub fn choose_variant(&self, variant: VariantId) -> Result<(), Error> {
        self.act_on("variant.choose", &OneVariant { variant })
    }

    /// Чем ветка отличается от той, из которой выросла: по объектам и свойствам, споры первыми, — и какие версии обеих сравнили.
    ///
    /// Страниц бывает много, а ветки тем временем правят, поэтому каждая следующая — о тех же версиях, что и первая. А приняли
    /// часть работы, и начало ветки сдвинулось — сравнение читают заново.
    pub fn compare_variants(
        &self,
        variant: VariantId,
        how: &CompareVariants,
    ) -> Result<Comparison, Error> {
        let how = printed(how)?;
        read_whole(|| {
            let mut comparison: Option<Comparison> = None;
            for page in self.pages("variant.compare", how.clone(), Place::root(variant)) {
                let page = page?;
                let found: Vec<Difference> =
                    serde_json::from_value(page.items).map_err(|_| Error::Unexpected)?;
                let ours = page.against.ok_or(Error::Unexpected)?;
                let revision = page.revision;
                let whole = comparison.get_or_insert_with(|| Comparison {
                    theirs: VariantVersion { variant, revision },
                    ours,
                    differences: Vec::new(),
                });
                whole.differences.extend(found);
            }
            comparison.ok_or(Error::Unexpected)
        })
    }

    /// Принимает работу из ветки: всю или выбранную часть. Чужого поверх не затирает: спор приходит отказом, и в
    /// [`Refusal::conflicts`](protocol::Refusal::conflicts) сказано, о чём он. Связь оборвалась посреди дела — просьба уйдёт ещё
    /// раз с тем же ключом, и примут работу однажды.
    pub fn accept_work(&self, work: &AcceptWork) -> Result<AcceptedWork, Error> {
        self.act_on("variant.accept", work)
    }

    /// Правки ветки, которые помнит история, от новых к старым.
    pub fn past_of(&self, variant: VariantId) -> Result<Vec<PastEdit>, Error> {
        self.whole_list("history.list", &NoInput {}, variant)
    }

    /// Отменяет свою правку, даже если после неё были другие. Чужую отменяет только владелец.
    pub fn revert_work(&self, work: &RevertWork) -> Result<RevertedWork, Error> {
        self.act_on("history.revert", work)
    }

    /// Просьба своим типом и ответ своим. Ключ повтора у неё один на все пересылки после обрыва.
    pub(crate) fn act_on<T: DeserializeOwned>(
        &self,
        action: &str,
        input: &impl Serialize,
    ) -> Result<T, Error> {
        let output = self.act(action, printed(input)?)?;
        serde_json::from_value(output).map_err(|_| Error::Unexpected)
    }

    /// Все страницы чтения одним списком.
    fn whole_list<T: DeserializeOwned>(
        &self,
        query: &str,
        input: &impl Serialize,
        variant: VariantId,
    ) -> Result<Vec<T>, Error> {
        let input = printed(input)?;
        read_whole(|| {
            let mut whole = Vec::new();
            for page in self.pages(query, input.clone(), Place::root(variant)) {
                let items: Vec<T> =
                    serde_json::from_value(page?.items).map_err(|_| Error::Unexpected)?;
                whole.extend(items);
            }
            Ok(whole)
        })
    }
}

/// Входы состоят из имён и чисел: не записаться они не могут, а падать у чужой программы библиотека не вправе.
fn printed(input: &impl Serialize) -> Result<Value, Error> {
    serde_json::to_value(input).map_err(|_| Error::Unexpected)
}
