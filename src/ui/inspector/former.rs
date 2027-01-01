//! Строка о том, что посчитано по прежнему видео: файл подменили, а путь предмета или вырезанный предмет остались.
//!
//! Сама она ничего не убирает: маска может закрывать лицо. Человек смотрит на картинку и решает: найти путь заново или оставить как есть.
use super::{
    TrackRequest,
    rows::{Edits, TALL_ROW_HEIGHT},
    tracks::TrackPanel,
};
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        ids::{ClipId, ObjectId},
        mask::Mask,
        media::MadeFrom,
        project::{Clip, MaskEdit, TrackingEdit},
    },
    state::track_tool::SearchStage,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
    },
};
use egui::{Align, Layout, Ui, Vec2};

pub(crate) const FROM_FORMER_VIDEO: &str = "Made for the previous video";
const PATH_HINT: &str = "The video file was replaced, and this path was found in the old one. \
                         What follows it may miss. Look at the picture and decide.";
const CUT_OUT_HINT: &str = "The object was picked in the old video, before its file was replaced. \
                            Look at the mask: if it is wrong, pick the object again.";
const TRACK_AGAIN_HINT: &str =
    "Find the whole path again in the new video, from the same box. Until then nothing changes";
const LOOKS_RIGHT_HINT: &str = "Keep it as it is and stop warning about it";

/// Путь предмета найден по прежнему видео. Остальным предметам не рисует ничего.
pub(super) fn former_path(
    ui: &mut Ui,
    config: &AppConfig,
    panel: TrackPanel<'_>,
    object: ObjectId,
    availability: Availability,
    edits: &mut Edits,
) {
    let known = panel.document.tracked_objects().get(object);
    let is_former = known.is_some_and(|own| panel.document.path_made_from(own) == MadeFrom::Former);
    if !is_former {
        return;
    }
    let mut searches = panel.tool.searches.iter();
    let search = searches.find(|search| search.repairs == Some(object));
    if let Some(search) = search {
        // Кнопки уже нажаты: пока ищут, вместо них виден ход.
        let share = match search.stage {
            SearchStage::Looking(share) => share,
            SearchStage::OtherVideo => 0.0,
        };
        let text = format!("Tracking again… {}%", (share * 100.0).floor());
        ui.colored_label(config.theme.text_secondary, text);
        return;
    }
    let taken = warning(ui, config, (PATH_HINT, true), availability);
    match taken {
        Some(Answer::TrackAgain) => edits.track = Some(TrackRequest::TrackAgain(object)),
        Some(Answer::LooksRight) => {
            edits
                .commands
                .push(EditorCommand::EditTracking(TrackingEdit::LooksRight {
                    object,
                }))
        }
        None => {}
    }
}

/// Предупреждение о самой маске: о пути, за которым она едет, или о предмете, который она вырезает.
pub(super) fn former_mask(
    ui: &mut Ui,
    config: &AppConfig,
    panel: TrackPanel<'_>,
    (clip, mask): (&Clip, &Mask),
    availability: Availability,
    edits: &mut Edits,
) {
    if let Some(follow) = mask.follow() {
        former_path(ui, config, panel, follow.object, availability, edits);
    }
    if panel.document.cut_out_made_from(clip, mask) != Some(MadeFrom::Former) {
        return;
    }
    if warning(ui, config, (CUT_OUT_HINT, false), availability).is_some() {
        edits.commands.push(looks_right(clip.id(), mask));
    }
}

fn looks_right(clip: ClipId, mask: &Mask) -> EditorCommand {
    let edit = MaskEdit::LooksRight { mask: mask.id() };
    EditorCommand::EditClipMask { clip, edit }
}

enum Answer {
    TrackAgain,
    LooksRight,
}

/// Слова и кнопки под ними. `tracks` — есть ли что искать заново: вырезают предмет по новому видео и без просьбы.
fn warning(
    ui: &mut Ui,
    config: &AppConfig,
    (hint, tracks): (&str, bool),
    availability: Availability,
) -> Option<Answer> {
    ui.colored_label(config.theme.conflict, FROM_FORMER_VIDEO)
        .on_hover_text(hint);
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    let line = Layout::left_to_right(Align::Center);
    let row = ui.allocate_ui_with_layout(size, line, |row| {
        let mut button = |label, hint| {
            labelled_button(row, None, label, ButtonLook::Raised, availability, config)
                .on_hover_text(hint)
                .clicked()
        };
        let again = tracks && button("Track again", TRACK_AGAIN_HINT);
        let right = button("Looks right", LOOKS_RIGHT_HINT);
        if again {
            Some(Answer::TrackAgain)
        } else {
            right.then_some(Answer::LooksRight)
        }
    });
    row.inner
}
