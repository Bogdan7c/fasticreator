//! Запросы монтажа, общие для клавиатуры, кнопок и меню, и таблица их горячих клавиш.
//!
//! Панель называет намерение, исполняет его `app`. Сочетание, подсказка в справке и разбор
//! клавиатуры берутся из одной таблицы, поэтому разойтись не могут.

use crate::model::project::{ClipEdge, SourceEdit};
use crate::state::EditorInputZone;
use crate::state::player::ShuttleDirection;
use crate::state::timeline::TimelineTool;
use egui::{Context, Event, Key, Modifiers};

/// Куда перейти по склейкам.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditPoint {
    Previous,
    Next,
}

/// Работа с выделенным отрезком времени.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeEdit {
    /// Начало отрезка — на курсоре.
    SetStart,
    SetEnd,
    /// Отрезок по границам выделенных клипов, а без них — клипа под курсором.
    AroundClip,
    Clear,
    GoToStart,
    GoToEnd,
    Play,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorActionRequest {
    TogglePlayback,
    SaveProject,
    OpenProject,
    Undo,
    Redo,
    SelectTool(TimelineTool),
    /// Удалить выделенное; дыру на главной дорожке закрывает магнит.
    DeleteSelection,
    /// Удалить выделенное и сомкнуть любую дорожку.
    RippleDeleteSelection,
    SplitAtPlayhead,
    SplitAllAtPlayhead,
    /// Отрезать у клипа под курсором всё до курсора (`Start`) или после него (`End`).
    TrimToPlayhead(ClipEdge),
    /// Поставить в монтаж материал, выбранный в библиотеке.
    PlaceSource(SourceEdit),
    CopySelection,
    PasteAtPlayhead,
    PasteAttributes,
    DuplicateSelection,
    SelectAllClips,
    SelectClipAtPlayhead,
    LinkSelection,
    /// Отвязать звук от картинки, чтобы править их порознь.
    DetachAudio,
    /// Выключить клипы, оставив их на дорожках, или включить обратно.
    ToggleClipsEnabled,
    /// Вставить стоп-кадр на месте курсора.
    FreezeFrame,
    /// Пустить клипы назад или снова вперёд.
    ReverseSelection,
    /// Подвинуть клип между соседями, а с инструментом подрезки — материал внутри него.
    NudgeFrames(i32),
    MirrorSelection,
    RotateSelection,
    CropSelection,
    AddMarker,
    Range(RangeEdit),
    GoToEdit(EditPoint),
    StepFrames(i32),
    /// Клавиши J, K, L: перемотка назад, стоп, перемотка вперёд.
    Shuttle(ShuttleDirection),
    ZoomIn,
    ZoomOut,
    ZoomToFit,
}

/// Где работает сочетание.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Anywhere,
    Timeline,
    /// Таймлайн и просмотр.
    Playback,
}

impl Scope {
    fn covers(self, zone: EditorInputZone) -> bool {
        match self {
            Self::Anywhere => true,
            Self::Timeline => zone == EditorInputZone::Timeline,
            Self::Playback => {
                matches!(zone, EditorInputZone::Timeline | EditorInputZone::Preview)
            }
        }
    }
}

/// Раздел справки по клавишам.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutGroup {
    Project,
    Playback,
    Editing,
    Tools,
    View,
}

impl ShortcutGroup {
    pub const ALL: [Self; 5] = [
        Self::Editing,
        Self::Playback,
        Self::Tools,
        Self::View,
        Self::Project,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Project => "Project",
            Self::Playback => "Playback",
            Self::Editing => "Editing",
            Self::Tools => "Tools",
            Self::View => "View",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    pub action: EditorActionRequest,
    pub label: &'static str,
    pub group: ShortcutGroup,
    scope: Scope,
    keys: &'static [(Modifiers, Key)],
}

impl Shortcut {
    const fn new(
        action: EditorActionRequest,
        label: &'static str,
        (group, scope): (ShortcutGroup, Scope),
        keys: &'static [(Modifiers, Key)],
    ) -> Self {
        Self {
            action,
            label,
            group,
            scope,
            keys,
        }
    }

    /// Сочетания для человека: `Ctrl+Shift+Z / Ctrl+Y`.
    pub fn hint(&self) -> String {
        let chords: Vec<String> = self
            .keys
            .iter()
            .map(|(modifiers, key)| {
                let mut chord = String::new();
                for (held, name) in [
                    (modifiers.ctrl, "Ctrl+"),
                    (modifiers.shift, "Shift+"),
                    (modifiers.alt, "Alt+"),
                ] {
                    if held {
                        chord.push_str(name);
                    }
                }
                chord + key.symbol_or_name()
            })
            .collect();
        chords.join(" / ")
    }
}

/// Подсказка к кнопке: название действия и его клавиши.
pub fn hint_of(action: EditorActionRequest) -> Option<String> {
    SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.action == action)
        .map(Shortcut::hint)
}

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::CTRL;
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;
const CTRL_SHIFT: Modifiers = Modifiers::CTRL.plus(Modifiers::SHIFT);

pub const SHORTCUTS: &[Shortcut] = {
    use EditorActionRequest as Do;
    const PROJECT: (ShortcutGroup, Scope) = (ShortcutGroup::Project, Scope::Anywhere);
    const LIBRARY: (ShortcutGroup, Scope) = (ShortcutGroup::Editing, Scope::Anywhere);
    const PLAYBACK: (ShortcutGroup, Scope) = (ShortcutGroup::Playback, Scope::Playback);
    const RANGE: (ShortcutGroup, Scope) = (ShortcutGroup::Editing, Scope::Playback);
    const EDITING: (ShortcutGroup, Scope) = (ShortcutGroup::Editing, Scope::Timeline);
    const TOOLS: (ShortcutGroup, Scope) = (ShortcutGroup::Tools, Scope::Timeline);
    const VIEW: (ShortcutGroup, Scope) = (ShortcutGroup::View, Scope::Timeline);
    &[
        Shortcut::new(Do::SaveProject, "Save project", PROJECT, &[(CTRL, Key::S)]),
        Shortcut::new(Do::OpenProject, "Open project", PROJECT, &[(CTRL, Key::O)]),
        Shortcut::new(Do::Undo, "Undo", PROJECT, &[(CTRL, Key::Z)]),
        Shortcut::new(
            Do::Redo,
            "Redo",
            PROJECT,
            &[(CTRL_SHIFT, Key::Z), (CTRL, Key::Y)],
        ),
        Shortcut::new(
            Do::PlaceSource(SourceEdit::Append),
            "Append to timeline",
            LIBRARY,
            &[(NONE, Key::E)],
        ),
        Shortcut::new(
            Do::PlaceSource(SourceEdit::Insert),
            "Insert at playhead",
            LIBRARY,
            &[(NONE, Key::W)],
        ),
        Shortcut::new(
            Do::PlaceSource(SourceEdit::Connect),
            "Connect above",
            LIBRARY,
            &[(NONE, Key::Q)],
        ),
        Shortcut::new(
            Do::PlaceSource(SourceEdit::Overwrite),
            "Overwrite at playhead",
            LIBRARY,
            &[(NONE, Key::D)],
        ),
        Shortcut::new(
            Do::SplitAtPlayhead,
            "Split at playhead",
            EDITING,
            &[(CTRL, Key::B)],
        ),
        Shortcut::new(
            Do::SplitAllAtPlayhead,
            "Split all tracks",
            EDITING,
            &[(CTRL_SHIFT, Key::B)],
        ),
        Shortcut::new(
            Do::TrimToPlayhead(ClipEdge::Start),
            "Trim start to playhead",
            EDITING,
            &[(ALT, Key::OpenBracket)],
        ),
        Shortcut::new(
            Do::TrimToPlayhead(ClipEdge::End),
            "Trim end to playhead",
            EDITING,
            &[(ALT, Key::CloseBracket)],
        ),
        Shortcut::new(
            Do::DeleteSelection,
            "Delete",
            EDITING,
            &[(NONE, Key::Delete), (NONE, Key::Backspace)],
        ),
        Shortcut::new(
            Do::RippleDeleteSelection,
            "Delete and close gap",
            EDITING,
            &[(SHIFT, Key::Delete), (SHIFT, Key::Backspace)],
        ),
        Shortcut::new(Do::CopySelection, "Copy", EDITING, &[(CTRL, Key::C)]),
        Shortcut::new(
            Do::PasteAtPlayhead,
            "Paste at playhead",
            EDITING,
            &[(CTRL, Key::V)],
        ),
        Shortcut::new(
            Do::PasteAttributes,
            "Paste attributes",
            EDITING,
            &[(CTRL_SHIFT, Key::V)],
        ),
        Shortcut::new(
            Do::DuplicateSelection,
            "Duplicate",
            EDITING,
            &[(CTRL, Key::D)],
        ),
        Shortcut::new(
            Do::DetachAudio,
            "Detach audio",
            EDITING,
            &[(CTRL_SHIFT, Key::S)],
        ),
        Shortcut::new(Do::LinkSelection, "Link clips", EDITING, &[(CTRL, Key::L)]),
        Shortcut::new(
            Do::ToggleClipsEnabled,
            "Enable / disable clip",
            EDITING,
            &[(NONE, Key::V)],
        ),
        Shortcut::new(Do::FreezeFrame, "Freeze frame", EDITING, &[(ALT, Key::F)]),
        Shortcut::new(
            Do::ReverseSelection,
            "Play clip backward",
            EDITING,
            &[(CTRL, Key::R)],
        ),
        Shortcut::new(Do::SelectAllClips, "Select all", EDITING, &[(CTRL, Key::A)]),
        Shortcut::new(
            Do::SelectClipAtPlayhead,
            "Select clip at playhead",
            EDITING,
            &[(NONE, Key::C)],
        ),
        Shortcut::new(Do::AddMarker, "Add marker", EDITING, &[(NONE, Key::M)]),
        Shortcut::new(
            Do::SelectTool(TimelineTool::Select),
            "Select",
            TOOLS,
            &[(NONE, Key::A)],
        ),
        Shortcut::new(
            Do::SelectTool(TimelineTool::Split),
            "Blade",
            TOOLS,
            &[(NONE, Key::B)],
        ),
        Shortcut::new(
            Do::SelectTool(TimelineTool::Trim),
            "Trim: roll, slip, Alt+drag to slide",
            TOOLS,
            &[(NONE, Key::T)],
        ),
        Shortcut::new(
            Do::NudgeFrames(-10),
            "Nudge 10 frames left",
            EDITING,
            &[(SHIFT, Key::Comma)],
        ),
        Shortcut::new(
            Do::NudgeFrames(10),
            "Nudge 10 frames right",
            EDITING,
            &[(SHIFT, Key::Period)],
        ),
        Shortcut::new(
            Do::NudgeFrames(-1),
            "Nudge one frame left",
            EDITING,
            &[(NONE, Key::Comma)],
        ),
        Shortcut::new(
            Do::NudgeFrames(1),
            "Nudge one frame right",
            EDITING,
            &[(NONE, Key::Period)],
        ),
        Shortcut::new(Do::CropSelection, "Crop", TOOLS, &[(SHIFT, Key::C)]),
        Shortcut::new(
            Do::TogglePlayback,
            "Play / pause",
            PLAYBACK,
            &[(NONE, Key::Space)],
        ),
        Shortcut::new(
            Do::Shuttle(ShuttleDirection::Backward),
            "Play backward, again: faster",
            PLAYBACK,
            &[(NONE, Key::J)],
        ),
        Shortcut::new(
            Do::Shuttle(ShuttleDirection::Stop),
            "Stop",
            PLAYBACK,
            &[(NONE, Key::K)],
        ),
        Shortcut::new(
            Do::Shuttle(ShuttleDirection::Forward),
            "Play forward, again: faster",
            PLAYBACK,
            &[(NONE, Key::L)],
        ),
        Shortcut::new(
            Do::StepFrames(-1),
            "Previous frame",
            PLAYBACK,
            &[(NONE, Key::ArrowLeft)],
        ),
        Shortcut::new(
            Do::StepFrames(1),
            "Next frame",
            PLAYBACK,
            &[(NONE, Key::ArrowRight)],
        ),
        Shortcut::new(
            Do::StepFrames(-10),
            "10 frames back",
            PLAYBACK,
            &[(SHIFT, Key::ArrowLeft)],
        ),
        Shortcut::new(
            Do::StepFrames(10),
            "10 frames forward",
            PLAYBACK,
            &[(SHIFT, Key::ArrowRight)],
        ),
        Shortcut::new(
            Do::Range(RangeEdit::GoToStart),
            "Go to range start",
            PLAYBACK,
            &[(SHIFT, Key::I)],
        ),
        Shortcut::new(
            Do::Range(RangeEdit::GoToEnd),
            "Go to range end",
            PLAYBACK,
            &[(SHIFT, Key::O)],
        ),
        Shortcut::new(
            Do::Range(RangeEdit::Play),
            "Play range",
            PLAYBACK,
            &[(NONE, Key::Slash)],
        ),
        Shortcut::new(
            Do::Range(RangeEdit::SetStart),
            "Range start at playhead",
            RANGE,
            &[(NONE, Key::I)],
        ),
        Shortcut::new(
            Do::Range(RangeEdit::SetEnd),
            "Range end at playhead",
            RANGE,
            &[(NONE, Key::O)],
        ),
        Shortcut::new(
            Do::Range(RangeEdit::Clear),
            "Clear range",
            RANGE,
            &[(ALT, Key::X)],
        ),
        Shortcut::new(
            Do::Range(RangeEdit::AroundClip),
            "Range around clip",
            RANGE,
            &[(NONE, Key::X)],
        ),
        Shortcut::new(
            Do::GoToEdit(EditPoint::Previous),
            "Previous edit",
            PLAYBACK,
            &[(NONE, Key::ArrowUp)],
        ),
        Shortcut::new(
            Do::GoToEdit(EditPoint::Next),
            "Next edit",
            PLAYBACK,
            &[(NONE, Key::ArrowDown)],
        ),
        Shortcut::new(Do::ZoomIn, "Zoom in", VIEW, &[(CTRL, Key::Plus)]),
        Shortcut::new(Do::ZoomOut, "Zoom out", VIEW, &[(CTRL, Key::Minus)]),
        Shortcut::new(
            Do::ZoomToFit,
            "Fit timeline",
            VIEW,
            &[(SHIFT, Key::Z), (CTRL, Key::Num0)],
        ),
    ]
};

/// Снимает сочетания монтажа из текущего кадра.
///
/// Вызывающий уже проверил набор текста, модальные окна и меню. Каждая клавиша потребляется
/// здесь, поэтому не запустит второе действие у нижележащей панели.
pub fn collect_shortcuts(context: &Context, zone: EditorInputZone) -> Vec<EditorActionRequest> {
    let mut chords: Vec<(Modifiers, Key, EditorActionRequest)> = SHORTCUTS
        .iter()
        .filter(|shortcut| shortcut.scope.covers(zone))
        .flat_map(|shortcut| {
            shortcut
                .keys
                .iter()
                .map(|(modifiers, key)| (*modifiers, *key, shortcut.action))
        })
        .collect();
    // egui считает Ctrl+Shift+Z подходящим и для Ctrl+Z, поэтому точные сочетания идут первыми.
    chords.sort_by_key(|(modifiers, ..)| {
        std::cmp::Reverse(u8::from(modifiers.shift) + u8::from(modifiers.alt))
    });
    context.input_mut(|input| {
        input.events.iter_mut().for_each(restore_slash);
        let mut actions: Vec<EditorActionRequest> = chords
            .into_iter()
            .filter(|(modifiers, key, _)| input.consume_key(*modifiers, *key))
            .map(|(.., action)| action)
            .collect();
        if zone == EditorInputZone::Timeline {
            // Копирование и вставку оконная система присылает своими событиями вместо клавиш.
            let shift = input.modifiers.shift;
            input.events.retain(|event| {
                let action = match event {
                    Event::Copy => EditorActionRequest::CopySelection,
                    Event::Paste(_) if shift => EditorActionRequest::PasteAttributes,
                    Event::Paste(_) => EditorActionRequest::PasteAtPlayhead,
                    _ => return true,
                };
                // Одно нажатие могло прийти и клавишей, и событием окна.
                if !actions.contains(&action) {
                    actions.push(action);
                }
                false
            });
        }
        actions
    })
}

/// В русской и украинской раскладках клавиша `/` печатает точку, а с Shift — запятую. Команды
/// привязаны к месту клавиши, иначе вместо проигрывания отрезка сдвинулся бы клип.
fn restore_slash(event: &mut Event) {
    if let Event::Key {
        key: key @ (Key::Period | Key::Comma),
        physical_key: Some(Key::Slash),
        ..
    } = event
    {
        *key = Key::Slash;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(modifiers: Modifiers, key: Key, zone: EditorInputZone) -> Vec<EditorActionRequest> {
        let context = Context::default();
        let input = egui::RawInput {
            events: vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let mut actions = Vec::new();
        let mut output = context.run_ui(input, |ui| actions = collect_shortcuts(ui.ctx(), zone));
        output.textures_delta.clear();
        actions
    }

    /// Каждое сочетание таблицы вызывает своё действие и ровно одно.
    #[test]
    fn every_chord_triggers_only_its_own_action() {
        for shortcut in SHORTCUTS {
            for (modifiers, key) in shortcut.keys {
                assert_eq!(
                    pressed(*modifiers, *key, EditorInputZone::Timeline),
                    [shortcut.action],
                    "{}",
                    shortcut.hint()
                );
            }
        }
    }

    #[test]
    fn slash_plays_the_range_in_the_russian_layout_too() {
        let mut event = Event::Key {
            key: Key::Period,
            physical_key: Some(Key::Slash),
            pressed: true,
            repeat: false,
            modifiers: NONE,
        };
        restore_slash(&mut event);
        assert!(matches!(
            event,
            Event::Key {
                key: Key::Slash,
                ..
            }
        ));
        // Настоящая точка остаётся точкой.
        let mut dot = Event::Key {
            key: Key::Period,
            physical_key: Some(Key::Period),
            pressed: true,
            repeat: false,
            modifiers: NONE,
        };
        restore_slash(&mut dot);
        assert!(matches!(
            dot,
            Event::Key {
                key: Key::Period,
                ..
            }
        ));
    }

    #[test]
    fn editing_keys_stay_silent_outside_the_timeline() {
        assert!(pressed(NONE, Key::Delete, EditorInputZone::Preview).is_empty());
        assert!(pressed(NONE, Key::Space, EditorInputZone::None).is_empty());
        assert_eq!(
            pressed(CTRL, Key::S, EditorInputZone::None),
            [EditorActionRequest::SaveProject]
        );
    }
}
