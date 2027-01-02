//! Вопросы о ветке: как её назвать и точно ли убрать.
use super::{VariantWish, address_of, changes, free_name, name_of};
use crate::widgets::deed::{self, LeadsTo as _, Onward};
use crate::{
    config::AppConfig,
    state::variants::{Naming, NamingOf, Stood, VariantsView},
    theme::{fonts, shape::BUTTON_HEIGHT},
    ui::{
        confirm::{self, AskedAbout, RemovalAnswer},
        notices::CHANGED_WHILE_ASKED,
    },
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        dialog::dialog,
        number_field::select_all,
    },
};
use egui::{Align, Id, Key, Layout, TextEdit, Ui, Vec2, WidgetInfo, WidgetType};
use protocol::{RemoveVariant, RenameVariant, Variant};

const WIDTH: f32 = 340.0;
const TITLE: f32 = 14.0;
/// Предел имени в ядре: длиннее оно откажет.
const LONGEST: usize = 128;

/// Задаёт открытый вопрос, если он есть.
pub fn show(
    ui: &mut Ui,
    config: &AppConfig,
    variants: &[Variant],
    view: &mut VariantsView,
) -> Option<VariantWish> {
    if let Some(naming) = &mut view.naming {
        match ask_name(ui, config, naming, &free_name(variants)) {
            NameAnswer::Typing => {}
            NameAnswer::Dropped => view.naming = None,
            NameAnswer::Given(wish) => {
                view.naming = None;
                return Some(wish);
            }
        }
    }
    ask_removal(ui, config, variants, view)
}

/// Спрашивает, точно ли убрать ветку. Отвечают о той версии, что показана: ветку поправили, пока читали, — вопрос
/// обновляется и говорит об этом.
fn ask_removal(
    ui: &mut Ui,
    config: &AppConfig,
    variants: &[Variant],
    view: &mut VariantsView,
) -> Option<VariantWish> {
    let removing = view.removing.as_mut()?;
    let asked = removing.variant;
    let Some(variant) = variants.iter().find(|own| own.id == asked) else {
        // Пока спрашивали, её убрали и без человека.
        view.removing = None;
        return None;
    };
    let known = view.ahead.get(&asked).filter(|own| own.is_current);
    let known = known.map(|own| own.count);
    let parent = variants.iter().find(|own| Some(own.id) == variant.parent);
    let stood = Stood {
        at: variant.revision,
        into_at: parent.map(|own| own.revision),
    };
    let is_changed = removing.has_changed(stood, known);
    let title = format!("Remove “{}”?", name_of(variant));
    let lost = match known {
        Some(0) => "Everything in it is already taken.".to_owned(),
        Some(count) => {
            let verb = if count == 1 { "is" } else { "are" };
            format!(
                "{} in it {verb} not taken and will be lost.",
                changes(count)
            )
        }
        None => "Changes in it that are not taken will be lost.".to_owned(),
    };
    let mut question = format!("{lost} There is no undo for this.");
    if is_changed {
        question = format!("{CHANGED_WHILE_ASKED} {question}");
    }
    let into = stood.into_at.map_or(0, |version| version.0);
    let about = AskedAbout::versions(stood.at.0, into);
    let answer = deed::about(ui, [address_of(asked)], |ui| {
        confirm::show_removal(ui, config, &title, &question, about)
    })?;
    view.removing = None;
    (answer == RemovalAnswer::Remove).then_some(VariantWish::Remove(RemoveVariant {
        variant: asked,
        at: stood.at,
        into_at: stood.into_at,
    }))
}

enum NameAnswer {
    Typing,
    Dropped,
    Given(VariantWish),
}

/// `usual` — как ветку назовут, если человек ничего не напишет.
fn ask_name(ui: &mut Ui, config: &AppConfig, naming: &mut Naming, usual: &str) -> NameAnswer {
    let (title, deed, names) = match naming.of {
        NamingOf::New => (
            "New variant",
            "Create",
            &["variant.make", "variant.choose"][..],
        ),
        NamingOf::Known(..) => ("Rename the variant", "Rename", &["variant.rename"][..]),
    };
    let mut is_done = false;
    let mut is_dropped = false;
    let whom = match naming.of {
        // Её ещё нет, и звать её некак.
        NamingOf::New => None,
        NamingOf::Known(variant, _) => Some(address_of(variant)),
    };
    let onward = Onward::from_here(ui);
    let in_question = Onward::from_here(ui);
    let modal = dialog(Id::new("variant_name"), config).show(ui.ctx(), |ui| {
        ui.set_width(WIDTH);
        ui.label(fonts::strong(title, TITLE, config.theme.text_primary));
        if naming.of == NamingOf::New {
            ui.add_space(6.0);
            let about = "A copy to try things in. The project you see now stays as it is.";
            ui.colored_label(config.theme.text_secondary, about);
        }
        ui.add_space(10.0);
        let field = TextEdit::singleline(&mut naming.text)
            .char_limit(LONGEST)
            .hint_text(usual)
            .desired_width(f32::INFINITY)
            .min_size(Vec2::new(0.0, BUTTON_HEIGHT))
            .vertical_align(Align::Center);
        let field = ui.add(field);
        field.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "Variant name"));
        let field = field.leads_to(names);
        if std::mem::take(&mut naming.is_fresh) {
            field.request_focus();
            // Набранное сразу заменяет прежнее имя.
            select_all(ui.ctx(), field.id, &naming.text);
        }
        let is_entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        ui.add_space(14.0);
        // Новую назовёт и редактор, а у знакомой пустое имя вместо прежнего — ошибка.
        let ready = if naming.of != NamingOf::New && naming.text.trim().is_empty() {
            Availability::disabled("Type a name first.")
        } else {
            Availability::enabled()
        };
        let size = Vec2::new(ui.available_width(), BUTTON_HEIGHT);
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |line| {
            line.spacing_mut().item_spacing.x = 8.0;
            let main = labelled_button(line, None, deed, ButtonLook::Contrast, ready, config)
                .leads_to(names);
            is_done = (main.clicked() || is_entered) && ready.is_enabled();
            let look = ButtonLook::Raised;
            let cancel = Availability::enabled();
            is_dropped = labelled_button(line, None, "Cancel", look, cancel, config).clicked();
        });
    });
    onward.belongs_to(ui, whom);
    in_question.belongs_to(ui, [deed::QUESTION]);
    if is_done {
        let name = naming.text.trim().to_owned();
        return NameAnswer::Given(match naming.of {
            NamingOf::New => VariantWish::Make((!name.is_empty()).then_some(name)),
            NamingOf::Known(variant, at) => {
                VariantWish::Rename(RenameVariant { variant, name, at })
            }
        });
    }
    if is_dropped || modal.should_close() {
        NameAnswer::Dropped
    } else {
        NameAnswer::Typing
    }
}
