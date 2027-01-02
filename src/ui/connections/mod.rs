//! Чужие программы: страница «Connections» в настройках и плашка с их просьбой поверх редактора.
mod action_words;
mod bounds;
mod clients;
mod question;
mod rights;
mod roles;
mod undoing;
pub(crate) mod words;

pub use question::show as show_question;
pub use words::{edit as edit_words, touched as touched_words};

use crate::preferences::touched::Touched;
use crate::{
    config::AppConfig,
    session::door::{
        Access, ConnectorView, DoorAction, DoorSettings, DoorView, EngineeringAnswer,
        EngineeringLine, Level, Profile, RoleView, SettingsAccess, Subject,
    },
    state::connections::{ConnectionsPage, ConnectorPast, NewSecret},
    theme::{fonts, shape::CONTROL_RADIUS},
    ui::settings::{
        SettingsAction,
        rows::{hint, line, row, switch, wide},
    },
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        segmented::segmented,
    },
    workspace::WorkspaceAction,
};
use egui::{
    Align, ComboBox, Frame, Label, Layout, Margin, RichText, Sense, Stroke, TextEdit, Ui, Vec2,
    WidgetInfo, WidgetType,
};
use protocol::{ConnectorId, Decision, Grant, Reach, Revision, Right};
use std::time::{SystemTime, UNIX_EPOCH};

const SEGMENTS_WIDTH: f32 = 350.0;
const FIELD_WIDTH: f32 = 250.0;
const FIELD_HEIGHT: f32 = 26.0;
const DOT: f32 = 8.0;
const HOUR: u64 = 60 * 60;

/// Просьбы страницы, которые исполняет приложение.
#[derive(Debug, Clone, PartialEq)]
pub enum ConnectionsAction {
    Ask(DoorAction),
    /// Выбрать папку, где этой программе можно читать и писать.
    ChooseFolder(ConnectorId),
    /// Отменить правку этой программы: одну или вместе со всеми её следующими.
    Revert {
        connector: ConnectorId,
        edit: Revision,
        reach: Reach,
    },
}

/// Что страница читает в одном кадре.
#[derive(Clone, Copy)]
pub struct ConnectionsView<'a> {
    pub door: &'a DoorView,
    /// Правки той программы, чей список раскрыт.
    pub past: Option<&'a ConnectorPast>,
}

pub fn show(
    ui: &mut Ui,
    config: &AppConfig,
    settings: &DoorSettings,
    ConnectionsView { door: view, past }: ConnectionsView<'_>,
    page: &mut ConnectionsPage,
) -> Vec<SettingsAction> {
    let mut asked = Vec::new();
    let mut wanted = settings.clone();
    // Полоса прокрутки окна лежит поверх содержимого: правые кнопки от неё отодвинуты.
    let gutter = ui.spacing().scroll.bar_width + ui.spacing().item_spacing.x;
    let margin = Margin {
        right: gutter.ceil() as i8,
        ..Margin::ZERO
    };
    Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.colored_label(config.theme.text_secondary, words::ABOUT);
        ui.add_space(8.0);
        gates(ui, config, view, &mut wanted);
        if let Some(why) = view.problem.as_ref().or(page.problem.as_ref()) {
            ui.colored_label(config.theme.accent, why);
            ui.add_space(6.0);
            page.is_problem_unseen = false;
        }
        // Удалить программу могли и здесь, и из командной строки: её секрет уже никого не пустит.
        let is_known = |new: &mut NewSecret| {
            let mut known = view.connectors.iter();
            known.any(|known| known.connector.id == new.connector)
        };
        page.secret.take_if(|new| !is_known(new));
        if let Some(secret) = &page.secret
            && secret_card(ui, config, secret)
        {
            page.secret = None;
        }
        for connector in &view.connectors {
            // Кнопки одинаковы у всех карточек: без имени egui спутал бы их.
            ui.push_id(connector.connector.id.as_str(), |ui| {
                card(ui, config, (connector, past, &view.roles), page, &mut asked);
            });
            ui.add_space(6.0);
        }
        if view.connectors.is_empty() {
            ui.colored_label(config.theme.text_secondary, words::NOBODY);
            ui.add_space(6.0);
        }
        adding(ui, config, page, &mut asked);
        roles::list(ui, config, view, page, &mut asked);
        turned_away(ui, config, view, &mut asked);
    });
    let asked = asked.into_iter().map(SettingsAction::Connections);
    let mut actions: Vec<_> = asked.collect();
    if let Some(touched) = Touched::between(settings.clone(), wanted) {
        // Настройка идёт тем же входом, что и остальные настройки окна.
        let change = WorkspaceAction::SetDoor(Box::new(touched));
        actions.push(SettingsAction::Workspace(change));
    }
    actions
}

fn gates(ui: &mut Ui, config: &AppConfig, view: &DoorView, wanted: &mut DoorSettings) {
    if switch(ui, config, "Programs on this computer", wanted.local) {
        wanted.local = !wanted.local;
    }
    let closed = "Closed: no program can connect.";
    hint(ui, config, &words::gate(&view.local, closed));
    if switch(ui, config, "Pages in a browser", wanted.web) {
        wanted.web = !wanted.web;
    }
    let closed = "Closed: no page can connect. When open, only this computer can reach it.";
    hint(ui, config, &words::gate(&view.web, closed));
}

fn frame(config: &AppConfig, edge: egui::Color32) -> Frame {
    Frame::new()
        .fill(config.theme.card_bg)
        .stroke(Stroke::new(1.0, edge))
        .corner_radius(CONTROL_RADIUS)
        .inner_margin(10)
}

fn button(ui: &mut Ui, config: &AppConfig, label: &str) -> bool {
    let ready = Availability::enabled();
    labelled_button(ui, None, label, ButtonLook::Raised, ready, config).clicked()
}

/// Имя и секрет новой программы. Отвечает, закрыли ли карточку: больше секрета не увидеть.
fn secret_card(ui: &mut Ui, config: &AppConfig, new: &NewSecret) -> bool {
    let mut is_done = false;
    frame(config, config.theme.accent).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.colored_label(config.theme.text_primary, words::SECRET_ONCE);
        ui.add_space(6.0);
        for (label, text) in [
            ("Name", new.connector.as_str()),
            ("Secret", new.secret.reveal()),
        ] {
            line(ui, |line| {
                line.colored_label(config.theme.text_secondary, label);
                line.with_layout(Layout::right_to_left(Align::Center), |end| {
                    if button(end, config, &format!("Copy {}", label.to_lowercase())) {
                        end.ctx().copy_text(text.to_owned());
                    }
                    // Секрет длиннее карточки. Целиком его никто не читает, а кнопка обязана остаться на виду.
                    let shown = Label::new(RichText::new(text).monospace()).truncate();
                    end.with_layout(Layout::left_to_right(Align::Center), |rest| rest.add(shown));
                });
            });
        }
        ui.add_space(4.0);
        is_done = button(ui, config, "Done");
    });
    ui.add_space(6.0);
    is_done
}

fn card(
    ui: &mut Ui,
    config: &AppConfig,
    (view, past, roles): (&ConnectorView, Option<&ConnectorPast>, &[RoleView]),
    page: &mut ConnectionsPage,
    asked: &mut Vec<ConnectionsAction>,
) {
    let theme = &config.theme;
    let id = &view.connector.id;
    let is_open = page.open.as_ref() == Some(id);
    frame(config, theme.panel_edge).show(ui, |ui| {
        ui.set_width(ui.available_width());
        line(ui, |line| {
            let (dot, _) = line.allocate_exact_size(Vec2::splat(DOT), Sense::hover());
            let color = if view.clients.is_empty() {
                theme.text_disabled
            } else {
                theme.accent
            };
            line.painter().circle_filled(dot.center(), DOT / 2.0, color);
            let name = fonts::strong(&view.connector.name, 13.0, theme.text_primary);
            titled_line(line, name, |end| {
                if button(end, config, if is_open { "Close" } else { "Change…" }) {
                    page.open = (!is_open).then(|| id.clone());
                    page.name.clear();
                    page.all_rights = false;
                    page.limited = None;
                }
                let is_on = view.connector.is_on;
                if !is_on && button(end, config, "Turn on") {
                    asked.push(ConnectionsAction::Ask(DoorAction::LetIn(id.clone())));
                }
                // Пока «включить» пишут, на карточке «выключен», а передумать должно быть чем.
                let program = words::row_state(&view.unwritten, &Subject::Program);
                if (is_on || program == words::RowState::Unsettled)
                    && button(end, config, "Turn off")
                {
                    asked.push(ConnectionsAction::Ask(DoorAction::Disconnect(id.clone())));
                }
                if let Some(mark) = mark(view, |subject| *subject == Subject::Program) {
                    end.colored_label(theme.text_secondary, mark);
                }
            });
        });
        ui.colored_label(theme.text_secondary, standing(view));
        if words::is_unsaved(view, |_| true) {
            hint(ui, config, words::NOT_SAVED_MEANS);
        }
        if view.connector.engineering == EngineeringLine::Undecided {
            engineering_line(ui, config, id, asked);
            marks(ui, config, view, |subject| {
                *subject == Subject::Right(Right::Engineering)
            });
        }
        if let Some(deed) = &view.last_deed {
            ui.colored_label(theme.text_secondary, words::deed(deed, SystemTime::now()));
        }
        if !view.people.is_empty() {
            ui.add_space(4.0);
            undoing::show(ui, config, id, page, past, asked);
        }
        if is_open {
            ui.add_space(6.0);
            details(ui, config, (view, roles), page, asked);
        }
    });
}

/// Коннектору из прежней версии: почему он перестал менять часть настроек, и кнопки, которыми это решают.
fn engineering_line(
    ui: &mut Ui,
    config: &AppConfig,
    id: &ConnectorId,
    asked: &mut Vec<ConnectionsAction>,
) {
    ui.horizontal_wrapped(|line| {
        line.colored_label(config.theme.text_primary, words::ENGINEERING_NOW);
        for (label, answer) in [
            ("Allow it", EngineeringAnswer::Allow),
            ("Keep as is", EngineeringAnswer::KeepAsIs),
        ] {
            if button(line, config, label) {
                asked.push(ConnectionsAction::Ask(DoorAction::SettleEngineering {
                    connector: id.clone(),
                    answer,
                }));
            }
        }
    });
}

/// Подключён ли он, что ему можно и сколько раз отказали.
fn standing(view: &ConnectorView) -> String {
    let mut parts = Vec::new();
    parts.push(if !view.connector.is_on {
        "turned off".to_owned()
    } else if view.clients.is_empty() {
        match view.last_seen {
            Some(seen) => {
                let past = UNIX_EPOCH + std::time::Duration::from_secs(seen);
                let past = SystemTime::now().duration_since(past).unwrap_or_default();
                format!("last seen {}", words::ago(past))
            }
            None => "never connected".to_owned(),
        }
    } else {
        "connected".to_owned()
    });
    // Роль называют по имени, поэтому строчными пишут только ступень.
    parts.push(match (&view.role, &view.access) {
        (Some(role), _) => format!("role {role}"),
        (None, Some(access)) => {
            let level = access.level.title().to_lowercase();
            match access.beyond_the_step() {
                0 => level,
                1 => format!("{level} and 1 more right"),
                more => format!("{level} and {more} more rights"),
            }
        }
        (None, None) => "custom".to_owned(),
    });
    let refusals = view.clients.iter().flat_map(|client| &client.refusals);
    let refused: u64 = refusals.map(|note| note.times).sum();
    if refused > 0 {
        parts.push(words::refused(refused));
    }
    parts.extend(view.connector.profile.proven().note().map(str::to_owned));
    parts.join(" · ")
}

fn details(
    ui: &mut Ui,
    config: &AppConfig,
    (view, roles): (&ConnectorView, &[RoleView]),
    page: &mut ConnectionsPage,
    asked: &mut Vec<ConnectionsAction>,
) {
    naming(ui, config, view, page, asked);
    clients::show(ui, config, view, page, asked);
    match &view.role {
        Some(role) => worn_role(ui, config, view, role, asked),
        None => steps(ui, config, view, asked),
    }
    pages(ui, config, view, page, asked);
    let label = match page.all_rights {
        true => words::HIDE_RIGHTS,
        false => words::ALL_RIGHTS,
    };
    if button(ui, config, label) {
        page.all_rights = !page.all_rights;
    }
    if page.all_rights {
        roles::of_connector(ui, config, (view, roles), page, asked);
        rights::of_connector(ui, config, view, asked);
    }
    buttons(ui, config, view, asked);
}

/// Чем отметить строку: отнятое по ней не записалось, или её сейчас пишут.
fn mark(view: &ConnectorView, is_about: impl Fn(&Subject) -> bool) -> Option<&'static str> {
    if words::is_unsaved(view, &is_about) {
        return Some(words::NOT_SAVED);
    }
    words::is_saving(&view.unwritten, is_about).then_some(words::SAVING)
}

/// То же отдельной строчкой под строкой карточки.
fn marks(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    is_about: impl Fn(&Subject) -> bool,
) {
    if let Some(mark) = mark(view, is_about) {
        hint(ui, config, mark);
    }
}

/// Первый уровень у программы с ролью: права идут из неё, а свои отличия правят в полном списке.
fn worn_role(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    role: &str,
    asked: &mut Vec<ConnectionsAction>,
) {
    let mut is_taken_off = false;
    wrapped_row(ui, config, "It may", |line| {
        is_taken_off = button(line, config, words::TAKE_OFF_ROLE);
        let color = config.theme.text_primary;
        line.colored_label(color, format!("What role “{role}” allows"));
    });
    let own = view.connector.grants.len();
    if own > 0 {
        hint(
            ui,
            config,
            &format!("Its own changes on top: {own}. See all rights."),
        );
    }
    // Без папок роль с файлами не открывает ничего.
    program_bounds(ui, config, view, asked);
    if is_taken_off {
        asked.push(ConnectionsAction::Ask(DoorAction::Wear {
            connector: view.connector.id.clone(),
            role: None,
        }));
    }
}

/// Срок и папки там, где ступени нет или она их не открывает: принадлежат они программе и видны всегда.
fn program_bounds(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    asked: &mut Vec<ConnectionsAction>,
) {
    term(ui, config, view, asked);
    bounds::files(ui, config, view, asked);
}

/// Срок — отдельная просьба: она не называет прав, поэтому не трогает ни выдач, ни запомненных ответов. Просят о нём одинаково со ступенью и без неё.
fn term(ui: &mut Ui, config: &AppConfig, view: &ConnectorView, asked: &mut Vec<ConnectionsAction>) {
    let clicked = bounds::works(ui, config, view.connector.until);
    marks(ui, config, view, |subject| *subject == Subject::Term);
    let ends_sooner =
        |grant: &Grant| grant.decision != Decision::Deny && grant.scope.until.is_some();
    if view.connector.grants.iter().any(ends_sooner) {
        hint(ui, config, words::OWN_TERMS);
    }
    let row = words::row_state(&view.unwritten, &Subject::Term);
    if let Some(until) = words::worth_asking(clicked, Some(&view.connector.until), row) {
        let connector = view.connector.id.clone();
        asked.push(ConnectionsAction::Ask(DoorAction::SetUntil {
            connector,
            until,
        }));
    }
}

/// Первый уровень: ступени и то, что выбирают вместе с ними.
fn steps(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    asked: &mut Vec<ConnectionsAction>,
) {
    let before = view.access.clone();
    let mut access = before
        .clone()
        .unwrap_or_else(|| Access::usual(Level::NoAccess));
    let mut level = before.as_ref().map(|access| access.level);
    let mut clicked = None;
    row(ui, config, "It may", |knob| {
        wide(knob, SEGMENTS_WIDTH, |knob| {
            let choices = Level::ALL.map(|level| (Some(level), level.title()));
            clicked = segmented(knob, &choices, &mut level, config).flatten();
        });
    });
    hint(ui, config, level.map_or(words::CUSTOM, Level::hint));
    // Ступень говорит о тех правах, у которых своего переключателя нет.
    marks(ui, config, view, |subject| match subject {
        Subject::Step => true,
        Subject::Right(right) => !Access::has_own_switch(*right),
        _ => false,
    });
    let Some(level) = level else {
        return program_bounds(ui, config, view, asked);
    };
    if before.as_ref().map(|access| access.level) != Some(level) {
        access = Access::stepped(before.as_ref(), level, &view.connector);
    }
    if level > Level::NoAccess {
        limits(ui, config, view, &mut access, asked);
    } else {
        program_bounds(ui, config, view, asked);
    }
    let mut edits = access.page_edits(before.as_ref(), &view.connector);
    // Щелчок по показанной ступени, пока о другой ещё пишут: различий с показанным нет, а просьба есть.
    let is_again = clicked == Some(level) && before.is_some_and(|own| own.level == level);
    if is_again && words::row_state(&view.unwritten, &Subject::Step) == words::RowState::Unsettled {
        edits.push(DoorAction::ChooseStep {
            connector: view.connector.id.clone(),
            level,
        });
    }
    asked.extend(edits.into_iter().map(ConnectionsAction::Ask));
}

/// Имя коннектора: им редактор называет программу в просьбах.
fn naming(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    page: &mut ConnectionsPage,
    asked: &mut Vec<ConnectionsAction>,
) {
    row(ui, config, "Name", |line| {
        let known = &view.connector.name;
        text_field(line, &mut page.name, known, "New name");
        let name = page.name.trim();
        if button(line, config, "Rename") && !name.is_empty() && name != known {
            asked.push(ConnectionsAction::Ask(DoorAction::Rename {
                connector: view.connector.id.clone(),
                name: name.to_owned(),
            }));
            page.name.clear();
        }
    });
}

fn limits(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    access: &mut Access,
    asked: &mut Vec<ConnectionsAction>,
) {
    let shown = access.export;
    let mut clicked = None;
    row(ui, config, "Export video", |knob| {
        wide(knob, SEGMENTS_WIDTH, |knob| {
            let choices = [
                (Decision::Deny, "No"),
                (Decision::Ask, "Ask me"),
                (Decision::Allow, "Yes"),
            ];
            clicked = segmented(knob, &choices, &mut access.export, config);
        });
    });
    // Щелчок по показанному, пока строку пишут: `page_edits` различий не увидит.
    let row = words::row_state(&view.unwritten, &Subject::Right(Right::Export));
    if clicked == Some(shown) && row == words::RowState::Unsettled {
        asked.push(ConnectionsAction::Ask(DoorAction::SetRight {
            connector: view.connector.id.clone(),
            right: Right::Export,
            choice: rights::choice_of(shown),
        }));
    }
    let about = |right: Right| move |subject: &Subject| *subject == Subject::Right(right);
    marks(ui, config, view, about(Right::Export));
    term(ui, config, view, asked);
    let settings = access.settings;
    if switch(ui, config, words::SEE_SETTINGS, settings.sees()) {
        access.settings = match settings.sees() {
            true => SettingsAccess::Closed,
            false => SettingsAccess::See,
        };
    }
    if switch(ui, config, words::CHANGE_SETTINGS, settings.changes()) {
        // Менять вслепую нельзя, поэтому одно право включает и другое. А видеть можно и не меняя.
        access.settings = match settings.changes() {
            true => SettingsAccess::See,
            false => SettingsAccess::Change,
        };
    }
    marks(ui, config, view, about(Right::ReadSettings));
    marks(ui, config, view, about(Right::ChangeSettings));
    hint(ui, config, words::ABOUT_SETTINGS);
    if switch(ui, config, words::CHANGE_SHELVES, access.shelves.is_yes()) {
        access.shelves = access.shelves.reversed();
    }
    marks(ui, config, view, about(Right::ChangeShelves));
    hint(ui, config, words::ABOUT_SHELVES);
    if switch(ui, config, words::OWN_EFFECTS, access.own_effects.is_yes()) {
        access.own_effects = access.own_effects.reversed();
    }
    marks(ui, config, view, about(Right::CompileShaders));
    if switch(ui, config, words::DOWNLOAD_MODELS, access.models.is_yes()) {
        access.models = access.models.reversed();
    }
    marks(ui, config, view, about(Right::Network));
    hint(ui, config, words::ABOUT_MODELS);
    bounds::files(ui, config, view, asked);
}

/// Адреса страниц. Программе вне браузера они не нужны, поэтому поле есть только у сетевых заготовок или когда адрес уже назван.
fn pages(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    page: &mut ConnectionsPage,
    asked: &mut Vec<ConnectionsAction>,
) {
    let known = &view.connector.pages;
    let is_local = matches!(
        view.connector.profile,
        Profile::LocalProgram | Profile::CodingAgent
    );
    if is_local && known.is_empty() {
        return;
    }
    let id = &view.connector.id;
    row(ui, config, "Pages", |line| {
        text_field(
            line,
            &mut page.address,
            "http://localhost:5173",
            "Address of a page",
        );
        let is_typed = !page.address.trim().is_empty();
        if button(line, config, "Add page") && is_typed {
            asked.push(ConnectionsAction::Ask(DoorAction::AddPage {
                connector: id.clone(),
                page: std::mem::take(&mut page.address).trim().to_owned(),
            }));
        }
    });
    for (number, address) in known.iter().enumerate() {
        ui.push_id(("page", number), |ui| {
            wrapped_row(ui, config, "", |line| {
                if button(line, config, "Remove") {
                    asked.push(ConnectionsAction::Ask(DoorAction::RemovePage {
                        connector: id.clone(),
                        page: address.clone(),
                    }));
                }
                line.colored_label(config.theme.text_secondary, address);
                if let Some(mark) = words::removed(view, &Subject::Page(address.clone())) {
                    line.colored_label(config.theme.text_secondary, mark);
                }
            });
        });
    }
    // Добавляемого адреса в списке ещё нет: о нём говорят под списком, чтобы строки не съезжали.
    marks(
        ui,
        config,
        view,
        |subject| matches!(subject, Subject::Page(page) if !known.contains(page)),
    );
}

fn buttons(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ConnectorView,
    asked: &mut Vec<ConnectionsAction>,
) {
    let id = &view.connector.id;
    marks(ui, config, view, |subject| *subject == Subject::Secret);
    ui.add_space(4.0);
    ui.horizontal(|line| {
        if button(line, config, "New secret") {
            asked.push(ConnectionsAction::Ask(DoorAction::ReplaceSecret(
                id.clone(),
            )));
        }
        if button(line, config, "Remove for good") {
            asked.push(ConnectionsAction::Ask(DoorAction::Remove(id.clone())));
        }
    });
}

/// Строка настроек, ручки которой переносятся ниже, когда рядом не помещаются: ширину страницы задаёт окно, а не они.
fn wrapped_row(ui: &mut Ui, config: &AppConfig, label: &str, knobs: impl FnOnce(&mut Ui)) {
    row(ui, config, label, |knob| {
        aligned(knob);
        knob.horizontal_wrapped(knobs);
    });
}

/// Строка со списком или кнопками: без этого egui ставит список ниже подписи слева.
fn aligned(knob: &mut Ui) {
    knob.spacing_mut().interact_size.y = FIELD_HEIGHT;
}

/// Заголовок карточки: кнопки справа занимают своё место первыми, длинное имя обрезается в остатке.
fn titled_line(line: &mut Ui, name: RichText, buttons: impl FnOnce(&mut Ui)) {
    line.with_layout(Layout::right_to_left(Align::Center), |end| {
        buttons(end);
        end.with_layout(Layout::left_to_right(Align::Center), |rest| {
            rest.add(Label::new(name).truncate());
        });
    });
}

fn text_field(ui: &mut Ui, text: &mut String, example: &str, label: &str) {
    let field = TextEdit::singleline(text)
        .hint_text(example)
        .desired_width(FIELD_WIDTH)
        .min_size(Vec2::new(0.0, FIELD_HEIGHT))
        .vertical_align(Align::Center);
    let field = ui.add(field);
    field.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, label));
}

fn adding(
    ui: &mut Ui,
    config: &AppConfig,
    page: &mut ConnectionsPage,
    asked: &mut Vec<ConnectionsAction>,
) {
    let Some(profile) = &mut page.adding else {
        if button(ui, config, "Add connection…") {
            page.adding = Some(Profile::LocalProgram);
            page.name.clear();
        }
        return;
    };
    let mut is_over = false;
    frame(config, config.theme.panel_edge).show(ui, |ui| {
        ui.set_width(ui.available_width());
        row(ui, config, "Who is it", |knob| {
            aligned(knob);
            let list = ComboBox::from_id_salt("new_profile").selected_text(profile.title());
            list.width(FIELD_WIDTH).show_ui(knob, |list| {
                for one in Profile::ALL {
                    list.selectable_value(profile, one, one.title());
                }
            });
        });
        let note = profile.proven().note();
        let note = note.map(|note| format!(" ({note})")).unwrap_or_default();
        hint(ui, config, &format!("{}{note}", profile.hint()));
        row(ui, config, "Name", |knob| {
            text_field(
                knob,
                &mut page.name,
                profile.title(),
                "Name of the connection",
            );
        });
        ui.horizontal(|line| {
            if button(line, config, "Add") {
                let typed = page.name.trim();
                let name = if typed.is_empty() {
                    profile.title()
                } else {
                    typed
                };
                asked.push(ConnectionsAction::Ask(DoorAction::Add {
                    name: name.to_owned(),
                    profile: *profile,
                }));
                is_over = true;
            }
            is_over |= button(line, config, "Cancel");
        });
    });
    if is_over {
        page.adding = None;
    }
}

fn turned_away(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DoorView,
    asked: &mut Vec<ConnectionsAction>,
) {
    if view.turned_away.is_empty() {
        return;
    }
    let theme = &config.theme;
    ui.add_space(12.0);
    line(ui, |line| {
        line.label(fonts::strong("Not let in", 14.0, theme.text_primary));
        line.with_layout(Layout::right_to_left(Align::Center), |end| {
            if button(end, config, "Clear") {
                asked.push(ConnectionsAction::Ask(DoorAction::ForgetTurnedAway));
            }
        });
    });
    for one in view.turned_away.iter().rev() {
        let past = SystemTime::now()
            .duration_since(one.last)
            .unwrap_or_default();
        let who = one.page.as_ref().map(ToString::to_string);
        let who = who.or_else(|| one.connector.as_ref().map(|id| id.as_str().to_owned()));
        let who = who.map(|who| format!(" · {who}")).unwrap_or_default();
        let times = if one.times > 1 {
            format!(" · {} times", one.times)
        } else {
            String::new()
        };
        let line = format!(
            "{}{who}{times} · {}",
            words::turned_away(one.why),
            words::ago(past)
        );
        ui.colored_label(theme.text_secondary, line);
    }
}
