//! Папка правок: заголовок, который сворачивает её содержимое, и меню.
use super::{
    EffectList,
    carry::{Carried, Landing},
    name::Named,
    row::{DOT_WIDTH, FOLDER_INDENT, MARK_SIZE, Switch},
};
use crate::widgets::clicks::Clicks as _;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    editor::EditorCommand,
    model::{
        creative::{EffectFolder, EffectInstance, EffectPlacement, FolderEdit, FolderOrder},
        ids::FolderId,
    },
    ui::inspector::rows::Edits,
    widgets::menu::{MENU_WIDTH, menu_marked_row, menu_row, menu_separator},
};
use egui::{
    Id, Popup, Rect, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType,
    collapsing_header::paint_default_icon, vec2,
};

impl EffectList<'_> {
    /// Папка и лежащие в ней правки.
    pub(super) fn folder(
        &self,
        ui: &mut Ui,
        folder: &EffectFolder,
        members: &[EffectInstance],
        edits: &mut Edits,
    ) {
        let is_open = !is_collapsed(ui, folder.id);
        let whom = [protocol::ObjectId::EffectFolder(folder.id.value())];
        let row = deed::about(ui, whom, |ui| self.folder_row(ui, folder, is_open, edits));
        if self.availability.is_enabled() {
            // Под открытым заголовком начинается содержимое, под свёрнутым оно спрятано.
            let below = match members.first().filter(|_| is_open) {
                Some(first) => EffectPlacement::Before(first.id()),
                None => EffectPlacement::LastIn(folder.id),
            };
            let landing = Landing {
                above: EffectPlacement::BeforeFolder(folder.id),
                below,
                below_indent: FOLDER_INDENT,
            };
            self.receive(ui, &row, landing, edits);
        }
        if is_open {
            for member in members {
                self.row(ui, member, edits);
            }
        }
    }

    fn folder_row(
        &self,
        ui: &mut Ui,
        folder: &EffectFolder,
        is_open: bool,
        edits: &mut Edits,
    ) -> Response {
        let id = Id::new(("effect-folder", folder.id.value()));
        let row = self.background(ui, id, false);
        let name = folder.name.as_str();
        let switch = Switch {
            title: name,
            enabled: folder.enabled,
            leads_to: "effect_folder.set_enabled",
        };
        if self.switch(ui, &row, switch) {
            let enabled = !folder.enabled;
            edits
                .commands
                .push(self.edit(folder.id, FolderEdit::Switch { enabled }));
        }
        if self.typed_name(ui, &row, Named::Folder(folder.id), edits) {
            return row;
        }
        let theme = &self.config.theme;
        let color = if folder.enabled {
            theme.text_primary
        } else {
            theme.text_secondary
        };
        let inside = row.rect.with_min_x(row.rect.left() + FOLDER_INDENT);
        let arrow = row.rect.left_center() + vec2(DOT_WIDTH + 2.0, 0.0);
        let arrow = Rect::from_center_size(arrow, Vec2::splat(MARK_SIZE * 0.7));
        let arrow = ui.interact(arrow, row.id.with("arrow"), Sense::hover());
        paint_default_icon(ui, if is_open { 1.0 } else { 0.0 }, &arrow);
        let marks = match folder.order {
            FolderOrder::SideBySide => self.note(ui, row.rect, "Side by side"),
            FolderOrder::InOrder => 0.0,
        };
        self.name(ui, inside, name, marks, color);
        row.widget_info(|| {
            let label = format!("{name} folder");
            WidgetInfo::labeled(WidgetType::CollapsingHeader, true, label)
        });
        if row.clicked() {
            set_collapsed(ui, folder.id, is_open);
        }
        if self.availability.is_enabled() {
            if row.was_double_clicked() {
                // Первый щелчок пары папку уже свернул: возвращаем как было.
                set_collapsed(ui, folder.id, is_open);
                self.start_typing(ui, Named::Folder(folder.id), name);
            }
            self.carry(&row, Carried::Folder(folder.id));
            self.folder_menu(&row, folder, edits);
        }
        row
    }

    fn edit(&self, folder: FolderId, edit: FolderEdit) -> EditorCommand {
        EditorCommand::EditEffectFolder {
            clip: self.clips.clip.id(),
            folder,
            edit,
        }
    }

    fn folder_menu(&self, row: &Response, folder: &EffectFolder, edits: &mut Edits) {
        Popup::context_menu(row).show(|menu| {
            menu.set_min_width(MENU_WIDTH);
            menu.spacing_mut().item_spacing.y = 2.0;
            if menu_row(menu, "Rename", self.config)
                .leads_to(&["effect_folder.rename"])
                .clicked()
            {
                self.start_typing(menu, Named::Folder(folder.id), folder.name.as_str());
            }
            // Звуковые эффекты работают только друг за другом: выбирать им не из чего.
            if self.has_picture() {
                menu_separator(menu, self.config);
                for (order, label) in [
                    (FolderOrder::InOrder, "One after another"),
                    (FolderOrder::SideBySide, "Side by side"),
                ] {
                    let is_current = folder.order == order;
                    if menu_marked_row(menu, label, is_current, self.config)
                        .leads_to(&["effect_folder.set_order"])
                        .clicked()
                    {
                        edits
                            .commands
                            .push(self.edit(folder.id, FolderEdit::Order(order)));
                    }
                }
            }
            menu_separator(menu, self.config);
            for (label, edit, name) in [
                ("Ungroup", FolderEdit::Dissolve, "effect_folder.dissolve"),
                (
                    "Remove with contents",
                    FolderEdit::Remove,
                    "effect_folder.remove",
                ),
            ] {
                let row = menu_row(menu, label, self.config).leads_to(&[name]);
                if row.clicked() {
                    edits.commands.push(self.edit(folder.id, edit));
                }
            }
        });
    }
}

/// Свёрнута ли папка — дело окна, а не проекта: на картинку это не влияет.
fn collapsed_key(folder: FolderId) -> Id {
    Id::new(("collapsed-effect-folder", folder.value()))
}

fn is_collapsed(ui: &Ui, folder: FolderId) -> bool {
    ui.data(|kept| kept.get_temp(collapsed_key(folder)))
        .unwrap_or(false)
}

fn set_collapsed(ui: &Ui, folder: FolderId, is_collapsed: bool) {
    ui.data_mut(|kept| kept.insert_temp(collapsed_key(folder), is_collapsed));
}
