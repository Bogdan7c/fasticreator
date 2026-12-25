//! Как шапка просмотра делит место. Ничего ни на что не наезжает: чему не хватило места, то уходит в меню
//! просмотра, а не прячется под соседними кнопками.

/// Сколько места просит каждая часть шапки вместе со своими зазорами.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct HeaderNeeds {
    /// Вся шапка без отступа от края.
    pub(super) whole: f32,
    pub(super) title: f32,
    /// Кнопки, которые стоят всегда: меню, приборы, сравнение, оригинал.
    pub(super) buttons: f32,
    /// Кнопка зоны. `None` — в шапке ей быть незачем.
    pub(super) zone: Option<f32>,
    /// Кнопки правки на кадре. Они появляются от выделения, а ряд имён от него прыгать не должен.
    pub(super) on_picture: f32,
    pub(super) bar: Option<BarNeeds>,
}

/// Ряд форматов или видов.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BarNeeds {
    /// Самый короткий его вид: кнопка со списком или кнопка нового.
    pub(super) least: f32,
    /// Все имена рядом.
    pub(super) full: f32,
    pub(super) use_of_bar: BarUse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BarUse {
    /// Выбирать ещё не из чего: есть только кнопка нового.
    Offer,
    /// Ряд показывает, что сейчас правят. Это важнее названия панели.
    Choice,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct HeaderPlan {
    pub(super) has_title: bool,
    pub(super) has_zone: bool,
    /// Сколько места досталось ряду. `None` — он живёт в меню просмотра.
    pub(super) bar: Option<f32>,
}

impl HeaderPlan {
    pub(super) fn of(needs: HeaderNeeds) -> Self {
        let zone = needs.zone.unwrap_or(0.0);
        let free = needs.whole - needs.buttons;
        if let Some(bar) = needs.bar {
            let left_with = |has_title: bool, has_zone: bool| {
                let title = if has_title { needs.title } else { 0.0 };
                let zone = if has_zone { zone } else { 0.0 };
                free - title - zone - needs.on_picture
            };
            let is_choice = bar.use_of_bar == BarUse::Choice;
            // От самого полного вида к самому скромному. Имена рядом нужнее названия панели, а само предложение
            // завести формат — нет.
            let ways = [
                (bar.full, true, true),
                (bar.full, false, true),
                (bar.least, true, true),
                (bar.least, false, true),
                (bar.least, true, false),
                (bar.least, false, false),
            ];
            let allowed = ways.into_iter().filter(|(_, title, _)| *title || is_choice);
            for (wanted, has_title, has_zone) in allowed {
                let left = left_with(has_title, has_zone);
                if wanted <= left {
                    return Self {
                        has_title,
                        has_zone: has_zone && needs.zone.is_some(),
                        bar: Some(left),
                    };
                }
            }
        }
        let has_zone = needs.zone.is_some() && zone <= free;
        let left = if has_zone { free - zone } else { free };
        Self {
            has_title: needs.title <= left,
            has_zone,
            bar: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn needs(whole: f32, use_of_bar: BarUse) -> HeaderNeeds {
        HeaderNeeds {
            whole,
            title: 50.0,
            buttons: 220.0,
            zone: Some(70.0),
            on_picture: 130.0,
            bar: Some(BarNeeds {
                least: 60.0,
                full: 120.0,
                use_of_bar,
            }),
        }
    }

    /// Ни при какой ширине части шапки вместе не занимают больше, чем есть.
    #[test]
    fn nothing_lies_on_anything_else() {
        for whole in 0..900 {
            for use_of_bar in [BarUse::Offer, BarUse::Choice] {
                let needs = needs(whole as f32, use_of_bar);
                let plan = HeaderPlan::of(needs);
                let mut taken = needs.buttons;
                taken += if plan.has_title { needs.title } else { 0.0 };
                taken += if plan.has_zone { 70.0 } else { 0.0 };
                if let Some(room) = plan.bar {
                    assert!(room >= 60.0);
                    taken += 60.0 + needs.on_picture;
                }
                let is_least = !plan.has_title && !plan.has_zone && plan.bar.is_none();
                assert!(taken <= needs.whole || is_least, "{whole}: {plan:?}");
            }
        }
    }

    #[test]
    fn a_choice_matters_more_than_the_name_of_the_panel() {
        let tight = 220.0 + 70.0 + 130.0 + 60.0;
        let choice = HeaderPlan::of(needs(tight, BarUse::Choice));
        assert!(!choice.has_title && choice.has_zone && choice.bar.is_some());
        // Все имена рядом тоже важнее названия.
        let whole_row = HeaderPlan::of(needs(tight + 60.0, BarUse::Choice));
        assert!(!whole_row.has_title && whole_row.bar.unwrap() >= 120.0);
        let offer = HeaderPlan::of(needs(tight, BarUse::Offer));
        assert!(offer.has_title);
        let wide = HeaderPlan::of(needs(900.0, BarUse::Offer));
        assert!(wide.has_title && wide.has_zone && wide.bar.is_some());
    }

    #[test]
    fn a_header_without_a_bar_or_a_zone_offers_neither() {
        let mut needs = needs(900.0, BarUse::Offer);
        (needs.bar, needs.zone) = (None, None);
        let plan = HeaderPlan::of(needs);
        assert_eq!(
            (plan.has_title, plan.has_zone, plan.bar),
            (true, false, None)
        );
    }
}
