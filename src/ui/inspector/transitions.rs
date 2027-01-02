//! Переход в инспекторе: вид, длина и ручки. Ручки рисует [`super::knobs`] — переход такой же
//! эффект каталога, как те, что лежат на клипах.
use super::{
    creative::{EffectTools, show_effect_menu, show_notes, small_button},
    effect_presets::PresetMenu,
    knob_owner::KnobOwner,
    knobs::{self, KnobPanel},
    live_preview::LivePreview,
    rows::{Edits, Home, NumberRowSpec, TypedRange, label_column, number_row, section_header},
    selection_view::{InspectorSelection, PropertyValue, TRACK_LOCKED_REASON},
};
use crate::widgets::deed;
use crate::{
    config::AppConfig,
    editor::{
        EditorCommand,
        transition_edit::{longest_transition, remove_transition, resize_transition},
    },
    effect_library::EffectLibrary,
    library::DEFAULT_TRANSITION_DURATION,
    model::{
        creative::{EffectKind, Joint, Transition},
        effects::EffectTarget,
        ids::{ClipId, TransitionId},
        project::{LinkPolicy, Project, Track},
        time::Time,
    },
    widgets::{chrome::SliderScale, control::Availability, icons::IconKind, menu::menu_marked_row},
};
use egui::{Popup, Ui, WidgetInfo, WidgetType};

/// Самый длинный переход, который предлагает ползунок.
const MAX_TRANSITION_SECONDS: f64 = 5.0;
const TRANSITION_IN: &str = "Transition in";
const TRANSITION_OUT: &str = "Transition out";

/// Что нужно знать о переходах, чтобы их править: они принадлежат паре клипов, а не одному.
#[derive(Clone, Copy)]
pub(super) struct TransitionContext<'a> {
    pub document: &'a Project,
    /// Переход, выделенный на таймлайне вместо клипов.
    pub selected: Option<TransitionId>,
    pub links: LinkPolicy,
}

impl<'a> TransitionContext<'a> {
    pub fn selected_transition(self) -> Option<&'a Transition> {
        let selected = self.selected?;
        let mut transitions = self.document.transitions().iter();
        transitions.find(|item| item.id() == selected)
    }

    /// У звука переход — это плавная смена громкости: вида и ручек у неё нет.
    fn has_picture(self, transition: &Transition) -> bool {
        let mut clips = transition.joint().clips();
        let clip = clips.next().and_then(|clip| self.document.clip(clip));
        clip.is_some_and(|clip| clip.accepts_effects_on(EffectTarget::Picture))
    }
}

/// Свойства перехода, выделенного на таймлайне.
pub(super) fn show_selected(
    ui: &mut Ui,
    config: &AppConfig,
    context: TransitionContext<'_>,
    tools: EffectTools<'_>,
    transition: &Transition,
    edits: &mut Edits,
) {
    let mut clips = transition.joint().clips();
    let track = clips
        .next()
        .and_then(|clip| context.document.track_of_clip(clip));
    let availability = if track.is_some_and(Track::locked) {
        Availability::disabled(TRACK_LOCKED_REASON)
    } else {
        Availability::enabled()
    };
    let _ = section_header(ui, config, "Transition", None, availability);
    show_rows(ui, config, context, tools, transition, availability, edits);
}

/// Переходы на склейках по обе стороны выделенного клипа. Свободный край — движение самого клипа.
pub(super) fn show_on_cuts(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    context: TransitionContext<'_>,
    tools: EffectTools<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip().map(|clip| clip.id()) else {
        return;
    };
    let edges = [
        (
            TRANSITION_IN,
            Joint::incoming as fn(Joint) -> Option<ClipId>,
        ),
        (TRANSITION_OUT, Joint::outgoing),
    ];
    for (title, side) in edges {
        let mut transitions = context.document.transitions().iter();
        let Some(transition) = transitions.find(|item| side(item.joint()) == Some(clip)) else {
            continue;
        };
        let _ = section_header(ui, config, title, None, availability);
        let number = transition.id().value();
        ui.push_id(("transition", number), |ui| {
            deed::about(ui, [protocol::ObjectId::Transition(number)], |ui| {
                show_rows(ui, config, context, tools, transition, availability, edits);
            });
        });
    }
}

fn show_rows(
    ui: &mut Ui,
    config: &AppConfig,
    context: TransitionContext<'_>,
    tools: EffectTools<'_>,
    transition: &Transition,
    availability: Availability,
    edits: &mut Edits,
) {
    let owner = KnobOwner::Cut(transition);
    let has_picture = context.has_picture(transition);
    ui.horizontal(|row| {
        if has_picture {
            label_column(row, "Style", config);
            style_button(row, config, tools.library, transition, availability, edits);
            let presets = PresetMenu {
                config,
                owner,
                presets: tools.presets,
                availability,
            };
            show_effect_menu(row, &presets, tools.library, edits);
        } else {
            label_column(row, "Sound", config);
            row.colored_label(config.theme.text_primary, "Crossfade");
        }
        let hint = "Remove transition";
        if deed::leading(row, &["transition.remove"], |row| {
            small_button(row, IconKind::Trash, hint, availability, config)
        }) {
            let (document, links) = (context.document, context.links);
            let removal = remove_transition(document, transition.id(), links);
            edits.commands.push(removal);
        }
    });
    if has_picture {
        if matches!(transition.kind(), EffectKind::Unknown(_)) {
            let text = "This transition is not installed: its settings are kept, but the clips are \
                        joined by a plain cut.";
            ui.colored_label(config.theme.text_secondary, text);
        }
        show_notes(ui, config, tools, owner, availability, edits);
    }
    deed::leading(ui, &["transition.set_duration"], |ui| {
        duration_row(ui, config, context, transition, availability, edits)
    });
    if has_picture {
        let panel = KnobPanel {
            config,
            owner,
            availability,
            frame_aspect: tools.masks.frame.aspect_ratio(),
        };
        knobs::show(ui, &panel, edits);
    }
}

/// Имя перехода; щелчок открывает список, а строка под мышью видна в просмотре сразу.
fn style_button(
    ui: &mut Ui,
    config: &AppConfig,
    library: &EffectLibrary,
    transition: &Transition,
    availability: Availability,
    edits: &mut Edits,
) {
    let current = transition.kind();
    let button = egui::Button::new(current.label());
    let button = ui.add_enabled(availability.is_enabled(), button);
    let told = format!("Style: {}", current.label());
    button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, button.enabled(), &told));
    Popup::menu(&button).show(|menu| {
        for effect in library.transitions() {
            let is_current = current.catalog_id() == Some(effect.id());
            let row = menu_marked_row(menu, effect.name(), is_current, config);
            let kind = current.switched_to(effect);
            if (!row.hovered() && !row.clicked()) || kind == *current {
                continue;
            }
            let command = EditorCommand::SetTransitionKind {
                transition: transition.id(),
                kind,
            };
            if row.clicked() {
                edits.commands.push(command);
            } else {
                edits.preview = Some(LivePreview::Edit(Box::new(command)));
            }
        }
    });
}

fn duration_row(
    ui: &mut Ui,
    config: &AppConfig,
    TransitionContext {
        document, links, ..
    }: TransitionContext<'_>,
    transition: &Transition,
    availability: Availability,
    edits: &mut Edits,
) {
    let longest = longest_transition(document, transition)
        .as_secs_f64()
        .min(MAX_TRANSITION_SECONDS);
    let usual = DEFAULT_TRANSITION_DURATION.as_secs_f64().min(longest);
    let frame = document.settings().frame_rate().frame_duration();
    let row = NumberRowSpec {
        label: "Duration",
        id_salt: "transition-duration",
        range: frame.as_secs_f64() as f32..=longest as f32,
        typed: TypedRange::AsSlider,
        suffix: "s",
        decimals: 2,
        step: 0.05,
        scale: SliderScale::Linear,
        home: Home::At(usual as f32),
    };
    let seconds = PropertyValue::Single(transition.duration().as_secs_f64() as f32);
    if let Some(seconds) = number_row(ui, config, row, seconds, availability, &mut edits.drag).value
        && let Ok(duration) = Time::try_from_secs_f64(f64::from(seconds).min(longest))
    {
        let resized = resize_transition(document, transition.id(), duration, links);
        edits.commands.push(resized);
    }
}
