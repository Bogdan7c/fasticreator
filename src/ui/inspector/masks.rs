//! Маски клипа и эффекта: список, добавление и настройки открытой маски.
//!
//! Открыта всегда одна: у неё видны настройки здесь и ручки в просмотре.
use super::creative::small_button;
use super::follow::FollowSubject;
use super::former::former_mask;
use super::keys::keyframe_controls;
use super::lead;
use super::matte;
use super::network::{NetworkAnswer, network_rows};
use super::object_fixes::{fix_rows, title_row};
use super::object_mask::{object_rows, progress_note};
use super::rows::{
    Edits, HeaderButton, Home, NumberRowSpec, RIGHT_MARGIN, TALL_ROW_HEIGHT, key_slot,
    label_column, number_row_on, section_header_with,
};
use super::selection_view::{InspectorSelection, PropertyValue};
use super::tracks::TrackPanel;
use super::wheels::scope_kind;
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::editor::mask_edit::{MaskChange, commands_for_mask};
use crate::model::ids::{ClipId, MaskId};
use crate::model::keyframe::KeyframeParameter;
use crate::model::mask::{
    Mask, MaskAnchor, MaskOperation, MaskOwner, MaskParameter, MaskSettings, MaskShape, MaskStack,
    MaskTemplate,
};
use crate::model::project::{Clip, Follower, MaskEdit};
use crate::model::settings::FrameSize;
use crate::state::last_choice::LastChoice;
use crate::state::object_search::CutoutsView;
use crate::state::track_tool::NetworkView;
use crate::state::{
    mask_tool::MaskTool, object_fix::FixTool, particle_desk::ParticleDesk, pin_tool::PinTool,
    zone_desk::ZoneDesk,
};
use crate::ui::notices;
use crate::widgets::chrome::SliderTrack;
use crate::widgets::chrome::toggle_switch_with;
use crate::widgets::control::{Availability, Selection};
use crate::widgets::deed::{self, Onward};
use crate::widgets::icons::IconKind;
use crate::widgets::menu::{MENU_WIDTH, menu_row};
use crate::widgets::segmented::{self, segmented};
use egui::{Align, Layout, Popup, Response, Ui, Vec2};

/// Маски эффекта сдвинуты вправо: видно, что они принадлежат ему, а не клипу.
const EFFECT_INDENT: f32 = 10.0;
/// Дорожки ползунков начинаются чуть правее своей рамки: тумблер стоит с ними в ряд.
const SWITCH_INSET: f32 = 6.0;

/// Что инспектор просит у инструмента маски.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MaskRequest {
    Open(MaskId),
    Close,
    Draw {
        clip: ClipId,
        owner: MaskOwner,
    },
    /// Дать показать предмет, который надо вырезать.
    ShowObject {
        clip: ClipId,
        owner: MaskOwner,
    },
    /// Вырезать эту маску сейчас, в первый раз или после неудачи.
    CutOut(MaskId),
    FetchNetworks,
    StopFetching,
    /// Положить титр за вырезанный предмет.
    PutTitleBehind(MaskId),
    /// Взять инструмент правки или положить его.
    TakeFixTool(Option<FixTool>),
    /// Ширина кисти в процентах высоты кадра.
    SetFixBrush(f32),
    /// Как далеко прилипает край, в тех же процентах.
    SetEdgeSnapping(f32),
    /// Показать кадр, который поправляли.
    GoToFix(MaskId, usize),
    RemoveFix(MaskId, usize),
    /// Показать на кадре, что попало в маску по цвету, или спрятать.
    ShowPlace(bool),
}

/// Всё, что нужно спискам масок одного клипа.
#[derive(Clone, Copy)]
pub(super) struct MaskPanel<'a> {
    pub pins: &'a PinTool,
    pub zones: &'a ZoneDesk,
    pub particles: &'a ParticleDesk,
    pub tool: &'a MaskTool,
    pub cutouts: &'a CutoutsView,
    pub frame: FrameSize,
    pub tracks: TrackPanel<'a>,
}

/// Раздел «Masks» самого клипа.
pub(super) fn show_clip_masks(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    panel: MaskPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip().filter(|clip| clip.accepts_masks()) else {
        return;
    };
    let button = HeaderButton {
        icon: IconKind::Plus,
        label: "Add mask",
    };
    if let Some(button) = section_header_with(ui, config, "Masks", Some(button), availability) {
        Popup::menu(&button).show(|menu| {
            deed::leading(menu, &["mask.add", "mask.show_object"], |menu| {
                shape_rows(menu, config, clip, MaskOwner::Clip, panel, edits)
            });
            matte::menu_item(menu, config, selection, clip, edits);
        });
    }
    matte::show(ui, config, selection, clip, availability, edits);
    show_masks(
        ui,
        config,
        selection,
        MaskOwner::Clip,
        panel,
        availability,
        edits,
    );
    show_silhouette(ui, config, selection, clip, panel, availability, edits);
}

/// Форма, на которую садятся частицы. Сам клип она не режет, поэтому стоит отдельно от его масок.
fn show_silhouette(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    clip: &Clip,
    panel: MaskPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let owner = MaskOwner::Silhouette;
    let is_showing = panel.tool.showing() == Some((clip.id(), owner));
    if clip.silhouette().masks().is_empty() && !is_showing {
        return;
    }
    let button = HeaderButton {
        icon: IconKind::Plus,
        label: "Add to the silhouette",
    };
    let title = "Silhouette";
    if let Some(button) = section_header_with(ui, config, title, Some(button), availability) {
        add_mask_menu(&button, config, clip, owner, panel, edits);
    }
    show_masks(ui, config, selection, owner, panel, availability, edits);
}

/// Маски эффекта над его ручками.
pub(super) fn show_effect_masks(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    owner: MaskOwner,
    panel: MaskPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let clip = selection.single_clip();
    let stack = clip.and_then(|clip| clip.masks_of(owner));
    let is_showing = clip.is_some_and(|clip| panel.tool.showing() == Some((clip.id(), owner)));
    if stack.is_none_or(|stack| stack.masks().is_empty() && !is_showing) {
        return;
    }
    ui.horizontal(|row| {
        row.add_space(EFFECT_INDENT);
        row.vertical(|column| {
            show_masks(column, config, selection, owner, panel, availability, edits);
        });
    });
}

/// Список фигур. Простая встаёт посреди кадра, контур рисуют рукой, цвет берут с картинки.
pub(super) fn add_mask_menu(
    button: &Response,
    config: &AppConfig,
    clip: &Clip,
    owner: MaskOwner,
    panel: MaskPanel<'_>,
    edits: &mut Edits,
) {
    Popup::menu(button).show(|menu| {
        deed::leading(menu, &["mask.add", "mask.show_object"], |menu| {
            shape_rows(menu, config, clip, owner, panel, edits)
        })
    });
}

fn shape_rows(
    menu: &mut Ui,
    config: &AppConfig,
    clip: &Clip,
    owner: MaskOwner,
    panel: MaskPanel<'_>,
    edits: &mut Edits,
) {
    menu.set_min_width(MENU_WIDTH);
    menu.spacing_mut().item_spacing.y = 2.0;
    // Вырезать можно только из файла: у титра, слоя и составного клипа своей съёмки нет.
    let has_footage = clip.media_source().is_some();
    let fits =
        |shape: &MaskShape| shape.fits(owner) && (*shape != MaskShape::Object || has_footage);
    for shape in MaskShape::ALL.into_iter().filter(fits) {
        if !menu_row(menu, shape.label(), config).clicked() {
            continue;
        }
        let own = clip.id();
        if shape == MaskShape::Contour {
            edits.mask = Some(MaskRequest::Draw { clip: own, owner });
            continue;
        }
        if shape == MaskShape::Object {
            edits.mask = Some(MaskRequest::ShowObject { clip: own, owner });
            continue;
        }
        let frame = (panel.frame.width() as f32, panel.frame.height() as f32);
        let mut template = MaskTemplate::centered(shape, frame);
        if let Some(stack) = clip.masks_of(owner) {
            template = template.joining(stack);
        }
        push(edits, clip.id(), MaskEdit::Add { owner, template });
    }
}

fn show_masks(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    owner: MaskOwner,
    panel: MaskPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let clip = selection.single_clip();
    let Some((clip, stack)) = clip.and_then(|clip| Some((clip, clip.masks_of(owner)?))) else {
        return;
    };
    let is_cut_out = |mask: &Mask| mask.shape() == MaskShape::Object;
    let is_showing = panel.tool.showing() == Some((clip.id(), owner));
    if is_showing || stack.masks().iter().any(is_cut_out) {
        object_networks(ui, config, &panel.cutouts.network, edits);
    }
    for mask in stack.masks() {
        let is_open = panel.tool.edited() == Some(mask.id());
        if is_open {
            edits.in_sight.push(LastChoice::Mask(mask.id()));
        }
        let onward = Onward::from_here(ui);
        let shown = ui.push_id(("mask", mask.id().value()), |ui| {
            mask_header(ui, config, clip, mask, is_open, availability, edits);
            former_mask(ui, config, panel.tracks, (clip, mask), availability, edits);
            if is_open {
                let top = ui.next_widget_position().y;
                deed::leading(ui, &["mask.set_settings"], |ui| {
                    mask_settings(ui, config, selection, stack, mask, availability, edits)
                });
                deed::leading(ui, &["mask.follow"], |ui| {
                    mask_follow(
                        ui,
                        config,
                        selection,
                        panel.tracks,
                        mask,
                        availability,
                        edits,
                    )
                });
                object_rows(
                    ui,
                    config,
                    clip.id(),
                    mask,
                    panel.cutouts,
                    availability,
                    edits,
                );
                let note = progress_note(mask, panel.cutouts);
                fix_rows(
                    ui,
                    config,
                    mask,
                    &panel.tool.fixing,
                    note,
                    availability,
                    edits,
                );
                // Маска эффекта от клипа ничего не отрезает: за ней титру не спрятаться.
                if owner == MaskOwner::Clip {
                    title_row(ui, config, mask, availability, edits);
                }
                if mask.shape() == MaskShape::Color {
                    let is_shown = panel.tool.shows_place();
                    let enabled = Availability::enabled();
                    if switch_row(ui, config, "Show mask", is_shown, enabled) {
                        edits.mask = Some(MaskRequest::ShowPlace(!is_shown));
                    }
                }
                deed::leading(ui, &["mask.set", "key.set"], |ui| {
                    mask_knobs(
                        ui,
                        config,
                        selection,
                        (owner, mask),
                        panel.frame,
                        availability,
                        edits,
                    )
                });
                let settings = ui.min_rect().with_min_y(top);
                let is_pressed = ui.input(|input| input.pointer.any_pressed());
                edits.touches_mask |= is_pressed && ui.rect_contains_pointer(settings);
                ui.add_space(6.0);
            }
        });
        onward.belongs_to(ui, [protocol::ObjectId::Mask(mask.id().value())]);
        if is_open && just_opened(ui, mask.id()) {
            shown.response.scroll_to_me(None);
        }
    }
}

/// Без сетей предмет не вырезать: здесь их предлагают скачать.
pub(super) fn object_networks(
    ui: &mut Ui,
    config: &AppConfig,
    network: &NetworkView,
    edits: &mut Edits,
) {
    let offer = notices::object_model_offer;
    let asked = deed::about(ui, ["object_masks"], |ui| {
        network_rows(ui, config, network, offer)
    });
    match asked {
        Some(NetworkAnswer::Fetch) => edits.mask = Some(MaskRequest::FetchNetworks),
        Some(NetworkAnswer::Stop) => edits.mask = Some(MaskRequest::StopFetching),
        None => {}
    }
}

/// Маску только что открыли: её настройки могли раскрыться ниже видимой части панели.
fn just_opened(ui: &Ui, mask: MaskId) -> bool {
    let memory = egui::Id::new("inspector-opened-mask");
    let before = ui.data(|data| data.get_temp::<MaskId>(memory));
    ui.data_mut(|data| data.insert_temp(memory, mask));
    before != Some(mask)
}

fn mask_header(
    ui: &mut Ui,
    config: &AppConfig,
    clip: &Clip,
    mask: &Mask,
    is_open: bool,
    availability: Availability,
    edits: &mut Edits,
) {
    let name = mask.shape().label();
    let settings = mask.settings();
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        let state = Selection::of(settings.enabled);
        let hint = format!("{name} mask");
        if deed::leading(row, &["mask.set_settings"], |row| {
            toggle_switch_with(row, state, &hint, availability, config)
        })
        .clicked()
        {
            let settings = MaskSettings {
                enabled: !settings.enabled,
                ..settings
            };
            push_settings(edits, clip.id(), mask, settings, clip.start());
        }
        let hint = if is_open {
            "Close the mask"
        } else {
            "Edit the mask in the viewer"
        };
        let title = row.selectable_label(is_open, name).on_hover_text(hint);
        if title.clicked() {
            edits.mask = Some(if is_open {
                MaskRequest::Close
            } else {
                MaskRequest::Open(mask.id())
            });
        }
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            if deed::leading(end, &["mask.remove"], |end| {
                small_button(end, IconKind::Trash, "Remove mask", availability, config)
            }) {
                push(edits, clip.id(), MaskEdit::Remove { mask: mask.id() });
            }
        });
    });
}

/// Выключатели. Сложение и вычитание появляются со второй маской: одной складываться не с чем.
fn mask_settings(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    stack: &MaskStack,
    mask: &Mask,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let mut settings = mask.settings();
    if stack.masks().len() > 1 {
        let size = Vec2::new(ui.available_width(), segmented::HEIGHT);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
            label_column(row, "Combine", config);
            let width = (row.available_width() - RIGHT_MARGIN).max(0.0);
            row.allocate_ui(Vec2::new(width, segmented::HEIGHT), |place| {
                if !availability.is_enabled() {
                    place.disable();
                }
                let choices = [
                    (MaskOperation::Add, "Add"),
                    (MaskOperation::Subtract, "Subtract"),
                    (MaskOperation::Intersect, "Intersect"),
                ];
                segmented(place, &choices, &mut settings.operation, config);
            });
        });
    }
    if switch_row(ui, config, "Invert", settings.inverted, availability) {
        settings.inverted = !settings.inverted;
    }
    // Слой сам стоит в кадре: приклеиться там не к чему. У цвета места в кадре нет вовсе.
    let is_fixed = settings.anchor == MaskAnchor::Frame;
    let has_place = !clip.is_adjustment() && mask.shape().has_place();
    if has_place && switch_row(ui, config, "Fixed in frame", is_fixed, availability) {
        settings.anchor = if is_fixed {
            MaskAnchor::Clip
        } else {
            MaskAnchor::Frame
        };
    }
    if settings != mask.settings() {
        push_settings(edits, clip.id(), mask, settings, selection.playhead());
    }
}

/// За каким предметом едет маска. Цвету ехать некуда: места в кадре у него нет.
fn mask_follow(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    panel: TrackPanel<'_>,
    mask: &Mask,
    availability: Availability,
    edits: &mut Edits,
) {
    let clip = selection.single_clip();
    let Some(clip) = clip.filter(|_| mask.shape().has_place()) else {
        return;
    };
    let follower = Follower::Mask {
        clip: clip.id(),
        mask: mask.id(),
    };
    let subject = FollowSubject {
        follower,
        follow: mask.follow(),
    };
    if subject.is_offered(panel) {
        let playhead = selection.playhead();
        subject.show(ui, config, panel, playhead, availability, edits);
    }
}

pub(super) fn switch_row(
    ui: &mut Ui,
    config: &AppConfig,
    label: &str,
    is_on: bool,
    availability: Availability,
) -> bool {
    ui.horizontal(|row| {
        label_column(row, label, config);
        row.add_space(SWITCH_INSET);
        toggle_switch_with(row, Selection::of(is_on), label, availability, config).clicked()
    })
    .inner
}

fn mask_knobs(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    (owner, mask): (MaskOwner, &Mask),
    frame: FrameSize,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let frame = (frame.width() as f32, frame.height() as f32);
    for knob in mask.parameters().filter(|knob| knob.works_for(owner)) {
        let parameter = KeyframeParameter::Mask {
            mask: mask.id(),
            parameter: knob,
        };
        let slot = if knob == MaskParameter::Path {
            path_row(ui, config, mask)
        } else {
            let shown = clip.parameter_at(parameter, selection.playhead());
            let Some(shown) = shown.and_then(|value| value.number()) else {
                continue;
            };
            let home = mask.shape().usual_value(knob, frame);
            let spec = NumberRowSpec::of(knob.described(), home.map_or(Home::Absent, Home::At));
            let shown = PropertyValue::Single(shown);
            let track = if knob == MaskParameter::Hue {
                SliderTrack::Hues
            } else {
                SliderTrack::Filled
            };
            let drag = &mut edits.drag;
            let free = lead::availability(selection, parameter, availability);
            let row = number_row_on(ui, config, spec, track, shown, free, drag);
            if row.is_dragged {
                let scope = knob.described().knob().scope();
                edits.scope = scope.map(scope_kind).or(edits.scope);
            }
            if let Some(value) = row.value {
                let change = MaskChange::value(knob, value);
                let commands = commands_for_mask(clip, mask.id(), selection.moment(), &change);
                edits.commands.extend(commands);
            }
            row.key_slot
        };
        keyframe_controls(ui, config, selection, parameter, slot, availability, edits);
    }
}

/// Форма не число: её правят точками в просмотре, а здесь стоит общий для неё ключ.
fn path_row(ui: &mut Ui, config: &AppConfig, mask: &Mask) -> egui::Rect {
    ui.horizontal(|row| {
        row.set_width(row.available_width());
        label_column(row, MaskParameter::Path.described().knob().name(), config);
        row.add_space(SWITCH_INSET);
        let count = mask.contour().points().len();
        row.colored_label(config.theme.text_secondary, format!("{count} points"));
        key_slot(row.max_rect().right(), row.min_rect().center().y)
    })
    .inner
}

fn push(edits: &mut Edits, clip: ClipId, edit: MaskEdit) {
    edits
        .commands
        .push(EditorCommand::EditClipMask { clip, edit });
}

fn push_settings(
    edits: &mut Edits,
    clip: ClipId,
    mask: &Mask,
    settings: MaskSettings,
    seen_at: crate::model::time::Time,
) {
    let edit = MaskEdit::Settings {
        mask: mask.id(),
        settings,
        seen_at,
    };
    push(edits, clip, edit);
}
