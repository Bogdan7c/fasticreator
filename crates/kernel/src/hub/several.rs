//! Несколько прав сразу: пакету команд нужны и правка, и файл с диска, и чужой шейдер.
use super::Hub;
use crate::{
    clients::Link,
    rights::{Because, Need, Permit, Verdict},
    time::Now,
};
use protocol::{Decision, Refusal, Right, VariantId};

impl Hub {
    /// Разрешает всё или ничего. Ответ владельца «один раз» тратится, только когда не хватает уже ничего: иначе его съедала
    /// бы просьба, которой тут же отказали в другом.
    pub fn authorize_all(
        &mut self,
        link: Link,
        needs: &[Need],
        now: Now,
    ) -> Result<Vec<Permit>, Refusal> {
        self.foresee_all(link, needs, now)?;
        needs
            .iter()
            .map(|need| self.authorize(link, need, now))
            .collect()
    }

    /// Каких прав у клиента нет ни на одно место. Зовут раньше, чем идти на диск или спрашивать документ: иначе по самому виду
    /// отказа клиент узнал бы, что там лежит. Ничего не тратит и владельца не спрашивает.
    pub fn lacks(
        &mut self,
        link: Link,
        rights: impl IntoIterator<Item = Right>,
        variant: VariantId,
        now: Now,
    ) -> Result<Option<(Need, Verdict)>, Refusal> {
        for right in rights {
            let need = Need::new(right).in_variant(variant);
            let verdict = self.explain(link, &need, now)?;
            // Право ограничено местом, а места ещё не назвали: хватит ли его, скажет сама просьба.
            let is_open = verdict.because == Because::PlaceNotNamed;
            if verdict.decision == Decision::Deny && !is_open {
                return Ok(Some((need, verdict)));
            }
        }
        Ok(None)
    }

    /// Хватило бы прав прямо сейчас. Ничего не тратит, но если владельца надо спросить, спрашивает: пробный прогон говорит о
    /// правке то же, что сказала бы она сама.
    pub fn foresee_all(&mut self, link: Link, needs: &[Need], now: Now) -> Result<(), Refusal> {
        let mut undecided = Vec::new();
        for need in needs {
            match self.explain(link, need, now)?.decision {
                Decision::Allow => {}
                Decision::Deny => {
                    let _ = self.authorize(link, need, now)?;
                }
                Decision::Ask => undecided.push(need),
            }
        }
        // Обо всём сразу: владелец решает один раз, а не после каждой новой попытки клиента.
        let asked = undecided
            .into_iter()
            .map(|need| self.authorize(link, need, now).map(drop));
        let asked: Vec<_> = asked.collect();
        asked.into_iter().collect()
    }

    /// Сверяет все разрешения перед публикацией.
    pub fn confirm_all(&mut self, permits: &[Permit], now: Now) -> Result<(), Refusal> {
        permits
            .iter()
            .try_for_each(|permit| self.confirm(permit, now))
    }
}
