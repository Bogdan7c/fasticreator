//! Имя действия ядра, до которого доводит управление окна.
//!
//! Имя лежит в дереве доступности, `author_id` узла: там его находят чтение «где это в окне», проверки и помощники человека. Дерево строят, только когда его кто-то
//! слушает, поэтому в обычной работе о каждом месте спрашивают одно: слушают ли.
//!
//! Называют и одно управление, и всё, что нарисовано за один раз. Ближнее имя сильнее дальнего: раздел назвали целиком, а кнопка в нём доводит до другого —
//! остаётся то, которое дали ей самой.
use super::drawn::Mark;
use egui::{Response, Ui};

/// Чем разделены имена, когда управление умеет больше одного дела: клип и двигают, и подрезают.
const BETWEEN: &str = " ";

/// Отклик управления, которое доводит до ядра.
pub trait LeadsTo {
    /// `names` — имена языка: `clip.set_look`, `settings.set`. Первым — главное.
    #[must_use]
    fn leads_to(self, names: &[&str]) -> Self;

    /// Дальше окна не идёт: открывает, показывает или распоряжается тем, что отдано одному человеку. Говорят это там, где соседей назвали все разом.
    #[must_use]
    fn stays_here(self) -> Self;
}

impl LeadsTo for Response {
    fn leads_to(self, names: &[&str]) -> Self {
        self.ctx.accesskit_node_builder(self.id, |node| {
            node.set_author_id(names.join(BETWEEN));
        });
        self
    }

    fn stays_here(self) -> Self {
        self.leads_to(&[])
    }
}

/// Решает только человек за этим окном: программе такого не разрешают, и имени у этого нет.
pub const OWNER_ONLY: &[&str] = &[];

/// Рисует то, что всё вместе доводит до `names`: и сами управления, и меню, которые они открыли.
pub fn leading<Drawn>(ui: &mut Ui, names: &[&str], draw: impl FnOnce(&mut Ui) -> Drawn) -> Drawn {
    let before = Mark::now(ui.ctx());
    let drawn = draw(ui);
    if let Some(before) = before {
        before.each_new(ui.ctx(), |node| {
            if node.author_id().is_none() {
                node.set_author_id(names.join(BETWEEN));
            }
        });
    }
    drawn
}

/// Имена из `author_id` узла.
#[cfg(test)]
pub fn named(author: &str) -> Vec<String> {
    author.split_whitespace().map(str::to_owned).collect()
}
