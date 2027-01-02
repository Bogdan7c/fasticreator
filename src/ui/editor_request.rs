//! Запросы монтажа, общие для клавиатуры, кнопок и меню, и таблица их горячих клавиш.
//!
//! Панель называет намерение, исполняет его `app`. Сочетание, подсказка в справке и разбор
//! клавиатуры берутся из одной таблицы, поэтому разойтись не могут.

mod deeds;

use crate::model::project::{ClipEdge, SourceEdit};
use crate::state::player::ShuttleDirection;
use crate::state::timeline::TimelineTool;
use egui::{Context, Event, InputState, Key, Modifiers};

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
    /// Приготовить кадры отрезка впрок.
    Render,
}

/// Как сохранить графику.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateSave {
    New,
    /// Заменить файл шаблона, из которого графика пришла.
    NewEdition,
}

/// Каким копиям графики достанется новое издание шаблона.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateCopies {
    This,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorActionRequest {
    TogglePlayback,
    NewProject,
    SaveProject,
    SaveProjectAs,
    ImportMedia,
    ExportVideo,
    OpenProject,
    OpenSettings,
    /// Закрыть редактор: сначала вопросы об экспорте и несохранённых правках.
    Quit,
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
    CutSelection,
    PasteAtPlayhead,
    PasteAttributes,
    /// Только правки картинки: цвет и эффекты.
    PasteEffects,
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
    /// Начать запись голоса с места плейхеда или закончить её.
    RecordVoice,
    /// Показать или убрать линию скорости на клипах.
    ToggleSpeedLine,
    /// Разделить клип под курсором на участки с разной скоростью.
    AddSpeedPoint,
    /// Подвинуть клип между соседями, а с инструментом подрезки — материал внутри него.
    NudgeFrames(i32),
    /// Нарисовать впрок место, где что-то падает.
    PreparePhysics,
    /// Посчитать физику открытого монтажа и положить рядом с проектом: на другом компьютере она сыграет так же.
    KeepPhysics,
    ForgetKeptPhysics,
    /// То же, хотя она нужна и другой ветке.
    ForgetSharedPhysics,
    /// Привезти её от прежнего файла проекта.
    BringPhysics,
    /// Собрать выделенные клипы в один составной.
    CompoundSelection,
    BreakApartCompound,
    /// Собрать выделенные клипы в группу: каждый остаётся на своей дорожке.
    GroupSelection,
    UngroupSelection,
    /// Вырезать картинкой выделенного клипа тот, что под ним, или перестать.
    ToggleMaskBelow,
    /// Дать выделенному составному клипу собственное содержимое.
    MakeCompoundIndependent,
    OpenCompound,
    /// Выбрать выделенной графике другой файл.
    RelinkDrawing,
    /// Сохранить выделенную графику в свои шаблоны.
    SaveTemplate(TemplateSave),
    /// Взять новое издание шаблона, из которого пришла выделенная графика.
    UpdateFromTemplate(TemplateCopies),
    /// Открыть таблицу, по которой нарисована выделенная диаграмма.
    OpenChartTable,
    /// Вернуться из составного клипа на уровень выше.
    CloseCompound,
    MirrorSelection,
    RotateSelection,
    CropSelection,
    AddMarker,
    Range(RangeEdit),
    /// Показать отрезок таким, каким его отдаст экспорт, или вернуть обычный показ.
    CheckOriginals,
    GoToEdit(EditPoint),
    GoToStart,
    GoToEnd,
    StepFrames(i32),
    /// Клавиши J, K, L: перемотка назад, стоп, перемотка вперёд.
    Shuttle(ShuttleDirection),
    ZoomIn,
    ZoomOut,
    ZoomToFit,
}

/// Кому сейчас принадлежит клавиатура: от этого зависит, какие сочетания ещё действуют.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardOwner {
    /// Набора текста и окон с вопросами нет: действуют все сочетания.
    Editor,
    /// Курсор стоит в поле ввода: остаются только команды файла.
    TextField,
    /// Таблица закрывает таймлайн: правок монтажа нет, а ход показа, история и команды программы остаются. Удаление тоже: выбрать
    /// могли карточку библиотеки или маску на кадре.
    Table,
    /// Поверх монтажа открыто окно: остаётся только выход.
    Dialog,
}

impl EditorActionRequest {
    /// Действует ли сочетание при таком владельце клавиатуры.
    const fn works_under(self, owner: KeyboardOwner) -> bool {
        match owner {
            KeyboardOwner::Editor => true,
            KeyboardOwner::TextField => matches!(
                self,
                Self::NewProject
                    | Self::OpenProject
                    | Self::SaveProject
                    | Self::SaveProjectAs
                    | Self::ImportMedia
                    | Self::ExportVideo
                    | Self::Quit
            ),
            KeyboardOwner::Table => {
                self.works_under(KeyboardOwner::TextField)
                    || self.moves_playback()
                    || matches!(self, Self::Undo | Self::Redo | Self::OpenSettings)
                    || matches!(self, Self::DeleteSelection | Self::RippleDeleteSelection)
            }
            KeyboardOwner::Dialog => matches!(self, Self::Quit),
        }
    }

    /// Стирает ли действие выбранное. Такую клавишу окно читает в свой черёд (`app::keys_in_turn`).
    pub const fn erases_chosen(self) -> bool {
        matches!(
            self,
            Self::DeleteSelection | Self::RippleDeleteSelection | Self::CutSelection
        )
    }

    /// Двигает показ и ничего не правит.
    const fn moves_playback(self) -> bool {
        matches!(
            self,
            Self::TogglePlayback
                | Self::Shuttle(_)
                | Self::StepFrames(_)
                | Self::GoToEdit(_)
                | Self::GoToStart
                | Self::GoToEnd
                | Self::Range(RangeEdit::GoToStart | RangeEdit::GoToEnd | RangeEdit::Play)
        )
    }

    /// Выполняется ли действие снова и снова, пока клавишу держат.
    const fn follows_held_key(self) -> bool {
        matches!(
            self,
            Self::StepFrames(_)
                | Self::NudgeFrames(_)
                | Self::GoToEdit(_)
                | Self::Undo
                | Self::Redo
                | Self::ZoomIn
                | Self::ZoomOut
        )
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
    keys: &'static [(Modifiers, Key)],
}

impl Shortcut {
    const fn new(
        action: EditorActionRequest,
        label: &'static str,
        group: ShortcutGroup,
        keys: &'static [(Modifiers, Key)],
    ) -> Self {
        Self {
            action,
            label,
            group,
            keys,
        }
    }

    /// Сочетания для человека: `Ctrl+Shift+Z / Ctrl+Y`.
    pub fn hint(&self) -> String {
        self.chords().collect::<Vec<_>>().join(" / ")
    }

    /// Сочетания, какими их нажимают.
    #[cfg(test)]
    pub(crate) const fn keys(&self) -> &'static [(Modifiers, Key)] {
        self.keys
    }

    fn chords(&self) -> impl Iterator<Item = String> {
        self.keys.iter().map(|(modifiers, key)| {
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
    }
}

/// Главное сочетание действия: в строке меню запасным клавишам нет места.
pub fn main_chord_of(action: EditorActionRequest) -> Option<String> {
    let shortcut = SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.action == action)?;
    shortcut.chords().next()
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
const ALT_SHIFT: Modifiers = Modifiers::ALT.plus(Modifiers::SHIFT);
const CTRL_SHIFT: Modifiers = Modifiers::CTRL.plus(Modifiers::SHIFT);
const CTRL_ALT: Modifiers = Modifiers::CTRL.plus(Modifiers::ALT);

pub const SHORTCUTS: &[Shortcut] = {
    use EditorActionRequest as Do;
    const PROJECT: ShortcutGroup = ShortcutGroup::Project;
    const PLAYBACK: ShortcutGroup = ShortcutGroup::Playback;
    const EDITING: ShortcutGroup = ShortcutGroup::Editing;
    const TOOLS: ShortcutGroup = ShortcutGroup::Tools;
    const VIEW: ShortcutGroup = ShortcutGroup::View;
    &[
        Shortcut::new(Do::NewProject, "New project", PROJECT, &[(CTRL, Key::N)]),
        Shortcut::new(Do::ImportMedia, "Import media", PROJECT, &[(CTRL, Key::I)]),
        Shortcut::new(Do::ExportVideo, "Export video", PROJECT, &[(CTRL, Key::E)]),
        Shortcut::new(Do::SaveProject, "Save project", PROJECT, &[(CTRL, Key::S)]),
        Shortcut::new(
            Do::SaveProjectAs,
            "Save project as",
            PROJECT,
            &[(CTRL_SHIFT, Key::S)],
        ),
        Shortcut::new(Do::OpenProject, "Open project", PROJECT, &[(CTRL, Key::O)]),
        Shortcut::new(Do::OpenSettings, "Settings", PROJECT, &[(CTRL, Key::Comma)]),
        Shortcut::new(Do::Quit, "Quit", PROJECT, &[(CTRL, Key::Q)]),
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
            EDITING,
            &[(NONE, Key::E)],
        ),
        Shortcut::new(
            Do::PlaceSource(SourceEdit::Insert),
            "Insert at playhead",
            EDITING,
            &[(NONE, Key::W)],
        ),
        Shortcut::new(
            Do::PlaceSource(SourceEdit::Connect),
            "Connect above",
            EDITING,
            &[(NONE, Key::Q)],
        ),
        Shortcut::new(
            Do::PlaceSource(SourceEdit::Overwrite),
            "Overwrite at playhead",
            EDITING,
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
        Shortcut::new(Do::CutSelection, "Cut", EDITING, &[(CTRL, Key::X)]),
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
            Do::PasteEffects,
            "Paste effects",
            EDITING,
            &[(CTRL_ALT, Key::V)],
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
            &[(CTRL_SHIFT, Key::L)],
        ),
        Shortcut::new(Do::LinkSelection, "Link clips", EDITING, &[(CTRL, Key::L)]),
        Shortcut::new(
            Do::ToggleClipsEnabled,
            "Enable / disable clip",
            EDITING,
            &[(NONE, Key::V)],
        ),
        Shortcut::new(Do::FreezeFrame, "Freeze frame", EDITING, &[(ALT, Key::F)]),
        Shortcut::new(Do::GroupSelection, "Group", EDITING, &[(CTRL, Key::G)]),
        Shortcut::new(
            Do::UngroupSelection,
            "Ungroup",
            EDITING,
            &[(CTRL_SHIFT, Key::G)],
        ),
        Shortcut::new(
            Do::CompoundSelection,
            "New compound clip",
            EDITING,
            &[(ALT, Key::G)],
        ),
        Shortcut::new(
            Do::BreakApartCompound,
            "Break apart compound clip",
            EDITING,
            &[(ALT_SHIFT, Key::G)],
        ),
        Shortcut::new(
            Do::OpenCompound,
            "Open compound clip",
            EDITING,
            &[(ALT, Key::ArrowDown)],
        ),
        Shortcut::new(
            Do::CloseCompound,
            "Leave compound clip",
            EDITING,
            &[(ALT, Key::ArrowUp)],
        ),
        Shortcut::new(
            Do::ReverseSelection,
            "Play clip backward",
            EDITING,
            &[(CTRL, Key::R)],
        ),
        Shortcut::new(Do::RecordVoice, "Record voice", PLAYBACK, &[(NONE, Key::R)]),
        Shortcut::new(
            Do::ToggleSpeedLine,
            "Speed line",
            EDITING,
            &[(CTRL, Key::T)],
        ),
        Shortcut::new(
            Do::AddSpeedPoint,
            "Add speed point at playhead",
            EDITING,
            &[(SHIFT, Key::B)],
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
            Do::Range(RangeEdit::Render),
            "Render range",
            PLAYBACK,
            &[(CTRL, Key::Slash)],
        ),
        Shortcut::new(
            Do::CheckOriginals,
            "Check from originals",
            PLAYBACK,
            &[(ALT, Key::Slash)],
        ),
        Shortcut::new(
            Do::Range(RangeEdit::SetStart),
            "Range start at playhead",
            EDITING,
            &[(NONE, Key::I)],
        ),
        Shortcut::new(
            Do::Range(RangeEdit::SetEnd),
            "Range end at playhead",
            EDITING,
            &[(NONE, Key::O)],
        ),
        Shortcut::new(
            Do::Range(RangeEdit::Clear),
            "Clear range",
            EDITING,
            &[(ALT, Key::X)],
        ),
        Shortcut::new(
            Do::Range(RangeEdit::AroundClip),
            "Range around clip",
            EDITING,
            &[(NONE, Key::X)],
        ),
        Shortcut::new(
            Do::GoToStart,
            "Go to beginning",
            PLAYBACK,
            &[(NONE, Key::Home)],
        ),
        Shortcut::new(Do::GoToEnd, "Go to end", PLAYBACK, &[(NONE, Key::End)]),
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
        Shortcut::new(
            Do::ZoomIn,
            "Zoom in",
            VIEW,
            // Плюс на основной клавиатуре без Shift — это знак «равно».
            &[(CTRL, Key::Plus), (CTRL, Key::Equals)],
        ),
        Shortcut::new(Do::ZoomOut, "Zoom out", VIEW, &[(CTRL, Key::Minus)]),
        Shortcut::new(
            Do::ZoomToFit,
            "Fit timeline",
            VIEW,
            &[(SHIFT, Key::Z), (CTRL, Key::Num0)],
        ),
    ]
};

/// Сколько раз выполнить действие в этом кадре. За один медленный кадр клавиша успевает
/// сработать несколько раз, и ни один шаг теряться не должен.
///
/// Повторы удерживаемой клавиши идут только туда, где это движение: по кадрам, склейкам,
/// истории, масштабу. Иначе задержавшийся палец размножил бы клип или мигал бы паузой.
fn take_presses(
    input: &mut InputState,
    modifiers: Modifiers,
    key: Key,
    action: EditorActionRequest,
) -> usize {
    let mut presses = 0;
    input.events.retain(|event| match event {
        Event::Key {
            key: pressed_key,
            modifiers: pressed_modifiers,
            pressed: true,
            repeat,
            ..
        } if *pressed_key == key && pressed_modifiers.matches_logically(modifiers) => {
            presses += usize::from(!repeat || action.follows_held_key());
            false
        }
        _ => true,
    });
    presses
}

/// Стирает ли это нажатие выбранное: сочетание из таблицы или «вырезать», которое оконная система присылает своим событием.
pub fn erases_chosen(event: &Event) -> bool {
    let Event::Key {
        key,
        modifiers,
        pressed: true,
        ..
    } = event
    else {
        return matches!(event, Event::Cut);
    };
    let erasing = SHORTCUTS
        .iter()
        .filter(|known| known.action.erases_chosen());
    let mut chords = erasing.flat_map(|known| known.keys);
    chords.any(|(needed, own)| own == key && modifiers.matches_logically(*needed))
}

/// Снимает сочетания монтажа из текущего кадра.
///
/// Клавиши работают по всему окну: где бы ни был последний щелчок, пробел играет, а Ctrl+B
/// режет. Каждая клавиша потребляется здесь, поэтому не запустит второе действие у
/// нижележащей панели. Чужие клавиши остаются тому, кто сейчас владеет клавиатурой.
pub fn collect_shortcuts(context: &Context, owner: KeyboardOwner) -> Vec<EditorActionRequest> {
    let mut chords: Vec<(Modifiers, Key, EditorActionRequest)> = SHORTCUTS
        .iter()
        .filter(|shortcut| shortcut.action.works_under(owner))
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
            .flat_map(|(modifiers, key, action)| {
                std::iter::repeat_n(action, take_presses(input, modifiers, key, action))
            })
            .collect();
        if owner != KeyboardOwner::Editor {
            return actions;
        }
        // Копирование и вставку оконная система присылает своими событиями вместо клавиш.
        let shift = input.modifiers.shift;
        input.events.retain(|event| {
            let action = match event {
                Event::Copy => EditorActionRequest::CopySelection,
                Event::Cut => EditorActionRequest::CutSelection,
                Event::Paste(_) if input.modifiers.alt => EditorActionRequest::PasteEffects,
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

    fn pressed(modifiers: Modifiers, key: Key) -> Vec<EditorActionRequest> {
        let press = |pressed| key_event(modifiers, key, pressed);
        one_frame(vec![press(true), press(false)])
    }

    fn key_event(modifiers: Modifiers, key: Key, pressed: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            // Повторы egui отмечает сам: клавиша пришла нажатой, хотя её не отпускали.
            repeat: false,
            modifiers,
        }
    }

    fn one_frame(events: Vec<Event>) -> Vec<EditorActionRequest> {
        one_frame_of(KeyboardOwner::Editor, events)
    }

    fn one_frame_of(owner: KeyboardOwner, events: Vec<Event>) -> Vec<EditorActionRequest> {
        let context = Context::default();
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let mut output = context.run_ui(input, |ui| actions = collect_shortcuts(ui.ctx(), owner));
        output.textures_delta.clear();
        actions
    }

    /// Каждое сочетание таблицы вызывает своё действие и ровно одно.
    #[test]
    fn every_chord_triggers_only_its_own_action() {
        for shortcut in SHORTCUTS {
            for (modifiers, key) in shortcut.keys {
                assert_eq!(
                    pressed(*modifiers, *key),
                    [shortcut.action],
                    "{}",
                    shortcut.hint()
                );
            }
        }
    }

    /// Набор текста и открытое окно не теряют команд файла и выхода, но монтаж не трогают.
    #[test]
    fn typing_and_dialogs_leave_only_safe_shortcuts() {
        use EditorActionRequest as Do;
        let events = || {
            vec![
                key_event(CTRL, Key::S, true),
                key_event(CTRL, Key::Q, true),
                key_event(CTRL, Key::Z, true),
                key_event(NONE, Key::Delete, true),
                Event::Paste("text".into()),
            ]
        };
        assert_eq!(
            one_frame_of(KeyboardOwner::TextField, events()),
            [Do::SaveProject, Do::Quit]
        );
        assert_eq!(one_frame_of(KeyboardOwner::Dialog, events()), [Do::Quit]);
    }

    /// За медленный кадр приходит несколько нажатий: каждое — отдельный шаг.
    #[test]
    fn every_press_of_a_slow_frame_counts() {
        let tap = |key| [key_event(NONE, key, true), key_event(NONE, key, false)];
        let steps = one_frame([tap(Key::ArrowRight), tap(Key::ArrowRight)].concat());
        assert_eq!(steps, [EditorActionRequest::StepFrames(1); 2]);
    }

    /// Пока клавишу держат, курсор идёт, а пауза не мигает.
    #[test]
    fn a_held_key_repeats_movement_only() {
        let hold = |key| one_frame(vec![key_event(NONE, key, true); 3]);
        assert_eq!(
            hold(Key::ArrowRight),
            [EditorActionRequest::StepFrames(1); 3]
        );
        assert_eq!(hold(Key::Space).len(), 1);
        assert_eq!(hold(Key::Delete), [EditorActionRequest::DeleteSelection]);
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
}
