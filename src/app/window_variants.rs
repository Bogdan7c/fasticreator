//! Ветки глазами окна: какие есть, какую показать, чем они отличаются, что из них принять и чью работу отменить.
//!
//! Рисовать здесь нечего: это то, чем пользуется панель. Просьбы и ответы — те же типы языка ядра, какими говорят чужие
//! программы, поэтому окно и помощник видят одно и то же и получают одинаковые отказы. Слова к отказу дают `notices`:
//! `not_taken_text` — к принятию, `not_reverted_text` — к отмене чужой работы, `core_refusal_text` — ко всему остальному.
use super::WindowController;
use protocol::{
    AcceptWork, AcceptedWork, CompareVariants, Comparison, MakeVariant, PastEdit, Refusal,
    RemoveVariant, RenameVariant, RevertWork, RevertedWork, Variant, VariantId,
};

/// Почему окно осталось в прежней ветке.
#[derive(Debug, Clone, PartialEq)]
pub enum NotShown {
    /// Сначала надо закончить перетаскивание.
    GestureOpen,
    Refused(Box<Refusal>),
}

impl From<Refusal> for NotShown {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(Box::new(refusal))
    }
}

impl WindowController {
    /// Какую ветку окно показывает и правит.
    pub const fn variant(&self) -> VariantId {
        self.sight.variant
    }

    pub fn has_variant(&self, variant: VariantId) -> bool {
        self.variants.iter().any(|known| known.id == variant)
    }

    /// Берёт у ядра свежий список веток. Отказать владельцу оно может, только если упало само: окно остаётся с прежним.
    pub(super) fn look_at_variants(&mut self) {
        match self.session.variants(self.link) {
            Ok(variants) => self.variants = variants,
            Err(refusal) => eprintln!("Ядро не показало ветки: {:?}", refusal.reason),
        }
    }
}

/// Записывает просьбу о ветке вместе с ответом ядра.
#[cfg(test)]
fn note_of<Answer>(variant: VariantId, name: &str, answer: &Result<Answer, Refusal>) {
    use crate::{
        app::reached::{End, note_about},
        ui::variants::address_of,
    };
    note_about(name, [address_of(variant)], End::of(answer));
}

/// Просьбы панели.
impl WindowController {
    /// Все ветки проекта, главная первой. Своего похода к ядру не стоит: список обновляют новости.
    pub fn variants(&self) -> &[Variant] {
        &self.variants
    }

    /// Показывает другую ветку. Документ, история и сохранность у каждой свои, а место окно находит ближайшее к нынешнему.
    /// Пока рука ведёт вещь, ветку не меняют.
    pub fn show_variant(&mut self, variant: VariantId) -> Result<(), NotShown> {
        if variant == self.variant() {
            return Ok(());
        }
        if self.gesture_active() {
            return Err(NotShown::GestureOpen);
        }
        self.finish_typing();
        let chosen = self.session.choose_variant(self.link, variant);
        #[cfg(test)]
        note_of(variant, "variant.choose", &chosen);
        chosen?;
        self.look_at_variants();
        self.follow();
        Ok(())
    }

    /// Заводит ветку от того, что сейчас показано, и отдаёт её номер. Показать её — отдельная просьба.
    pub fn make_variant(&mut self, name: &str) -> Result<VariantId, Refusal> {
        let wanted = MakeVariant {
            name: name.to_owned(),
            parent: self.variant(),
            at: Some(self.sight.version()),
        };
        self.make_variant_from(&wanted)
    }

    /// То же от названной версии названной ветки: например, от записи истории ([`PastEdit::revision`]).
    pub fn make_variant_from(&mut self, wanted: &MakeVariant) -> Result<VariantId, Refusal> {
        let made = self.session.make_variant(self.link, wanted);
        #[cfg(test)]
        crate::app::reached::note_about("variant.make", [], crate::app::reached::End::of(&made));
        self.look_at_variants();
        made.map(|made| made.id)
    }

    pub fn rename_variant(&mut self, wanted: RenameVariant) -> Result<(), Refusal> {
        let done = self.session.rename_variant(self.link, &wanted);
        #[cfg(test)]
        note_of(wanted.variant, "variant.rename", &done);
        self.look_at_variants();
        done
    }

    /// Версия, в которой окно сейчас знает ветку. Незнакомой ветки нет ни в какой версии, и ядро откажет.
    #[cfg(test)]
    fn seen_revision(&self, variant: VariantId) -> protocol::Revision {
        let found = self.variants.iter().find(|own| own.id == variant);
        found.map_or(protocol::Revision(0), |own| own.revision)
    }

    /// Просьба назвать ветку, какой её сейчас знает окно, по-новому.
    #[cfg(test)]
    pub fn renaming_of(&self, variant: VariantId, name: &str) -> RenameVariant {
        RenameVariant {
            variant,
            name: name.to_owned(),
            at: self.seen_revision(variant),
        }
    }

    /// Просьба убрать ветку такой, какой её сейчас знает окно.
    #[cfg(test)]
    pub fn removal_of(&self, variant: VariantId) -> RemoveVariant {
        let at = self.seen_revision(variant);
        RemoveVariant {
            variant,
            at,
            into_at: None,
        }
    }

    /// Убирает ветку вместе с тем, чего из неё не приняли. Вернуть её нечем, поэтому спрашивают об этом раньше. Показывали
    /// её — окно оказывается в той, из которой она выросла.
    pub fn remove_variant(&mut self, wanted: RemoveVariant) -> Result<(), Refusal> {
        #[cfg(test)]
        let variant = wanted.variant;
        let done = self.session.remove_variant(self.link, wanted);
        #[cfg(test)]
        note_of(variant, "variant.remove", &done);
        self.look_at_variants();
        self.follow();
        done
    }

    /// Чем `variant` отличается от той, из которой выросла: споры первыми. Считается в вызвавшем потоке: у проекта в тысячи
    /// клипов это десятки миллисекунд, поэтому каждый кадр спрашивать об этом незачем.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "панель сравнивает в своём потоке: `variant_comparer`"
        )
    )]
    pub fn compare_variants(
        &self,
        variant: VariantId,
        how: &CompareVariants,
    ) -> Result<Comparison, Refusal> {
        self.session.compare_variants(self.link, variant, how)
    }

    /// Принимает работу. С `mode: DryRun` только рассказывает, что вошло бы и что потянулось бы следом.
    pub fn accept_work(&mut self, work: &AcceptWork) -> Result<AcceptedWork, Refusal> {
        let done = self.session.accept_work(self.link, work);
        #[cfg(test)]
        note_of(work.from, "variant.accept", &done);
        self.look_at_variants();
        self.follow();
        done
    }

    /// Правки показанной ветки, от новых к старым: кто сделал и стоит ли ещё.
    pub fn past(&self) -> Result<Vec<PastEdit>, Refusal> {
        self.session.past_of(self.link, self.variant())
    }

    /// Отменяет правку, чья бы она ни была: одну или вместе со всеми следующими того же автора.
    pub fn revert_work(&mut self, work: RevertWork) -> Result<RevertedWork, Refusal> {
        let done = self.session.revert_work(self.link, work);
        #[cfg(test)]
        note_of(self.variant(), "history.revert", &done);
        self.look_at_variants();
        self.follow();
        done
    }
}
