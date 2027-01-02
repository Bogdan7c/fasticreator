//! Контекстный инспектор свойств выбранных клипов.
//!
//! Панель получает только read-only `Project` и выделение UI. `selection_view` вычисляет
//! capabilities и mixed values, `sections` рисует только уместные контролы, а возвращённые
//! действия исполняет `EditorApp` через `EditorController`.

/// Наборы настроек эффектов.
mod animate;
mod applies_to;
mod beside;
/// Режим наложения с показом по наведению.
mod blend;
mod chart;
mod color_button;
mod color_tools;
mod columns;
mod compound;
mod copies;
mod ear_rows;
mod effect_list;
mod effect_presets;
mod enhance;
/// Сведения о клипе и файле.
mod info;
mod instrument;
mod kept_physics;
mod keys;
mod knob_owner;
mod knobs;
mod lead;
mod live_preview;
mod lut;
mod masks;
mod matte;
mod matter;
mod motion_blur;
mod narrowed_row;
mod network;
mod object_fixes;
mod object_mask;
/// Открытая коррекция для руки на кадре.
mod open_correction;
/// Ручки графики снаружи: значения копии и список внутри.
mod outside;
mod own_look;
mod particle_meeting;
mod particles;
mod physics;
mod pins;
mod place;
mod record;
mod rows;
mod sections;
mod shape;
/// Ручки-кривые, градиенты и сетки.
mod shape_knobs;
mod source_color;
mod spread;
mod steadiness;
mod tabs;
mod template;
mod timing;
mod titles;
mod tool_pages;
mod transitions;
mod voice;
mod wheels;
mod zones;
// Титры, эффекты и переходы.
mod creative;
mod family;
mod follow;
mod former;
/// Формула на ручке.
mod formula;
mod frame_fit;
mod graphic;
mod grips;
mod selection_view;
mod speed_presets;
mod tracks;

pub(crate) use applies_to::effect_removal;
pub use effect_list::EffectListRequest;
pub use effect_presets::PresetRequest;
pub use live_preview::{LivePreview, OtherVariant};
pub use masks::MaskRequest;
pub(super) use open_correction::{OpenCorrection, with_open_correction};
pub use spread::SpreadRequest;
pub use titles::{FontTarget, TitleRequest};

use crate::model::knowledge::KnownProject;
use crate::widgets::deed;
use egui::Ui;

use crate::model::copies::ZoneNumber;
use crate::model::simulation::ForceNumber;

/// Что инспектор просит сделать за кадр.
#[derive(Debug, Default)]
pub struct InspectorOutcome {
    pub actions: Vec<EditorAction>,
    /// Клип, который пора выбрать.
    pub select: Option<ClipId>,
    /// Куда поставить курсор: к соседнему ключу.
    pub seek: Option<Time>,
    pub mask: Option<MaskRequest>,
    /// Нажали на настройки открытой маски: дальше Delete относится к ней.
    pub touches_mask: bool,
    /// Что сказать человеку.
    pub notice: Option<&'static str>,
    pub title: Option<TitleRequest>,
    /// Что просят сделать с эффектом, кроме правки ручек.
    pub effect: Option<(EffectSubject, EffectAction)>,
    pub effect_list: Option<EffectListRequest>,
    /// Что положить из меню Animate на выделенные.
    pub spread: Option<SpreadRequest>,
    /// Что сделать с набором настроек эффекта.
    pub preset: Option<PresetRequest>,
    /// Правка под мышью: её видно в просмотре до щелчка.
    pub preview: Option<LivePreview>,
    /// Видны ли в инспекторе плитки эффектов.
    pub shows_effect_tiles: bool,
    /// Отрезок, который нужно проиграть: показать анимацию титра.
    pub play: Option<TimeRange>,
    /// Действие, общее с меню и клавиатурой.
    pub request: Option<EditorActionRequest>,
    pub hand: Option<HandRequest>,
    pub pivot: Option<PivotRequest>,
    pub pins: Option<PinRequest>,
    /// Открыть эту зону копий.
    pub zone: Option<(ClipId, ZoneNumber)>,
    /// Какую силу частиц открыть.
    pub force: Option<(ClipId, ForceNumber)>,
    /// Выбрать на диске картинку для частиц этого клипа.
    pub particle_file: Option<ClipId>,
    /// Взвести запись движения рукой или настроить её.
    pub recording: Option<RecordRequest>,
    pub track: Option<TrackRequest>,
    /// Прибор для ручки, которую начали крутить.
    pub scope: Option<ScopeKind>,
    /// Что здесь нарисовано открытым: правка, маска, булавка, зона, сила, предмет.
    pub in_sight: Vec<LastChoice>,
}

/// Что сделать со слежением за предметом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackRequest {
    /// Обвести предмет рамкой на кадре.
    Draw(TrackFor),
    /// Показать на кадре рамку и путь предмета.
    Open(ObjectId),
    /// Показать предмет и дать поправить его рамку.
    Fix(ObjectId),
    /// Показать предмет и дать поставить углы его плоской поверхности.
    Fit(ObjectId),
    /// Положить клип на поверхность, за которой он едет.
    Lay(ClipId, Laying),
    /// Показать следующее место, где трекер сомневался или потерял предмет.
    NextTrouble(ObjectId),
    /// Починить путь открытого предмета там, где стоит плеер.
    Repair(RepairWay),
    /// Найти весь путь заново, по видео, которое стоит теперь.
    TrackAgain(ObjectId),
    Close,
    /// Прекратить поиск с этим номером.
    Cancel(u64),
    /// Искать то же самое в том видео, которое стоит теперь.
    SearchAnyway(u64),
    /// Скачать нейросеть, которая помогает искать.
    FetchNetwork,
    StopFetching,
}

/// Что сделать с плохим куском пути.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairWay {
    /// Искать заново от рамки на экране.
    Track,
    /// Провести ровно между хорошими местами вокруг.
    Glide,
    /// Считать, что предмета здесь не видно.
    Hide,
}

/// Показать на кадре точку, вокруг которой вертится клип, или убрать её.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinRequest {
    /// Прикалывать картинку этого клипа.
    Open(ClipId),
    /// Показать булавку на кадре; `None` — снять выбор.
    Choose {
        clip: ClipId,
        pin: Option<PinNumber>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PivotRequest {
    Show(ClipId),
    Hide,
}

/// Что сделать с рукой на кадре.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandRequest {
    TakeOut,
    PutAway,
}

use crate::config::AppConfig;
use crate::editor::EditorAction;
use crate::model::ids::{ClipId, ObjectId};
use crate::model::pins::PinNumber;
use crate::model::project::{ClipContent, GapPolicy, Laying, LinkPolicy, Project, TrackFor};
use crate::model::time::{Time, TimeRange};
use crate::state::UiState;
use crate::state::effect_note::{EffectAction, EffectSubject};
use crate::state::last_choice::LastChoice;
use crate::state::recording::RecordRequest;
use crate::ui::editor_request::EditorActionRequest;
use crate::widgets::control::Selection;
use crate::workspace::scopes::ScopeKind;
use effect_catalog::EffectTarget;
use std::iter;

/// Вид содержимого инспектора. У разных видов разный набор ручек, поэтому прокрутка у каждого своя:
/// после видео титр открывается с поля текста, а соседние видео листаются на одной и той же ручке.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum InspectorPage {
    Empty,
    Transition,
    Media,
    Text,
    Shape,
    Particles,
    Group,
    Force,
    Matter,
    Layer,
}

/// Выделенное, как его зовёт язык: о нём всё, что стоит в инспекторе.
pub(in crate::ui) fn subjects_of(state: &UiState) -> Vec<protocol::ObjectId> {
    use protocol::ObjectId as Name;
    let selection = state.selection();
    let transition = selection.transition();
    let transition = transition.map(|own| Name::Transition(own.value()));
    let clips = selection.clips().iter();
    let clips = clips.map(|own| Name::Clip(own.value()));
    clips.chain(transition).collect()
}

fn page(state: &UiState, project: &Project) -> InspectorPage {
    if state.selection().transition().is_some() {
        return InspectorPage::Transition;
    }
    let mut clips = state.selection().clips().iter();
    let content = clips
        .find_map(|clip| project.clip(*clip))
        .map(|clip| clip.content());
    match content {
        None => InspectorPage::Empty,
        // У инструмента та же страница, что у звукового файла: сверху — он сам, ниже громкость, края и эффекты.
        Some(ClipContent::Media(_) | ClipContent::Compound(_) | ClipContent::Instrument(_)) => {
            InspectorPage::Media
        }
        Some(ClipContent::Text { .. }) => InspectorPage::Text,
        Some(ClipContent::Shape(_)) => InspectorPage::Shape,
        Some(ClipContent::Simulation(_)) => InspectorPage::Particles,
        Some(ClipContent::Group { .. }) => InspectorPage::Group,
        Some(ClipContent::Force) => InspectorPage::Force,
        Some(ClipContent::Matter) => InspectorPage::Matter,
        Some(ClipContent::Adjustment) => InspectorPage::Layer,
    }
}

/// Нарисовать инспектор для всего актуального selection, не выдавая панели изменяемый документ.
/// Открывает вкладку по её слову: `video`.
pub fn open_tab(context: &egui::Context, section: &str) {
    tabs::open(context, section);
}

pub fn show(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    project: &KnownProject<'_>,
    before_drag: &Project,
) -> InspectorOutcome {
    // Read-only view пересобирается на каждый кадр из ID, поэтому не держит stale ссылки.
    // В самом конце монтажа на экране последний кадр: правится он.
    let at = project.shown_time(state.player.playhead());
    let links = LinkPolicy::of(state.timeline.linked_tracks);
    let selection =
        selection_view::InspectorSelection::from_project(*project, state.selection(), at)
            .with_path_tools(state.canvas.new_point_bend, state.canvas.pivot_subject())
            .with_document_before_drag(before_drag)
            .with_policies(GapPolicy::of_magnet(state.timeline.main_magnet), links)
            .with_curves(&state.curves)
            .with_sound(&state.motion_sound)
            .with_recording(&state.recording)
            .with_narrowed(state.effect_choice.narrowed(state.selection()));
    // Секции возвращают намерения, а не меняют Project во время рисования.
    let transitions = transitions::TransitionContext {
        document: project,
        selected: state.selection().transition(),
        links,
    };
    let masks = masks::MaskPanel {
        tool: &state.mask_tool,
        pins: &state.pin_tool,
        zones: &state.zones,
        particles: &state.particles,
        cutouts: &state.cutouts,
        frame: project.settings().frame_size(),
        tracks: tracks::TrackPanel {
            tool: &state.track_tool,
            document: project,
        },
    };
    let added = state.added_effect();
    let name = compound::finish_abandoned_name(ui, &selection, project);
    let titles = titles::TitlePanel {
        tool: &state.title_tool,
        styles: &state.title_styles,
        count_length: state.motion_length.unwrap_or(state.count_length),
    };
    let tracks = tracks::TrackPanel {
        tool: &state.track_tool,
        document: project,
    };
    // Раздел с именем стоит на вкладке картинки: звук, выделенный вместе с ней, его не закрывает.
    let picture = selection.part(EffectTarget::Picture);
    let object_name = tracks::finish_abandoned_name(ui, &picture, tracks);
    let panels = sections::ToolPanels {
        tiles: &state.effect_tiles,
        motion_length: state.motion_length,
        keep: state.canvas.formats.keep_care(),
        motion_sound: &state.motion_sound,
        tracks,
        masks,
        titles,
        cleaning: &state.voice_cleaning,
        steady: &state.steady,
        steady_edges: state.steady_edges,
        smooth_frames: state.smooth_frames,
        enhance: state.enhance,
        kept_physics: &state.kept_physics,
        drawing_problems: &state.drawing_problems,
        templates: &state.library.templates,
        effects: &state.effects,
        effect_notes: &state.effect_notes,
        effect_presets: &state.effect_presets,
        effect_choice: &state.effect_choice,
        color_hand: Selection::of(state.color_hand.is_out()),
    };
    let returning = formula::banner(ui, config, project);
    let whom = iter::once_with(|| subjects_of(state)).flatten();
    let mut outcome = deed::about(ui, whom, |ui| {
        let page = page(state, project);
        sections::show(ui, config, page, &selection, transitions, panels, added)
    });
    outcome.select = outcome.select.or(returning);
    outcome.actions.extend(name.into_iter().chain(object_name));
    outcome
}
