//! Группы на таймлайне: отступ вложенных дорожек, свёрнутые строки и стрелка на самой группе.
use super::{TimelineAction, clips::ClipsContext};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    editor::{EditorAction, EditorCommand, FamilyEdit},
    model::project::{Clip, Project, Track},
    widgets::clip::group_arrow,
};
use egui::{Rect, Sense, Ui, WidgetInfo, WidgetType};

/// Спрятана ли дорожка: всё, что на ней лежит, внутри свёрнутых групп. Дорожка, где есть хоть один
/// чужой клип, остаётся: иначе он пропал бы с глаз.
pub(super) fn is_tucked_away(document: &Project, track: &Track) -> bool {
    let clips = track.clips();
    !clips.is_empty()
        && clips
            .iter()
            .all(|clip| document.groups_above(clip).any(Clip::is_folded))
}

/// Насколько глубоко в группах лежит всё, что есть на дорожке.
pub(super) fn depth_of(document: &Project, track: &Track) -> usize {
    let clips = track.clips().iter();
    let depths = clips.map(|clip| document.groups_above(clip).count());
    depths.min().unwrap_or(0)
}

/// Стрелка на группе: прячет и возвращает дорожки того, что внутри.
pub(super) fn show_arrow(
    ui: &Ui,
    ctx: &ClipsContext<'_>,
    clip: &Clip,
    shown: Rect,
    actions: &mut Vec<TimelineAction>,
) {
    if !clip.is_group() || !shown.is_positive() {
        return;
    }
    let place = group_arrow(shown);
    let arrow = ui.interact(place, ui.id().with(("fold", clip.id())), Sense::click());
    let (name, tip) = if clip.is_folded() {
        ("Unfold group", "Show what is inside")
    } else {
        ("Fold group", "Hide what is inside")
    };
    arrow.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    let arrow = arrow.leads_to(&["group.set_folded"]);
    if arrow.hovered() {
        let theme = &ctx.config.theme;
        ui.painter()
            .rect_filled(place, 3.0, theme.text_primary.gamma_multiply(0.15));
    }
    if arrow.on_hover_text(tip).clicked() {
        let fold = FamilyEdit::Fold {
            group: clip.id(),
            folded: !clip.is_folded(),
        };
        actions.push(EditorAction::Command(EditorCommand::Family(fold)).into());
    }
}

/// Сколько дорожек видно на таймлайне.
#[cfg(test)]
pub fn rows_shown(document: &Project) -> usize {
    let tracks = document.tracks().iter();
    tracks
        .filter(|track| !is_tucked_away(document, track))
        .count()
}
