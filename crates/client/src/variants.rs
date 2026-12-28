//! Рабочие ветки: свой вариант проекта рядом с тем, что правит человек.
//!
//! Обычный порядок такой: завести ветку, править её как всегда — номер ветки стоит в [`Place`] правки, — сравнить с той, откуда
//! она выросла, и принять работу самому, если дано право `merge`, или оставить это человеку.
use crate::{Client, Error};
use protocol::{
    AcceptWork, AcceptedWork, CompareVariants, Difference, MakeVariant, NoInput, OneVariant,
    PastEdit, Place, RenameVariant, RevertWork, RevertedWork, Value, Variant, VariantId,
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

    pub fn rename_variant(&self, variant: VariantId, name: &str) -> Result<(), Error> {
        let name = name.to_owned();
        self.act_on("variant.rename", &RenameVariant { variant, name })
    }

    /// Убирает ветку вместе со всем, чего из неё не приняли. Вернуть её нельзя.
    pub fn remove_variant(&self, variant: VariantId) -> Result<(), Error> {
        self.act_on("variant.remove", &OneVariant { variant })
    }

    /// О какой ветке дальше рассказывает [`situation`](Self::situation). Правок это не касается: они называют ветку сами.
    pub fn choose_variant(&self, variant: VariantId) -> Result<(), Error> {
        self.act_on("variant.choose", &OneVariant { variant })
    }

    /// Чем ветка отличается от той, из которой выросла: по объектам и свойствам, споры первыми.
    pub fn compare_variants(
        &self,
        variant: VariantId,
        how: &CompareVariants,
    ) -> Result<Vec<Difference>, Error> {
        self.whole_list("variant.compare", how, variant)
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
    fn act_on<T: DeserializeOwned>(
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
        let mut whole = Vec::new();
        for page in self.pages(query, printed(input)?, Place::root(variant)) {
            let items: Vec<T> =
                serde_json::from_value(page?.items).map_err(|_| Error::Unexpected)?;
            whole.extend(items);
        }
        Ok(whole)
    }
}

/// Входы состоят из имён и чисел: не записаться они не могут, а падать у чужой программы библиотека не вправе.
fn printed(input: &impl Serialize) -> Result<Value, Error> {
    serde_json::to_value(input).map_err(|_| Error::Unexpected)
}
