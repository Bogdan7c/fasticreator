//! Роли: список под программами. Появляется, когда заведена первая; правка роли действует на всех, кто её носит.
use super::{
    ConnectionsAction, aligned, button, frame, rights, text_field, titled_line, words, wrapped_row,
};
use crate::{
    config::AppConfig,
    session::door::{ConnectorView, DoorAction, DoorView, RoleView},
    state::connections::ConnectionsPage,
    theme::fonts,
    ui::settings::rows::{hint, line, row},
};
use egui::{ComboBox, Ui};
use protocol::Decision;

const ROLE_WIDTH: f32 = 250.0;

pub(super) fn list(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DoorView,
    page: &mut ConnectionsPage,
    asked: &mut Vec<ConnectionsAction>,
) {
    if view.roles.is_empty() {
        return;
    }
    ui.add_space(12.0);
    ui.label(fonts::strong("Roles", 14.0, config.theme.text_primary));
    hint(ui, config, words::ABOUT_ROLES);
    for role in &view.roles {
        ui.push_id(("role", &role.role.id.0), |ui| {
            card(ui, config, role, page, asked)
        });
        ui.add_space(6.0);
    }
}

fn card(
    ui: &mut Ui,
    config: &AppConfig,
    view: &RoleView,
    page: &mut ConnectionsPage,
    asked: &mut Vec<ConnectionsAction>,
) {
    let theme = &config.theme;
    let id = &view.role.id;
    let is_open = page.open_role.as_ref() == Some(id);
    frame(config, theme.panel_edge).show(ui, |ui| {
        ui.set_width(ui.available_width());
        line(ui, |line| {
            let name = fonts::strong(&view.role.name, 13.0, theme.text_primary);
            titled_line(line, name, |end| {
                let label = if is_open {
                    "Close role"
                } else {
                    "Change role…"
                };
                if button(end, config, label) {
                    page.open_role = (!is_open).then(|| id.clone());
                    page.role_name.clear();
                }
                if button(end, config, words::DELETE_ROLE) {
                    asked.push(ConnectionsAction::Ask(DoorAction::RemoveRole(id.clone())));
                }
            });
        });
        ui.colored_label(theme.text_secondary, words::worn_by(&view.worn_by));
        if !is_open {
            return;
        }
        wrapped_row(ui, config, "Name", |line| {
            text_field(
                line,
                &mut page.role_name,
                &view.role.name,
                "New name of the role",
            );
            let name = page.role_name.trim();
            if button(line, config, "Rename role") && !name.is_empty() {
                asked.push(ConnectionsAction::Ask(DoorAction::RenameRole {
                    role: id.clone(),
                    name: name.to_owned(),
                }));
                page.role_name.clear();
            }
        });
        rights::of_role(ui, config, view, asked);
    });
}

/// Какую роль носит программа и как завести новую из того, что ей сейчас можно.
pub(super) fn of_connector(
    ui: &mut Ui,
    config: &AppConfig,
    (view, roles): (&ConnectorView, &[RoleView]),
    page: &mut ConnectionsPage,
    asked: &mut Vec<ConnectionsAction>,
) {
    let connector = &view.connector.id;
    if !roles.is_empty() {
        row(ui, config, "Role", |knob| {
            aligned(knob);
            let chosen = view.role.as_deref().unwrap_or(words::NO_ROLE);
            let list = ComboBox::from_id_salt("its_role")
                .selected_text(chosen)
                .width(ROLE_WIDTH)
                .truncate();
            list.show_ui(knob, |list| {
                let mut wanted = view.connector.role.clone();
                list.selectable_value(&mut wanted, None, words::NO_ROLE);
                for own in roles {
                    let id = Some(own.role.id.clone());
                    list.selectable_value(&mut wanted, id, &own.role.name);
                }
                if wanted != view.connector.role {
                    asked.push(ConnectionsAction::Ask(DoorAction::Wear {
                        connector: connector.clone(),
                        role: wanted,
                    }));
                }
            });
        });
        // Что пропадёт, говорят до нажатия.
        let mut own = view.connector.grants.iter();
        if own.any(|grant| grant.decision != Decision::Deny) {
            hint(ui, config, words::WEARING_DROPS);
        }
    }
    wrapped_row(ui, config, "New role", |line| {
        text_field(
            line,
            &mut page.new_role,
            "Name of the role",
            "Name of the new role",
        );
        let name = page.new_role.trim();
        if button(line, config, words::MAKE_ROLE) && !name.is_empty() {
            asked.push(ConnectionsAction::Ask(DoorAction::MakeRole {
                name: name.to_owned(),
                from: connector.clone(),
            }));
            page.new_role.clear();
        }
    });
}
