//! Вкладки инспектора: какие уместны для выделения и какая открыта.
//!
//! Строка вкладок стоит над прокруткой: до неё не нужно возвращаться с середины длинного списка.

use super::InspectorPage;
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::model::effects::EffectTarget;
use crate::model::physics::{MatterKind, Physics};
use crate::model::project::Clip;
use crate::ui::anchor;
use crate::widgets::{deed, segmented::segmented};
use egui::{Context, Margin, ScrollArea, Ui};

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
    let offered = offered(selection);
    let shown = one_of(&offered, reveal.unwrap_or_else(|| remembered(ui.ctx())));
    let mut open = shown;
    let choices: Vec<_> = offered
        .iter()
        .map(|tab| (*tab, label_of(*tab, selection)))
        .collect();
    segmented(ui, &choices, &mut open, config);
    if reveal.is_some() || open != shown {
        ui.data_mut(|memory| memory.insert_temp(memory_key(), open));
    }
    open
}

/// У фигур первая вкладка — о них самих: видео они не бывают.
fn label_of(tab: InspectorTab, selection: &InspectorSelection<'_>) -> &'static str {
    let document = selection.document();
    let is_graphic = |clip: &Clip| clip.compound().is_some_and(|id| document.is_graphic(id));
    if tab == InspectorTab::Video && selection.clips().all(|clip| clip.shape().is_some()) {
        "Shape"
    } else if tab == InspectorTab::Video
        && selection.clips().all(|clip| clip.simulation().is_some())
    {
        "Particles"
    } else if tab == InspectorTab::Video
        && let Some(matter) = matter_of(selection)
    {
        matter.label()
    } else if tab == InspectorTab::Video && selection.clips().all(Clip::is_force) {
        "Force"
    } else if tab == InspectorTab::Video && selection.clips().all(|clip| clip.is_group()) {
        "Group"
    } else if tab == InspectorTab::Video && selection.clips().all(is_graphic) {
        "Graphic"
    } else {
        tab.label()
    }
}

/// Вещество, если все выделенные клипы — оно.
fn matter_of(selection: &InspectorSelection<'_>) -> Option<MatterKind> {
    let mut kinds = selection
        .clips()
        .map(|clip| clip.physics().and_then(Physics::matter));
    let first = kinds.next()??;
    kinds.all(|kind| kind.is_some()).then_some(first)
}

/// Вкладка, которая открыта для этого выделения.
pub(super) fn shown(context: &Context, selection: &InspectorSelection<'_>) -> InspectorTab {
    one_of(&offered(selection), remembered(context))
}

/// Вкладка общая для всех клипов: сменив выделение, пользователь остаётся на ней.
fn memory_key() -> egui::Id {
    egui::Id::new("inspector-tab")
}

/// Открывает вкладку, как её открыл бы щелчок. У клипа такой нет — останется та, что есть.
pub(super) fn open(context: &Context, section: &str) {
    let mut tabs = InspectorTab::ALL.into_iter();
    if let Some(tab) = tabs.find(|tab| deed::section_word(tab.label()) == section) {
        context.data_mut(|memory| memory.insert_temp(memory_key(), tab));
    }
}

fn remembered(context: &Context) -> InspectorTab {
    let tab = context.data(|memory| memory.get_temp(memory_key()));
    tab.unwrap_or(InspectorTab::Video)
}

fn has_no_picture(clip: &Clip) -> bool {
    clip.is_group() || clip.is_force()
}

fn offered(selection: &InspectorSelection<'_>) -> Vec<InspectorTab> {
    let is_useful = |tab: &InspectorTab| {
        tab.target()
            .is_none_or(|target| !selection.part(target).is_empty())
            // У группы и у силы нет картинки: красить и украшать нечего.
            && (*tab != InspectorTab::Color || !selection.clips().all(has_no_picture))
    };
    InspectorTab::ALL.into_iter().filter(is_useful).collect()
}

/// Выбор не забывается, даже если у этого клипа такой вкладки нет.
fn one_of(offered: &[InspectorTab], wanted: InspectorTab) -> InspectorTab {
    if offered.contains(&wanted) {
        return wanted;
    }
    offered.first().copied().unwrap_or(InspectorTab::Info)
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
    anchor::begin(ui.ctx());
    let area = ScrollArea::vertical()
        .id_salt(("inspector_body", page, tab))
        // Панель задаёт ширину, прокручивается только высота.
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let start = ui.cursor().min;
            let frame = egui::Frame::new().inner_margin(BODY_MARGIN);
            let answer = frame.show(ui, add).inner;
            anchor::end(ui.ctx());
            (start, answer)
        });
    let (start, answer) = area.inner;
    let content = egui::Rect::from_min_size(start, area.content_size);
    anchor::hold_pressed(ui, area.id, content, area.inner_rect);
    answer
}
