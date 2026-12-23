//! Отслеженные предметы клипа: найти новый, показать путь, назвать и убрать.
use super::{
    TrackRequest,
    creative::small_button,
    rows::{Edits, HeaderButton, TALL_ROW_HEIGHT, label_column, section_header_with},
    selection_view::InspectorSelection,
};
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ObjectId,
        project::{Project, TrackFor, TrackingEdit},
        tracking::TrackedObject,
    },
    state::track_tool::{NetworkView, Search, TrackTool},
    ui::notices,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        icons::IconKind,
    },
};
use egui::{Align, Key, Layout, TextEdit, Ui, Vec2};

const NAME_HEIGHT: f32 = 22.0;
/// Просвет вокруг кнопки скачивания.
const NETWORK_GAP: f32 = 6.0;

/// Что нужно знать о слежении разделам клипа и масок.
#[derive(Clone, Copy)]
pub(crate) struct TrackPanel<'a> {
    pub(crate) tool: &'a TrackTool,
    pub(crate) document: &'a Project,
}

/// Раздел «Tracks» видеоклипа.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    panel: TrackPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let clip = selection.single_clip();
    let Some(clip) = clip.filter(|clip| panel.document.is_trackable(clip)) else {
        return;
    };
    let button = HeaderButton {
        icon: IconKind::Plus,
        label: "Track an object",
    };
    let added = section_header_with(ui, config, "Tracks", Some(button), availability);
    if added.is_some_and(|button| button.clicked()) {
        edits.track = Some(TrackRequest::Draw(TrackFor::Clip(clip.id())));
    }
    network_rows(ui, config, &panel.tool.network, edits);
    for search in panel.tool.searches.iter().filter(|it| it.clip == clip.id()) {
        search_row(ui, config, search, edits);
    }
    let source = clip.media_source();
    for object in source
        .into_iter()
        .flat_map(|source| panel.document.tracked_objects().of(source))
    {
        ui.push_id(("object", object.id().value()), |ui| {
            object_row(ui, config, panel, object, availability, edits);
        });
    }
}

/// Предложение скачать нейросеть и ход скачивания. Без неё предметы тоже ищутся, но спрятавшийся
/// находится хуже.
fn network_rows(ui: &mut Ui, config: &AppConfig, network: &NetworkView, edits: &mut Edits) {
    let secondary = config.theme.text_secondary;
    let ready = Availability::enabled();
    match network {
        NetworkView::Settled => {}
        NetworkView::Missing {
            bytes,
            is_partial,
            failure,
        } => {
            let text = failure
                .clone()
                .unwrap_or_else(|| notices::tracking_model_offer(*bytes));
            ui.colored_label(secondary, text);
            ui.add_space(NETWORK_GAP);
            let label = if *is_partial {
                "Resume download"
            } else {
                "Download"
            };
            if labelled_button(ui, None, label, ButtonLook::Raised, ready, config).clicked() {
                edits.track = Some(TrackRequest::FetchNetwork);
            }
            ui.add_space(NETWORK_GAP);
        }
        NetworkView::Downloading { done, total } => {
            let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
                let text = notices::downloaded_text(*done, *total);
                row.colored_label(secondary, format!("Downloading… {text}"));
                row.with_layout(Layout::right_to_left(Align::Center), |end| {
                    end.add_space(4.0);
                    if small_button(end, IconKind::Close, "Stop download", ready, config) {
                        edits.track = Some(TrackRequest::StopFetching);
                    }
                });
            });
        }
    }
}

/// Идущий поиск: сколько готово и как его прекратить.
pub(super) fn search_row(ui: &mut Ui, config: &AppConfig, search: &Search, edits: &mut Edits) {
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, &search.name, config);
        let percent = (search.share * 100.0).floor();
        let text = format!("Tracking… {percent}%");
        row.colored_label(config.theme.text_secondary, text);
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            let ready = Availability::enabled();
            if small_button(end, IconKind::Close, "Stop tracking", ready, config) {
                edits.track = Some(TrackRequest::Cancel(search.number));
            }
        });
    });
}

fn object_row(
    ui: &mut Ui,
    config: &AppConfig,
    panel: TrackPanel<'_>,
    object: &TrackedObject,
    availability: Availability,
    edits: &mut Edits,
) {
    let is_open = panel.tool.open_object() == Some(object.id());
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        let hint = if is_open {
            "Hide the path"
        } else {
            "Show the path on the picture"
        };
        let title = row.selectable_label(is_open, object.name());
        if title.on_hover_text(hint).clicked() {
            edits.track = Some(if is_open {
                TrackRequest::Close
            } else {
                TrackRequest::Open(object.id())
            });
        }
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            if small_button(end, IconKind::Trash, "Remove track", availability, config) {
                let object = object.id();
                push(edits, TrackingEdit::Remove { object });
            }
        });
    });
    if is_open {
        name_row(ui, config, object, availability, edits);
    }
}

pub(super) fn push(edits: &mut Edits, edit: TrackingEdit) {
    edits.commands.push(EditorCommand::EditTracking(edit));
}

/// Имя, которое набирают.
#[derive(Clone)]
struct NameDraft {
    object: ObjectId,
    text: String,
}

impl NameDraft {
    fn id() -> egui::Id {
        egui::Id::new("tracked-object-name-draft")
    }

    /// `None` — имя пустое или прежнее.
    fn rename(self, document: &Project) -> Option<EditorAction> {
        let object = self.object;
        let known = document.tracked_objects().get(object)?;
        let name = self.text.trim().to_owned();
        (!name.is_empty() && name != known.name()).then(|| {
            let edit = TrackingEdit::Rename { object, name };
            EditorAction::Command(EditorCommand::EditTracking(edit))
        })
    }
}

/// Поле исчезло вместе с выделением: набранное всё равно уходит в документ.
pub(super) fn finish_abandoned_name(
    ui: &Ui,
    selection: &InspectorSelection<'_>,
    panel: TrackPanel<'_>,
) -> Option<EditorAction> {
    let draft: NameDraft = ui.data(|kept| kept.get_temp(NameDraft::id()))?;
    let source = selection.single_clip().and_then(|clip| clip.media_source());
    let known = panel.document.tracked_objects().get(draft.object);
    let is_shown = panel.tool.open_object() == Some(draft.object)
        && known.is_some_and(|object| Some(object.source()) == source);
    if is_shown {
        return None;
    }
    ui.data_mut(|kept| kept.remove::<NameDraft>(NameDraft::id()));
    draft.rename(panel.document)
}

/// Набор уходит в документ целиком: по Enter или когда поле оставили.
fn name_row(
    ui: &mut Ui,
    config: &AppConfig,
    object: &TrackedObject,
    availability: Availability,
    edits: &mut Edits,
) {
    let kept: Option<NameDraft> = ui.data(|kept| kept.get_temp(NameDraft::id()));
    let kept = kept.filter(|draft| draft.object == object.id());
    let mut draft = kept.unwrap_or_else(|| NameDraft {
        object: object.id(),
        text: object.name().to_owned(),
    });
    ui.horizontal(|row| {
        label_column(row, "Name", config);
        if !availability.is_enabled() {
            row.disable();
        }
        let size = Vec2::new(row.available_width(), NAME_HEIGHT);
        let edit = TextEdit::singleline(&mut draft.text).vertical_align(Align::Center);
        let field = row.add_sized(size, edit);
        if field.has_focus() {
            row.data_mut(|kept| kept.insert_temp(NameDraft::id(), draft));
            return;
        }
        row.data_mut(|kept| kept.remove::<NameDraft>(NameDraft::id()));
        let cancelled = row.input(|input| input.key_pressed(Key::Escape));
        let name = draft.text.trim();
        if field.lost_focus() && !cancelled && !name.is_empty() && name != object.name() {
            let name = name.to_owned();
            let object = object.id();
            push(edits, TrackingEdit::Rename { object, name });
        }
    });
}
