//! Знак на клипе, у которого что-то держится на прежнем видео: файл подменили, а путь предмета или вырезанный предмет остались.
use crate::{
    config::AppConfig,
    model::{
        ids::ClipId,
        project::{Clip, FormerWork, Project},
    },
    widgets::icons::{IconKind, draw_icon},
};
use egui::{Id, Painter, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType};

/// Что под знаком читает человек и по чему его находит программа чтения с экрана.
const WORDS: &str = "Made for the previous video";

/// Знак клипа: где он стоит и о чём говорит.
pub(super) struct Sign {
    pub place: Rect,
    works: Vec<FormerWork>,
}

/// Место знаку — правый нижний угол видимой части плашки: в верхнем стоит длина клипа. На низком клипе это одна и та же строка, и длина отступает от знака. Узкому клипу он не достаётся:
/// закрыл бы его целиком.
pub(super) fn sign_of(
    painter: &Painter,
    chip: Rect,
    (document, clip): (&Project, &Clip),
    config: &AppConfig,
) -> Option<Sign> {
    let works = document.former_work_on(clip);
    if works.is_empty() {
        return None;
    }
    let layout = &config.layout.former_mark;
    let seen = chip.intersect(painter.clip_rect());
    let side = Vec2::splat(layout.side);
    if seen.width() < layout.side + 2.0 * layout.inset || seen.height() < layout.side {
        return None;
    }
    let corner = seen.right_bottom() - Vec2::splat(layout.inset + layout.side);
    let place = Rect::from_min_size(corner, side);
    Some(Sign { place, works })
}

/// Рисует знак поверх плашки.
pub(super) fn show(
    ui: &mut Ui,
    painter: &Painter,
    Sign { place, works }: Sign,
    (document, clip): (&Project, &Clip),
    config: &AppConfig,
) {
    let layout = &config.layout.former_mark;
    painter.rect_filled(place, layout.side / 4.0, config.theme.panel_bg);
    draw_icon(painter, place, IconKind::Warning, config.theme.conflict);
    let response = ui.interact(place, id_of(clip.id()), Sense::hover());
    let label = format!("{WORDS}: {}", clip.name());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &label));
    response.on_hover_text(words(document, &works));
}

fn id_of(clip: ClipId) -> Id {
    Id::new(("former_video", clip))
}

/// Что именно посчитано по прежнему видео.
fn words(document: &Project, works: &[FormerWork]) -> String {
    let lines = works.iter().map(|work| match work {
        FormerWork::Path(object) => {
            let object = document.tracked_objects().get(*object);
            let name = object.map_or("an object", |own| own.name());
            format!("the path of “{name}”")
        }
        FormerWork::CutOut(_) => "the object cut out of it".to_owned(),
    });
    let lines: Vec<_> = lines.collect();
    format!(
        "{WORDS}: {}. Select the clip to decide what to do.",
        lines.join(", ")
    )
}
