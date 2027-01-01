//! Шаблон выделенной графики: сохранить её и принять новое издание.
use super::{compound::shown, rows::Edits, selection_view::InspectorSelection};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    model::project::Project,
    state::library::TemplateTiles,
    ui::editor_request::{EditorActionRequest, TemplateCopies, TemplateSave},
    widgets::control::Availability,
};
use egui::{Button, Ui};

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    document: &Project,
    templates: &TemplateTiles,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(entry) = shown(selection).and_then(|id| document.compound(id)) else {
        return;
    };
    let mark = entry.template();
    // Шаблон могли убрать с полки: тогда графика живёт сама по себе.
    let known = mark.and_then(|mark| Some((mark, templates.of_key(mark.key)?)));
    let mut button = |ui: &mut Ui, label: &str, hint: &str, request: EditorActionRequest| {
        let button = ui.add_enabled(availability.is_enabled(), Button::new(label));
        let button = button.leads_to(request.leads_to());
        if button.on_hover_text(hint).clicked() {
            edits.request = Some(request);
        }
    };
    use EditorActionRequest as Do;
    if let Some((mark, (shelved, template))) = known
        && template.mark != mark
    {
        let text = format!("The template “{}” has changed.", shelved.name);
        ui.colored_label(config.theme.accent, text);
        // Звук графики — вторая половина той же копии.
        let copies = document.clips_everywhere();
        let copies = copies.filter(|clip| clip.compound() == Some(entry.id()));
        let count = copies.filter(|clip| clip.has_picture()).count();
        ui.horizontal_wrapped(|row| {
            const KEEPS: &str = "Texts, colors and everything else you set on copies stay. Changes made inside the graphic are replaced";
            let all = Do::UpdateFromTemplate(TemplateCopies::All);
            if count > 1 {
                let this = Do::UpdateFromTemplate(TemplateCopies::This);
                button(row, "Update this copy", KEEPS, this);
                button(row, &format!("Update all {count}"), KEEPS, all);
            } else {
                button(row, "Update this graphic", KEEPS, all);
            }
        });
    }
    ui.horizontal_wrapped(|row| {
        let new = Do::SaveTemplate(TemplateSave::New);
        if let Some((_, (shelved, _))) = known {
            let hint = format!(
                "Replace the file of “{}” with this graphic. Other projects will offer to update",
                shelved.name
            );
            // Пока на полке издание новее, заменить его старой графикой по ошибке нельзя.
            if known.is_some_and(|(mark, (_, template))| template.mark == mark) {
                let edition = Do::SaveTemplate(TemplateSave::NewEdition);
                button(row, "Update template", &hint, edition);
            }
            button(row, "Save as new", "Keep the old template and add this one", new);
        } else {
            let hint = "Put it into My templates on the Graphics tab, with its pictures and fonts, to use in any project";
            button(row, "Save as template", hint, new);
        }
    });
}
