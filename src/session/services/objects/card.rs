//! Есть ли на чём считать.
//!
//! Об отказе узнаёт работа, а о том, что карта появилась, говорит окно, и приходят эти вести в любом порядке. Поэтому отказ помнят вместе с тем, в который раз карта к тому
//! времени появлялась: опоздавший не значит уже ничего.

/// Что одна служба знает о видеокарте.
#[derive(Debug, Default)]
pub(super) struct Card {
    /// Сколько раз карта появлялась.
    arrivals: u64,
    /// После какого её появления отказали в последний раз. `None` — карта служит.
    refused_after: Option<u64>,
    /// Сколько раз отказывали: у новой попытки и дело новое, прежняя неудача к ней не относится.
    refusals: u64,
}

/// За картой пошли, и вот какой она к тому мигу была.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CardVisit {
    arrivals: u64,
}

impl Card {
    pub(super) const fn visit(&self) -> CardVisit {
        CardVisit {
            arrivals: self.arrivals,
        }
    }

    pub(super) fn refuses(&mut self, visit: CardVisit) {
        // Отставшая работа более позднего отказа не отменяет.
        self.refused_after = self.refused_after.max(Some(visit.arrivals));
        self.refusals += 1;
    }

    /// Карта досталась работе.
    pub(super) const fn works(&mut self) {
        self.refused_after = None;
    }

    /// Окно одолжило карту.
    pub(super) const fn arrives(&mut self) {
        self.arrivals += 1;
    }

    /// Отказали, и с тех пор карта не появлялась: сами за дело не берутся.
    pub(super) fn is_lacking(&self) -> bool {
        self.refused_after == Some(self.arrivals)
    }

    pub(super) const fn refusals(&self) -> u64 {
        self.refusals
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ держит, пока карта не появилась. Опоздал — не держит вовсе, но новая попытка всё равно другая.
    #[test]
    fn a_late_refusal_means_nothing() {
        let mut card = Card::default();
        assert!(!card.is_lacking());
        card.refuses(card.visit());
        assert!(card.is_lacking());
        card.arrives();
        assert!(!card.is_lacking());

        let visit = card.visit();
        card.arrives();
        card.refuses(visit);
        assert!(!card.is_lacking());
        assert_eq!(card.refusals(), 2);

        card.refuses(card.visit());
        card.refuses(visit);
        assert!(card.is_lacking(), "отставший отменил нынешний отказ");
        card.works();
        assert!(!card.is_lacking());
    }
}
