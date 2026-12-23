//! Вкладки инспектора: какие уместны для выделения и какая открыта.
//!
//! Строка вкладок стоит над прокруткой: до неё не нужно возвращаться с середины длинного списка.

use super::InspectorPage;
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::model::effects::EffectTarget;
use crate::widgets::segmented::segmented;
use egui::{Margin, ScrollArea, Ui};

/// Поля содержимого от краёв панели.
const BODY_MARGIN: Margin = Margin::symmetric(12, 4);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum InspectorTab {
    /// Место, вид и время картинки.
    Video,
    /// Правки цвета и эффекты картинки в порядке применения.
    Color,
    Audio,
    /// Сведения о клипе и его файле.
    Info,
}

impl InspectorTab {
    const ALL: [Self; 4] = [Self::Video, Self::Color, Self::Audio, Self::Info];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Color => "Color",
            Self::Audio => "Audio",
            Self::Info => "Info",
        }
    }

    /// Чьи эффекты и ручки правит вкладка. У сведений править нечего.
    pub(super) const fn target(self) -> Option<EffectTarget> {
        match self {
            Self::Video | Self::Color => Some(EffectTarget::Picture),
            Self::Audio => Some(EffectTarget::Sound),
            Self::Info => None,
        }
    }

    /// Вкладка, на которой стоят эффекты картинки или звука.
    pub(super) const fn of_effects(target: EffectTarget) -> Self {
        match target {
            EffectTarget::Picture => Self::Color,
            EffectTarget::Sound => Self::Audio,
        }
    }
}

/// Рисует вкладки, уместные для выделения, и отдаёт открытую.
///
/// `reveal` открывает нужную вкладку сам: там появился эффект.
pub(super) fn choose(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    reveal: Option<InspectorTab>,
) -> InspectorTab {
    let offered: Vec<_> = InspectorTab::ALL
        .into_iter()
        .filter(|tab| {
            tab.target()
                .is_none_or(|target| !selection.part(target).is_empty())
        })
        .collect();
    // Вкладка общая для всех клипов: сменив выделение, пользователь остаётся на ней.
    let id = egui::Id::new("inspector-tab");
    let remembered = ui
        .data(|memory| memory.get_temp::<InspectorTab>(id))
        .unwrap_or(InspectorTab::Video);
    let wanted = reveal.unwrap_or(remembered);
    // Выбор не забывается, даже если у этого клипа такой вкладки нет.
    let shown = if offered.contains(&wanted) {
        wanted
    } else {
        offered.first().copied().unwrap_or(InspectorTab::Info)
    };
    let mut open = shown;
    let choices: Vec<_> = offered.iter().map(|tab| (*tab, tab.label())).collect();
    segmented(ui, &choices, &mut open, config);
    if reveal.is_some() || open != shown {
        ui.data_mut(|memory| memory.insert_temp(id, open));
    }
    open
}

/// То, что всегда на виду: вкладки и имя выделенного.
pub(super) fn pinned<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(Margin {
            top: 10,
            ..BODY_MARGIN
        })
        .show(ui, add)
        .inner
}

/// Содержимое длиннее панели прокручивается: иначе свойства обрезались бы молча.
///
/// Прокрутка своя у каждого вида клипа и у каждой вкладки: набор ручек у них разный.
pub(super) fn scrolled<R>(
    ui: &mut Ui,
    page: InspectorPage,
    tab: Option<InspectorTab>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    ScrollArea::vertical()
        .id_salt(("inspector_body", page, tab))
        // Панель задаёт ширину, прокручивается только высота.
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(BODY_MARGIN)
                .show(ui, add)
                .inner
        })
        .inner
}
