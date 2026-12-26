//! Какой значок набора у какой кнопки. Сами линии лежат в [`lucide`].

// Таблица сгенерирована: строка на каждую из тысяч точек никому не нужна.
#[rustfmt::skip]
pub mod lucide;

use crate::glyph::Icon;
use crate::icons::IconKind;
use crate::timeline_icons::TimelineIconKind;

pub const fn for_icon(kind: IconKind) -> Icon {
    let glyph = match kind {
        IconKind::Play => return Icon::filled(&lucide::PLAY),
        IconKind::Pause => return Icon::filled(&lucide::PAUSE),
        IconKind::StarFilled => return Icon::filled(&lucide::STAR),
        IconKind::Star => &lucide::STAR,
        IconKind::Media => &lucide::CLAPPERBOARD,
        IconKind::Audio => &lucide::MUSIC,
        IconKind::Text => &lucide::TYPE,
        IconKind::Graphics => &lucide::SHAPES,
        IconKind::Effects => &lucide::SPARKLES,
        IconKind::Captions => &lucide::CAPTIONS,
        IconKind::Filters => &lucide::PALETTE,
        IconKind::Search => &lucide::SEARCH,
        IconKind::Plus => &lucide::PLUS,
        IconKind::Grid => &lucide::LAYOUT_GRID,
        IconKind::List => &lucide::LIST,
        IconKind::Sort => &lucide::ARROW_DOWN_UP,
        IconKind::Filter => &lucide::LIST_FILTER,
        IconKind::Layout => &lucide::PANELS_TOP_LEFT,
        IconKind::Keyboard => &lucide::KEYBOARD,
        IconKind::Export => &lucide::UPLOAD,
        IconKind::Close => &lucide::X,
        IconKind::Minimize => &lucide::MINUS,
        IconKind::Maximize => &lucide::SQUARE,
        IconKind::JumpStart => &lucide::SKIP_BACK,
        IconKind::JumpEnd => &lucide::SKIP_FORWARD,
        IconKind::StepBack => &lucide::CHEVRON_LEFT,
        IconKind::StepForward => &lucide::CHEVRON_RIGHT,
        IconKind::MoveUp => &lucide::CHEVRON_UP,
        IconKind::MoveDown => &lucide::CHEVRON_DOWN,
        IconKind::Volume => &lucide::VOLUME_2,
        IconKind::FitFrame => &lucide::MAXIMIZE,
        IconKind::Aspect => &lucide::PROPORTIONS,
        IconKind::Menu => &lucide::MENU,
        IconKind::Reset => &lucide::ROTATE_CCW,
        IconKind::Dice => &lucide::DICES,
        IconKind::Mask => &lucide::CIRCLE_DASHED,
        IconKind::Link => &lucide::LINK,
        IconKind::Target => &lucide::CROSSHAIR,
        IconKind::Dropper => &lucide::PIPETTE,
        IconKind::Trash => &lucide::TRASH_2,
        IconKind::Folder => &lucide::FOLDER,
        IconKind::Warning => &lucide::TRIANGLE_ALERT,
        // В наборе «vertical» — направление линии, к которой прижимают, а не движения.
        IconKind::AlignLeft => &lucide::ALIGN_START_VERTICAL,
        IconKind::AlignCenter => &lucide::ALIGN_CENTER_VERTICAL,
        IconKind::AlignRight => &lucide::ALIGN_END_VERTICAL,
        IconKind::AlignTop => &lucide::ALIGN_START_HORIZONTAL,
        IconKind::AlignMiddle => &lucide::ALIGN_CENTER_HORIZONTAL,
        IconKind::AlignBottom => &lucide::ALIGN_END_HORIZONTAL,
    };
    Icon::outline(glyph)
}

pub const fn for_timeline_icon(kind: TimelineIconKind) -> Icon {
    let glyph = match kind {
        TimelineIconKind::Cursor => &lucide::MOUSE_POINTER_2,
        TimelineIconKind::Split => &lucide::SCISSORS,
        TimelineIconKind::Trim => &lucide::UNFOLD_HORIZONTAL,
        TimelineIconKind::Undo => &lucide::UNDO_2,
        TimelineIconKind::Redo => &lucide::REDO_2,
        TimelineIconKind::SplitLeft => &lucide::ARROW_RIGHT_TO_LINE,
        TimelineIconKind::SplitRight => &lucide::ARROW_LEFT_TO_LINE,
        TimelineIconKind::Delete => &lucide::TRASH_2,
        TimelineIconKind::Marker => &lucide::BOOKMARK,
        TimelineIconKind::Freeze => &lucide::SNOWFLAKE,
        TimelineIconKind::Reverse => &lucide::REWIND,
        // Ось здесь вертикальная: картинка отражается слева направо.
        TimelineIconKind::Mirror => &lucide::FLIP_VERTICAL_2,
        TimelineIconKind::Rotate => &lucide::ROTATE_CW,
        TimelineIconKind::Crop => &lucide::CROP,
        TimelineIconKind::Speed => &lucide::GAUGE,
        TimelineIconKind::Keyframes => &lucide::DIAMOND,
        TimelineIconKind::Mixer => &lucide::SLIDERS_VERTICAL,
        TimelineIconKind::Balance => &lucide::AUDIO_LINES,
        TimelineIconKind::PauseOnScrub => &lucide::CIRCLE_PAUSE,
        TimelineIconKind::Magnet => &lucide::MAGNET,
        TimelineIconKind::Snap => &lucide::FOLD_HORIZONTAL,
        TimelineIconKind::Link => &lucide::LINK,
        TimelineIconKind::ZoomIn => &lucide::ZOOM_IN,
        TimelineIconKind::ZoomOut => &lucide::ZOOM_OUT,
        TimelineIconKind::Fit => &lucide::MOVE_HORIZONTAL,
        TimelineIconKind::Eye => &lucide::EYE,
        TimelineIconKind::Lock => &lucide::LOCK,
        TimelineIconKind::Unlock => &lucide::LOCK_OPEN,
        TimelineIconKind::Volume => &lucide::VOLUME_2,
        TimelineIconKind::Film => &lucide::FILM,
        TimelineIconKind::TextTrack => &lucide::TYPE,
        TimelineIconKind::Mic => &lucide::MIC,
    };
    Icon::outline(glyph)
}

#[cfg(test)]
mod tests;
