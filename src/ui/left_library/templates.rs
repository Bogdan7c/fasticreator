//! Свои шаблоны на вкладке графики: заголовок с кнопкой папки, меню плитки и слова о ней.
use super::{LibraryAction, labelled_icon_button, own_effects::show_files_row};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    template_shelf::{ShelvedTemplate, TemplateKey},
    widgets::{icons::IconKind, menu::menu_row},
};
use egui::{Align, Key, Layout, Popup, PopupCloseBehavior, Response, TextEdit, Ui, Vec2};

const EMPTY: &str = "Select a graphic and press Save as template to use it in any project.";
const NAME_WIDTH: f32 = 180.0;

pub(super) fn heading(
    list: &mut Ui,
    title: &str,
    is_empty: bool,
    unreadable: Option<&str>,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let theme = &config.theme;
    let size = Vec2::new(list.available_width(), list.spacing().interact_size.y);
    list.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |row| {
        let button = labelled_icon_button(row, IconKind::Folder, "Open folder", config);
        let hint = "Drop template files here to add them. Send a file from here to share it";
        if button.on_hover_text(hint).clicked() {
            actions.push(LibraryAction::OpenTemplateFolder);
        }
        row.with_layout(Layout::left_to_right(Align::Center), |rest| {
            rest.colored_label(theme.text_secondary, title);
        });
    });
    if let Some(problem) = unreadable {
        let text = format!("The templates folder cannot be read: {problem}");
        list.colored_label(theme.conflict, text);
    } else if is_empty {
        list.colored_label(theme.text_secondary, EMPTY);
    }
}

/// Имя, которое набирают в меню плитки.
fn draft_id(key: TemplateKey) -> egui::Id {
    egui::Id::new(("template-name", key))
}

pub(super) fn menu(
    tile: &Response,
    template: &ShelvedTemplate,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let key = template.key;
    // Щелчок по полю имени меню не закрывает.
    let popup = Popup::context_menu(tile);
    let popup = popup.close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    let opened = popup.show(|menu| {
        let id = draft_id(key);
        let known: Option<String> = menu.data(|kept| kept.get_temp(id));
        let mut name = known.unwrap_or_else(|| template.name.clone());
        let field = TextEdit::singleline(&mut name).desired_width(NAME_WIDTH);
        let field = menu.add(field).on_hover_text("Press Enter to rename");
        let is_entered = field.lost_focus() && menu.input(|input| input.key_pressed(Key::Enter));
        if is_entered && !name.trim().is_empty() && name != template.name {
            let name = name.trim().to_owned();
            actions.push(LibraryAction::RenameTemplate { key, name });
            menu.close();
        } else {
            menu.data_mut(|kept| kept.insert_temp(id, name));
        }
        if template.content.is_ok()
            && menu_row(menu, "Add at playhead", config)
                .leads_to(LibraryAction::PlaceTemplate(key).leads_to())
                .clicked()
        {
            actions.push(LibraryAction::PlaceTemplate(key));
            menu.close();
        }
        if let Some(folder) = template.path.parent() {
            show_files_row(menu, folder, config, actions);
        }
        if menu_row(menu, "Remove", config)
            .leads_to(&["shelf.remove"])
            .clicked()
        {
            actions.push(LibraryAction::RemoveTemplate(key));
            menu.close();
        }
    });
    // Недописанное имя не ждёт следующего раза.
    if opened.is_none() {
        tile.ctx
            .data_mut(|kept| kept.remove::<String>(draft_id(key)));
    }
}
