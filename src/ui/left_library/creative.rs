//! Отрисовка отдельных creative providers левой панели.
//!
//! Здесь нет document mutations: entry превращается в `LibraryAction`, а app проверяет target
//! и отправляет `EditorCommand` владельцу документа. Поэтому кнопка никогда не сообщает
//! «Applied successfully», пока renderer в проекте отсутствует.

use eframe::egui::Ui;

use crate::config::AppConfig;
use crate::library::{
    CreativeEntry, DEFAULT_TRANSITION_DURATION, ProviderCapabilities, ProviderStatus, catalog,
};
use crate::model::project::{ClipContent, Project};
use crate::state::UiState;
use crate::ui::left_library::LibraryAction;
use crate::widgets::chrome::cyan_button_with;
use crate::widgets::control::Availability;
use crate::widgets::icons::IconKind;

/// Рисуем provider текущей вкладки. Media/Audio возвращают `false` после header и рисуются cards.rs.
pub(super) fn show(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    document: &Project,
    actions: &mut Vec<LibraryAction>,
) -> bool {
    let catalog =
        catalog(state.library.tab).expect("каждая вкладка имеет отдельный provider contract");
    ui.colored_label(config.theme.text_primary, catalog.provider_label);
    ui.add_space(4.0);
    provider_capabilities(ui, config, catalog.capabilities);
    ui.add_space(8.0);
    match catalog.status {
        ProviderStatus::Loading => {
            ui.colored_label(config.theme.text_secondary, "Provider is loading…");
        }
        ProviderStatus::Empty => {
            ui.colored_label(
                config.theme.text_secondary,
                "This provider has no built-in items.",
            );
        }
        ProviderStatus::Error { reason } => {
            ui.colored_label(config.theme.conflict, format!("Provider error: {reason}"));
        }
        ProviderStatus::Unavailable { reason } => {
            ui.colored_label(
                config.theme.text_disabled,
                format!("Provider unavailable: {reason}"),
            );
        }
        ProviderStatus::Ready => {
            // Только готовый Media/Audio provider переходит к project-source cards. Если позже
            // сам provider ждёт ответ или недоступен, эта же панель показывает его статус выше,
            // а не притворяется пустой библиотекой.
            if state.library.tab.shows_sources() {
                return false;
            }
            for entry in catalog.entries {
                let availability = availability_for(*entry, state, document);
                let response =
                    cyan_button_with(ui, icon_for(*entry), entry.label(), availability, config);
                if response.clicked() {
                    push_action(*entry, actions);
                }
                ui.colored_label(config.theme.text_secondary, entry.detail());
                ui.add_space(6.0);
            }
            if matches!(state.library.tab, crate::library::LibraryTab::Transitions) {
                show_selected_transition(ui, state, config, document, actions);
            }
        }
    }
    true
}

/// Показать сохранённый transition выбранной boundary и дать править duration или удалить его.
fn show_selected_transition(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    document: &Project,
    actions: &mut Vec<LibraryAction>,
) {
    let selected = state.selection().clips();
    if selected.len() != 2 {
        return;
    }
    let Ok((outgoing, incoming)) = document.transition_boundary_for(selected[0], selected[1])
    else {
        return;
    };
    let Some(transition) = document
        .transitions()
        .iter()
        .find(|item| item.outgoing() == outgoing && item.incoming() == incoming)
    else {
        return;
    };
    ui.add_space(8.0);
    ui.colored_label(
        config.theme.text_primary,
        format!(
            "Saved {} · {:.2}s · {}",
            transition.kind().label(),
            transition.duration().as_secs_f64(),
            match transition.kind().render_support() {
                crate::model::creative::EffectRenderSupport::SyntheticPreview =>
                    "synthetic preview",
                crate::model::creative::EffectRenderSupport::Unavailable => "renderer unavailable",
            }
        ),
    );
    ui.horizontal(|row| {
        let decrease = crate::model::time::Time::from_ticks(
            transition
                .duration()
                .ticks()
                .saturating_sub(DEFAULT_TRANSITION_DURATION.ticks())
                .max(1),
        );
        if cyan_button_with(
            row,
            IconKind::StepBack,
            "Shorter",
            Availability::enabled(),
            config,
        )
        .clicked()
        {
            actions.push(LibraryAction::SetTransitionDuration {
                transition: transition.id(),
                duration: decrease,
            });
        }
        let increase = crate::model::time::Time::from_ticks(
            transition
                .duration()
                .ticks()
                .saturating_add(DEFAULT_TRANSITION_DURATION.ticks()),
        );
        if cyan_button_with(
            row,
            IconKind::StepForward,
            "Longer",
            Availability::enabled(),
            config,
        )
        .clicked()
        {
            actions.push(LibraryAction::SetTransitionDuration {
                transition: transition.id(),
                duration: increase,
            });
        }
        if cyan_button_with(
            row,
            IconKind::Trash,
            "Remove",
            Availability::enabled(),
            config,
        )
        .clicked()
        {
            actions.push(LibraryAction::RemoveTransition {
                transition: transition.id(),
            });
        }
    });
}

fn provider_capabilities(ui: &mut Ui, config: &AppConfig, capabilities: ProviderCapabilities) {
    // Список строится из capability contract, а не из названия вкладки: новый provider не сможет
    // случайно получить чужое обещание «create» или «renderer applied».
    let mut operations = Vec::new();
    if capabilities.can_create_text {
        operations.push("create text");
    }
    if capabilities.can_add_effect {
        operations.push("add saved effect");
    }
    if capabilities.can_add_transition {
        operations.push("add saved transition");
    }
    let operation_text = if operations.is_empty() {
        "browse project data only".to_owned()
    } else {
        operations.join(", ")
    };
    let execution_text = if capabilities.synthetic_preview_only {
        "synthetic preview only; renderer unavailable"
    } else {
        "document editing only; no external catalog or ML provider"
    };
    let text = format!("Capabilities: {operation_text}; {execution_text}.");
    ui.colored_label(config.theme.text_secondary, text);
}

fn availability_for(entry: CreativeEntry, state: &UiState, document: &Project) -> Availability {
    match entry {
        CreativeEntry::ManualText
        | CreativeEntry::ManualSubtitle
        | CreativeEntry::AutoCaptionMock => Availability::enabled(),
        CreativeEntry::TestTint | CreativeEntry::TestMonochrome | CreativeEntry::TestVignette => {
            let Some(clip) = state.selection().primary().and_then(|id| document.clip(id)) else {
                return Availability::disabled("Select one visual clip before adding an effect.");
            };
            let visual = matches!(clip.content(), ClipContent::Text { .. })
                || matches!(clip.content(), ClipContent::Media(_))
                    && clip.stream() == crate::model::media::MediaKind::Video;
            if visual {
                Availability::enabled()
            } else {
                Availability::disabled("The selected audio clip has no visual effect capability.")
            }
        }
        CreativeEntry::TestCrossfade => {
            if state.selection().clips().len() == 2 {
                Availability::enabled()
            } else {
                Availability::disabled("Select exactly two adjacent clips for a transition.")
            }
        }
    }
}

fn icon_for(entry: CreativeEntry) -> IconKind {
    match entry {
        CreativeEntry::ManualText => IconKind::Text,
        CreativeEntry::ManualSubtitle | CreativeEntry::AutoCaptionMock => IconKind::Captions,
        CreativeEntry::TestTint => IconKind::Effects,
        CreativeEntry::TestMonochrome | CreativeEntry::TestVignette => IconKind::Filters,
        CreativeEntry::TestCrossfade => IconKind::Transitions,
    }
}

fn push_action(entry: CreativeEntry, actions: &mut Vec<LibraryAction>) {
    match entry {
        CreativeEntry::ManualText => actions.push(LibraryAction::CreateManualText),
        CreativeEntry::ManualSubtitle => actions.push(LibraryAction::CreateManualSubtitle),
        CreativeEntry::AutoCaptionMock => actions.push(LibraryAction::CreateAutoCaptionMock),
        CreativeEntry::TestTint | CreativeEntry::TestMonochrome | CreativeEntry::TestVignette => {
            actions.push(LibraryAction::AddClipEffect {
                kind: entry
                    .effect_kind()
                    .expect("effect entry defines a typed kind"),
            });
        }
        CreativeEntry::TestCrossfade => actions.push(LibraryAction::AddTransition {
            kind: entry
                .transition_kind()
                .expect("transition entry defines a typed kind"),
        }),
    }
}
