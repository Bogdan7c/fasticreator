//! Чем занята звуковая дорожка: значок в её заголовке и в микшере, а под ним меню.
//!
//! Программа догадывается сама. Ошиблась — занятие меняют здесь одним нажатием, тут же музыке
//! велят уступать речи.
use super::toolbar::report_control_accessibility;
use super::track_sound::{SoundDocuments, sound_name};
use super::{TimelineAction, track_effects};
use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::project::{Track, TrackState};
use crate::model::sound_care::{Ducking, RoleChoice, SoundRole};
use crate::theme::shape::SMALL_RADIUS;
use crate::widgets::control::{Availability, ControlState, Selection, focus_stroke};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::widgets::icons::{IconKind, draw_icon};
use crate::widgets::menu::{
    MENU_WIDTH, ROW_HEIGHT, menu_header, menu_marked_row, menu_separator, menu_switch_row,
};
use crate::widgets::number_field::{NumberEdit, NumberField, NumberSpec, NumberValue};
use crate::widgets::timeline_icons::{TimelineIconKind, draw_timeline_icon};
use egui::{
    Align, Color32, Id, Layout, Painter, Popup, PopupCloseBehavior, Rect, RichText, ScrollArea,
    Sense, Ui, Vec2,
};

/// Поле вокруг значка, в которое ещё попадает щелчок.
const REACH: f32 = 4.0;
/// Мельче приглушение на слух незаметно.
const SHALLOWEST_DB: f64 = 3.0;
/// Меню не занимает по высоте больше этой доли окна.
const LARGEST_SHARE: f32 = 0.6;
const DEPTH_WIDTH: f32 = 62.0;
const ROW_INSET: f32 = 8.0;

const fn role_name(role: SoundRole) -> &'static str {
    match role {
        SoundRole::Voice => "Voice",
        SoundRole::Music => "Music",
        SoundRole::Effects => "Sound effects",
    }
}

/// Пустая дорожка пока ничем не занята: у неё общий значок звука.
fn draw_role(painter: &Painter, rect: Rect, role: Option<SoundRole>, ink: Color32) {
    match role {
        Some(SoundRole::Voice) => draw_timeline_icon(painter, rect, TimelineIconKind::Mic, ink),
        Some(SoundRole::Effects) => draw_icon(painter, rect, IconKind::Effects, ink),
        Some(SoundRole::Music) | None => draw_icon(painter, rect, IconKind::Audio, ink),
    }
}

/// Значок занятия в `rect`. `place` отличает заголовок от микшера.
pub(super) fn show(
    ui: &Ui,
    (rect, place): (Rect, &'static str),
    documents: SoundDocuments<'_>,
    (track, ink): (&Track, Color32),
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    let theme = &config.theme;
    let role = documents.visuals.role(track.id());
    let ducks = track.mix().ducking.is_on();
    let area = rect.expand(REACH);
    let response = ui.interact(area, Id::new((place, track.id())), Sense::click());
    let state = ControlState::of(&response, Selection::of(ducks), Availability::enabled());
    let painter = ui.painter();
    if state.is_engaged() {
        painter.rect_filled(area, SMALL_RADIUS, theme.surface_hover);
    }
    painter.rect_stroke(
        area,
        SMALL_RADIUS,
        focus_stroke(theme, state, 1.5),
        egui::StrokeKind::Inside,
    );
    // Дорожка, которая уступает речи, помечена цветом: громкость на ней ведёт не только рука.
    let ink = if ducks { theme.accent } else { ink };
    draw_role(painter, rect, role, ink);
    let name = sound_name(documents.shown, track);
    let label = format!("{name} role");
    report_control_accessibility(&response, Availability::enabled(), &label);
    let what = role.map_or("Empty track", role_name);
    let hint = if ducks {
        format!("{what}, quieter under voice")
    } else {
        what.to_owned()
    };
    let response = response.on_hover_text(hint);
    Popup::menu(&response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|menu| {
            // С несколькими эффектами меню выше невысокого окна.
            let height = menu.ctx().content_rect().height() * LARGEST_SHARE;
            ScrollArea::vertical()
                .max_height(height)
                // Меню растёт вверх от значка: место под значком его не ограничивает.
                .min_scrolled_height(height)
                .show(menu, |menu| show_menu(menu, (track, role), config, actions));
        });
}

fn show_menu(
    menu: &mut Ui,
    (track, role): (&Track, Option<SoundRole>),
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    menu.set_min_width(MENU_WIDTH);
    menu.spacing_mut().item_spacing.y = 2.0;
    let mut set = |state: TrackState| {
        let track = track.id();
        actions.push(EditorAction::Command(EditorCommand::SetTrackState { track, state }).into());
    };
    menu_header(menu, "This track is", config);
    let chosen = track.mix().role;
    let guess = match (chosen, role) {
        // Что программа решила сама, видно, пока решает она.
        (RoleChoice::Guessed, Some(role)) => format!("Auto: {}", role_name(role).to_lowercase()),
        _ => "Auto".to_owned(),
    };
    if menu_marked_row(menu, &guess, chosen == RoleChoice::Guessed, config)
        .leads_to(&["track.set_role"])
        .clicked()
    {
        set(TrackState::Role(RoleChoice::Guessed));
    }
    for role in SoundRole::ALL {
        let choice = RoleChoice::Chosen(role);
        if menu_marked_row(menu, role_name(role), chosen == choice, config)
            .leads_to(&["track.set_role"])
            .clicked()
        {
            set(TrackState::Role(choice));
        }
    }
    menu_separator(menu, config);
    let ducking = track.mix().ducking;
    let switch = menu_switch_row(menu, "Quieter under voice", ducking.is_on(), config)
        .leads_to(&["track.set_ducking"]);
    if switch
        .on_hover_text("Goes down while someone speaks on a voice track and comes back after.")
        .clicked()
    {
        let next = if ducking.is_on() {
            Ducking::OFF
        } else {
            Ducking::USUAL
        };
        set(TrackState::Ducking(next));
    }
    if ducking.is_on() {
        deed::leading(menu, &["track.set_ducking"], |menu| {
            show_depth(menu, track, config, actions)
        });
    }
    menu_separator(menu, config);
    track_effects::show(menu, track, config, actions);
}

/// Насколько тише становится дорожка.
fn show_depth(menu: &mut Ui, track: &Track, config: &AppConfig, actions: &mut Vec<TimelineAction>) {
    let size = Vec2::new(menu.min_rect().width().max(MENU_WIDTH), ROW_HEIGHT);
    let field = menu
        .allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
            row.add_space(ROW_INSET);
            let label = RichText::new("Down by").size(12.5);
            row.label(label.color(config.theme.text_secondary));
            row.with_layout(Layout::right_to_left(Align::Center), |end| {
                end.add_space(ROW_INSET);
                let spec = NumberSpec::new("ducking-depth", "Quieter by, in dB")
                    .range(SHALLOWEST_DB..=Ducking::DEEPEST.db())
                    .suffix(" dB")
                    .width(DEPTH_WIDTH);
                let value = NumberValue::Single(track.mix().ducking.db());
                NumberField::new(spec, value, config).show(end, Availability::enabled())
            })
            .inner
        })
        .inner;
    if field.response.drag_started() {
        actions.push(EditorAction::BeginGesture.into());
    }
    if let NumberEdit::Changed(db) = field.edit {
        // Вне протяжки показанное сразу становится обычной правкой.
        let state = TrackState::Ducking(Ducking::from_db(db));
        let track = track.id();
        actions.push(EditorAction::Preview(EditorCommand::SetTrackState { track, state }).into());
    }
    if field.response.drag_stopped() {
        actions.push(EditorAction::CommitGesture.into());
    }
}
