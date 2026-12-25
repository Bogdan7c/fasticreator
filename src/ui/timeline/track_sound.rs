//! Ползунки сведения: как движение руки становится правкой дорожки или общего выхода.
//!
//! Ползунки в заголовке дорожки и в микшере — одни и те же: разница только в форме.
use super::{TimelineAction, clip_body::ClipVisuals};
use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::{
    ids::TrackId,
    project::{Project, Track, TrackKind, TrackState},
    sound_mix::{Balance, Volume},
    volume_scale::{UNITY_SHARE, share_of, volume_at, volume_text},
};
use crate::state::sound_drag::{FaderTarget, SoundDrag, SoundHand};
use crate::theme::{fonts, shape::SMALL_RADIUS};
use crate::ui::timeline::toolbar::report_control_accessibility;
use crate::widgets::control::{Availability, ControlState, Selection, focus_stroke};
use crate::widgets::fader::{FaderAxis, FaderSpec, arrow_steps, fader};
use crate::widgets::level_meter::MeterReading;
use egui::{Align2, Id, Rect, Response, Sense, Ui};

/// Монтаж на экране и тот, от которого считается протяжка.
#[derive(Clone, Copy)]
pub(super) struct SoundDocuments<'a> {
    pub(super) shown: &'a Project,
    pub(super) before_drag: &'a Project,
    pub(super) visuals: &'a dyn ClipVisuals,
}

/// Где стоит ползунок и как он назван.
pub(super) struct FaderPlace<'a> {
    pub(super) rect: Rect,
    pub(super) axis: FaderAxis,
    /// Панель, в которой он стоит: у заголовка и у микшера ползунки разные.
    pub(super) salt: &'static str,
    pub(super) label: &'a str,
    pub(super) level: Option<MeterReading>,
}

/// Имя дорожки, а у безымянной — её номер среди звуковых.
pub(super) fn sound_name(document: &Project, track: &Track) -> String {
    if !track.name().is_empty() {
        return track.name().to_owned();
    }
    let sounds = document.tracks().iter();
    let above = sounds
        .filter(|other| other.kind() == TrackKind::Audio)
        .take_while(|other| other.id() != track.id());
    format!("Audio {}", above.count() + 1)
}

pub(super) fn track_of(document: &Project, track: TrackId) -> Option<&Track> {
    document.tracks().iter().find(|known| known.id() == track)
}

fn volume_of(document: &Project, target: FaderTarget) -> Option<Volume> {
    match target {
        FaderTarget::Volume(track) => Some(track_of(document, track)?.mix().volume),
        FaderTarget::Master => Some(document.settings().audio().master()),
        FaderTarget::Balance(_) => None,
    }
}

/// Команда, которая ставит дорожке или общему выходу эту громкость.
pub(super) fn volume_command(
    document: &Project,
    target: FaderTarget,
    volume: Volume,
) -> Option<EditorCommand> {
    match target {
        FaderTarget::Volume(track) => Some(EditorCommand::SetTrackState {
            track,
            state: TrackState::Volume(volume),
        }),
        FaderTarget::Master => {
            let settings = document.project_settings();
            let audio = settings.audio().with_master(volume);
            Some(EditorCommand::SetProjectSettings {
                settings: settings.with_audio(audio),
            })
        }
        FaderTarget::Balance(_) => None,
    }
}

pub(super) fn show_volume(
    ui: &Ui,
    hand: &mut SoundHand,
    documents: SoundDocuments<'_>,
    target: FaderTarget,
    place: &FaderPlace<'_>,
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    let Some(shown) = volume_of(documents.shown, target) else {
        return;
    };
    let hint = format!(
        "{} dB\nDrag to change. Double-click for 0 dB.",
        volume_text(shown)
    );
    let spec = FaderSpec {
        id: Id::new((place.salt, target)),
        rect: place.rect,
        axis: place.axis,
        label: place.label,
        spoken: shown.db(),
        hint: &hint,
        share: share_of(shown),
        usual: UNITY_SHARE,
        level: place.level,
    };
    let response = fader(ui, &spec, config);
    let command = |volume| volume_command(documents.shown, target, volume);
    if response.double_clicked() && shown != Volume::UNITY {
        actions.extend(command(Volume::UNITY).map(|command| EditorAction::Command(command).into()));
    }
    let steps = arrow_steps(ui, &response);
    if steps != 0.0 {
        let next = Volume::from_db(shown.db() + steps * VOLUME_STEP_DB);
        actions.extend(command(next).map(|command| EditorAction::Command(command).into()));
    }
    let travel = follow_hand(ui, hand, target, place, &response, actions);
    if let Some((travel, before)) = travel.zip(volume_of(documents.before_drag, target)) {
        let next = if travel == 0.0 {
            before
        } else {
            volume_at(share_of(before) + travel)
        };
        if next != shown {
            actions.extend(command(next).map(|command| EditorAction::Preview(command).into()));
        }
    }
    if response.drag_stopped() {
        finish(hand, target, actions);
    }
}

/// На столько стрелка сдвигает выбранный ползунок: децибелы и проценты.
const VOLUME_STEP_DB: f64 = 1.0;
const BALANCE_STEP: f64 = 5.0;
/// Ближе этого к середине баланс встаёт ровно посередине.
const CENTER_PULL: f64 = 4.0;

pub(super) fn show_balance(
    ui: &Ui,
    hand: &mut SoundHand,
    documents: SoundDocuments<'_>,
    track: &Track,
    place: &FaderPlace<'_>,
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    let target = FaderTarget::Balance(track.id());
    let shown = track.mix().balance;
    let share = |balance: Balance| f32::from(balance.percent()) / 200.0 + 0.5;
    let hint = format!(
        "Balance: {}\nDrag to shift. Double-click to center.",
        balance_text(shown)
    );
    let spec = FaderSpec {
        id: Id::new((place.salt, target)),
        rect: place.rect,
        axis: place.axis,
        label: place.label,
        spoken: f64::from(shown.percent()),
        hint: &hint,
        share: share(shown),
        usual: share(Balance::CENTER),
        level: None,
    };
    let response = fader(ui, &spec, config);
    let command = |balance| EditorCommand::SetTrackState {
        track: track.id(),
        state: TrackState::Balance(balance),
    };
    if response.double_clicked() && shown != Balance::CENTER {
        actions.push(EditorAction::Command(command(Balance::CENTER)).into());
    }
    let steps = arrow_steps(ui, &response);
    if steps != 0.0 {
        let next = Balance::from_percent(f64::from(shown.percent()) + steps * BALANCE_STEP);
        actions.push(EditorAction::Command(command(next)).into());
    }
    let travel = follow_hand(ui, hand, target, place, &response, actions);
    let before = track_of(documents.before_drag, track.id()).map(|track| track.mix().balance);
    if let Some((travel, before)) = travel.zip(before) {
        let percent = f64::from(before.percent()) + f64::from(travel) * 200.0;
        let next = if travel == 0.0 {
            before
        } else if percent.abs() < CENTER_PULL {
            Balance::CENTER
        } else {
            Balance::from_percent(percent)
        };
        if next != shown {
            actions.push(EditorAction::Preview(command(next)).into());
        }
    }
    if response.drag_stopped() {
        finish(hand, target, actions);
    }
}

pub(super) fn balance_text(balance: Balance) -> String {
    match balance.percent() {
        0 => "center".to_owned(),
        percent if percent < 0 => format!("left {}%", -i16::from(percent)),
        percent => format!("right {percent}%"),
    }
}

/// Доля хода, на которую рука ушла от места нажатия. Начало протяжки открывает жест.
fn follow_hand(
    ui: &Ui,
    hand: &mut SoundHand,
    target: FaderTarget,
    place: &FaderPlace<'_>,
    response: &Response,
    actions: &mut Vec<TimelineAction>,
) -> Option<f32> {
    if response.drag_started()
        && let Some(pressed) = ui.input(|input| input.pointer.press_origin())
    {
        hand.hold(SoundDrag::Fader { target, pressed });
        actions.push(EditorAction::BeginGesture.into());
    }
    let pressed = hand.fader(target)?;
    let pointer = response.interact_pointer_pos()?;
    response
        .dragged()
        .then(|| place.axis.travel(place.rect, pressed, pointer))
}

/// Жест закрывает только тот ползунок, который его открыл: после Escape закрывать уже нечего.
fn finish(hand: &mut SoundHand, target: FaderTarget, actions: &mut Vec<TimelineAction>) {
    if hand.fader(target).is_some() {
        hand.release();
        actions.push(EditorAction::CommitGesture.into());
    }
}

/// Кнопка с буквой: соло или тишина. Включённая заметна издалека, потому что меняет всё,
/// что слышно.
pub(super) fn letter_button(
    ui: &Ui,
    (rect, id): (Rect, Id),
    letter: &str,
    selection: Selection,
    tooltip: &str,
    config: &AppConfig,
) -> bool {
    let theme = &config.theme;
    let response = ui.interact(rect, id, Sense::click());
    let state = ControlState::of(&response, selection, Availability::enabled());
    let painter = ui.painter();
    let (fill, ink) = if state.is_selected() {
        (theme.accent, theme.on_accent)
    } else if state.is_engaged() {
        (theme.surface_hover, theme.text_primary)
    } else {
        (theme.surface_raised, theme.text_secondary)
    };
    painter.rect(
        rect,
        SMALL_RADIUS,
        fill,
        focus_stroke(theme, state, 1.5),
        egui::StrokeKind::Inside,
    );
    let size = (rect.height() * 0.62).min(11.0);
    fonts::paint_strong(
        painter,
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        size,
        ink,
    );
    report_control_accessibility(&response, Availability::enabled(), tooltip);
    response.on_hover_text(tooltip).clicked()
}
