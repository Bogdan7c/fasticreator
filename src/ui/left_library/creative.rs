//! Плитки каталога: титры, эффекты, цвет и переходы.
//!
//! Нажатие превращается в [`LibraryAction`]; к какому клипу его применить, решает приложение.

use super::{LibraryAction, hover_preview, labelled_icon_button, own_effects, templates, tile_art};
use crate::config::AppConfig;
use crate::effect_library::{EffectLibrary, MAX_LUTS, OwnEffect, OwnLut};
use crate::library::search::{Facts, relevance};
use crate::library::{
    CardKey, CreativeEntry, CreativeGroup, GroupOwner, LibraryTab, Shelves, catalog,
};
use crate::model::{effects::EffectTarget, sound_nodes};
use crate::state::UiState;
use crate::state::effect_tile::{EffectTile, TileKey};
use crate::template_shelf::{ShelvedTemplate, TemplateTrouble};
use crate::theme::shape::{CARD_RADIUS, icon_in};
use crate::ui::{effect_menu, notices};
use crate::widgets::chrome::report_button_accessibility;
use crate::widgets::clicks::Clicks as _;
use crate::widgets::control::{Availability, allocate_control};
use crate::widgets::deed::{LeadsTo as _, Onward};
use crate::widgets::icons::{IconKind, draw_icon};
use crate::widgets::menu::menu_row;
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align, Layout};
use egui::{
    FontId, LayerId, Order, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use std::iter;
use std::{borrow::Cow, collections::HashMap};

/// Уже плитка не бывает; лишняя ширина панели делится между плитками поровну.
const MIN_TILE_WIDTH: f32 = 92.0;
/// Высота картинки плитки к ширине.
pub const TILE_RATIO: f32 = 54.0 / 92.0;
const LABEL_HEIGHT: f32 = 20.0;
const GAP: f32 = 8.0;
const GHOST_OFFSET: Vec2 = Vec2::new(12.0, 12.0);
const STAR: f32 = 20.0;
const STAR_INSET: f32 = 4.0;
const GHOST_SCALE: f32 = 0.7;

/// Чем подсвечена плитка выбранной графики.
const CHOSEN_EDGE: f32 = 2.0;

/// Нарисованный каталог.
pub(super) struct Catalogue {
    /// Выбранная карточка проекта, если её плитка здесь есть.
    pub(super) chosen: Option<CardKey>,
}

/// Рисует каталог вкладки. `None` — у вкладки каталога нет, её рисуют карточки файлов.
pub(super) fn show(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) -> Option<Catalogue> {
    let shelves = shelves(state);
    let groups = catalog(state.library.tab, shelves);
    if groups.is_empty() {
        return None;
    }
    let mut chosen = None;
    let search = state.library.query.search.trim();
    ScrollArea::vertical()
        .id_salt("creative_catalog")
        // Иначе в низком окне список распирает панель, и она заезжает на таймлайн.
        .min_scrolled_height(0.0)
        .auto_shrink([false, false])
        .show(ui, |list| {
            let mut found = false;
            // Поиск и так ставит нужное первым: избранное повторило бы найденное.
            let repeats =
                |group: &CreativeGroup| group.owner == GroupOwner::Favorites && !search.is_empty();
            for group in groups.into_iter().filter(|group| !repeats(group)) {
                let shown = GroupTiles::of(group, state.library.tab, shelves, search);
                found |= !shown.is_empty();
                chosen = chosen.or(show_group(list, &shown, state, config, actions));
            }
            if state.library.tab == LibraryTab::Color && state.effects.luts().has_more() {
                let text = format!("Only the first {MAX_LUTS} LUTs are shown.");
                list.colored_label(config.theme.text_secondary, text);
            }
            if !found && !search.is_empty() {
                list.colored_label(config.theme.text_secondary, "Nothing found.");
            }
        });
    Some(Catalogue { chosen })
}

pub(super) fn shelves(state: &UiState) -> Shelves<'_> {
    Shelves {
        styles: &state.title_styles,
        effects: &state.effects,
        favorites: &state.library.favorites,
        drawings: &state.library.drawings,
        templates: &state.library.templates.all,
        shelf: state.library.effect_shelf,
        audio: state.library.audio_shelf,
    }
}

/// Из чего складывается плитка: что лежит на полках и готовые картинки к нему.
#[derive(Clone, Copy)]
pub(super) struct TileSource<'a> {
    pub(super) shelves: Shelves<'a>,
    pub(super) pictures: &'a HashMap<TileKey, EffectTile>,
}

fn tile_source(state: &UiState) -> TileSource<'_> {
    TileSource {
        shelves: shelves(state),
        pictures: &state.effect_tiles,
    }
}

/// Плитки раздела, которые прошли поиск.
struct GroupTiles<'a> {
    title: Cow<'static, str>,
    owner: GroupOwner,
    entries: Vec<CreativeEntry>,
    /// Папки без единой рабочей версии: класть на клип нечего, но сказать о них надо.
    broken: Vec<&'a OwnEffect>,
    is_searched: bool,
}

impl<'a> GroupTiles<'a> {
    fn of(group: CreativeGroup, tab: LibraryTab, shelves: Shelves<'a>, search: &str) -> Self {
        // Раздел неизвестен, пока описание не прочитано: такие папки лежат на вкладке эффектов.
        let shows_broken = group.owner == GroupOwner::User && tab == LibraryTab::Effects;
        let own = shelves.effects.own().iter().filter(|_| shows_broken);
        let is_broken = |own: &&OwnEffect| own.effect().is_none() && own.problem().is_some();
        let mut entries = group.entries;
        if !search.is_empty() {
            let mut found: Vec<_> = entries
                .into_iter()
                .filter_map(|entry| Some((relevance(search, &entry.facts(shelves))?, entry)))
                .collect();
            // Самое похожее первым; равные остаются в порядке каталога.
            found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
            entries = found.into_iter().map(|(_, entry)| entry).collect();
        }
        let named = |own: &&OwnEffect| {
            let facts = Facts {
                name: own.folder(),
                ..Facts::default()
            };
            relevance(search, &facts).is_some()
        };
        Self {
            title: group.title,
            owner: group.owner,
            entries,
            broken: own.filter(is_broken).filter(named).collect(),
            is_searched: !search.is_empty(),
        }
    }

    fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.broken.is_empty()
    }
}

/// Отдаёт выбранную карточку проекта, если её плитка в этом разделе.
fn show_group(
    list: &mut Ui,
    group: &GroupTiles<'_>,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) -> Option<CardKey> {
    let has_button = matches!(
        group.owner,
        GroupOwner::User | GroupOwner::Drawings | GroupOwner::Templates
    );
    if group.is_empty() && (group.is_searched || !has_button) {
        return None;
    }
    let mut chosen = None;
    match group.owner {
        GroupOwner::Program | GroupOwner::Favorites | GroupOwner::Tables => {
            list.colored_label(config.theme.text_secondary, group.title.as_ref());
        }
        GroupOwner::Drawings => drawings_heading(list, group, config, actions),
        GroupOwner::Templates => {
            let unreadable = state.library.templates.unreadable.as_deref();
            templates::heading(
                list,
                &group.title,
                group.is_empty(),
                unreadable,
                config,
                actions,
            );
        }
        GroupOwner::User => {
            let is_empty = group.is_empty();
            own_effects::heading(
                list,
                &group.title,
                &state.effects,
                is_empty,
                config,
                actions,
            );
        }
    }
    list.add_space(4.0);
    let width = tile_width(list.available_width());
    let selected = state.selection().clips().len();
    list.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(GAP);
        for &entry in &group.entries {
            let effect = entry.effect_id();
            let own = effect.and_then(|id| state.effects.own_effect(id));
            let onward = Onward::from_here(row);
            let tile = tile(row, entry, width, tile_source(state), config);
            if let CreativeEntry::Drawing(compound) = entry
                && let card = CardKey::Compound(compound)
                && state.library.is_card_selected(card)
            {
                let art = Rect::from_min_size(tile.rect.min, art_size(width));
                let edge = Stroke::new(CHOSEN_EDGE, config.theme.accent);
                row.painter()
                    .rect_stroke(art, CARD_RADIUS, edge, StrokeKind::Inside);
                chosen = Some(card);
            }
            if let Some(id) = effect
                && favorite_star(row, &tile, state.library.favorites.contains(&id), config)
            {
                actions.push(LibraryAction::ToggleFavorite { effect: id });
            }
            let action = action_for(entry);
            let tile = tile.leads_to(action.leads_to()).about(action.at_playhead());
            if tile.clicked() && !tile.was_double_clicked() {
                actions.push(action_for(entry));
            }
            let changes_picture = match entry {
                CreativeEntry::Effect { target, .. } => target == EffectTarget::Picture,
                CreativeEntry::Lut(_) => true,
                _ => false,
            };
            let is_previewed = state.library.hover_previews && changes_picture;
            if is_previewed && hover_preview::is_due(&tile, config) {
                actions.push(LibraryAction::PreviewEffect { entry });
            }
            let template = match entry {
                CreativeEntry::Template(key) => shelves(state).template(key),
                _ => None,
            };
            match template {
                Some(template) => templates::menu(&tile, template, config, actions),
                None => show_menu(&tile, entry, &state.effects, selected, config, actions),
            }
            let named = || match (template, entry) {
                (Some(template), _) => Some(template.name.clone()),
                (None, CreativeEntry::Drawing(own)) => {
                    Some(protocol::ObjectId::Compound(own.value()).to_string())
                }
                (None, _) => effect.map(|own| own.as_str().to_owned()),
            };
            onward.belongs_to(row, iter::once_with(named).flatten());
            tile.on_hover_ui(|tip| {
                if let Some(effect) = effect.and_then(|id| state.effects.effect(id)) {
                    tip.label(effect.about());
                }
                if let CreativeEntry::Instrument(kind) = entry
                    && let Some(node) = sound_nodes::instrument(kind.as_str())
                {
                    tip.label(node.about());
                }
                let table = own_table(entry, &state.effects);
                if let Some(table) = table {
                    // Имена таблиц длинные и на плитку не помещаются.
                    tip.label(table.name());
                }
                if let Some(template) = template {
                    tip.label(&template.name);
                }
                let trouble = template.and_then(ShelvedTemplate::trouble);
                let trouble = trouble.map(notices::template_trouble_text);
                let refused = table.and_then(|table| refusal(&state.effect_tiles, table));
                let problem = own.and_then(own_effects::problem_text);
                if let Some(problem) = problem.or(refused).or(trouble) {
                    tip.colored_label(config.theme.conflict, problem);
                }
                // Файл, который не прочёлся, ставить некуда.
                if template.is_none_or(|it| it.content.is_ok()) {
                    tip.colored_label(config.theme.text_secondary, hint(entry));
                }
                if is_previewed {
                    let hint = "Hold Alt to see the picture without it";
                    tip.colored_label(config.theme.text_secondary, hint);
                }
            });
        }
        for own in &group.broken {
            let tile = own_effects::broken_tile(row, own, art_size(width), LABEL_HEIGHT, config);
            tile.context_menu(|menu| own_effects::menu_rows(menu, own, config, actions));
            if let Some(problem) = own_effects::problem_text(own) {
                tile.on_hover_text(problem);
            }
        }
    });
    list.add_space(10.0);
    chosen
}

fn art_size(width: f32) -> Vec2 {
    Vec2::new(width, (width * TILE_RATIO).round())
}

/// Ширина, при которой ряд плиток занимает панель целиком.
fn tile_width(panel: f32) -> f32 {
    let columns = ((panel + GAP) / (MIN_TILE_WIDTH + GAP)).floor().max(1.0);
    // Округление вниз: иначе последняя плитка ряда переносится на следующий.
    ((panel - GAP * (columns - 1.0)) / columns)
        .floor()
        .max(MIN_TILE_WIDTH)
}

/// Рисует плитку и сообщает о нажатии.
fn tile(
    ui: &mut Ui,
    entry: CreativeEntry,
    width: f32,
    source: TileSource<'_>,
    config: &AppConfig,
) -> Response {
    let shelves = source.shelves;
    let art_size = art_size(width);
    let size = art_size + Vec2::new(0.0, LABEL_HEIGHT);
    let response = allocate_control(ui, size, Sense::click_and_drag(), Availability::enabled());
    let rect = response.rect;
    let art = Rect::from_min_size(rect.min, art_size);
    let painter = ui.painter_at(rect);
    tile_art::paint(&painter, art, entry, source, config);
    let own = entry
        .effect_id()
        .and_then(|id| shelves.effects.own_effect(id));
    let table = own_table(entry, shelves.effects);
    if own.is_some_and(|own| own.problem().is_some())
        || table.is_some_and(|table| refusal(source.pictures, table).is_some())
        || template_trouble(entry, shelves).is_some()
    {
        own_effects::paint_problem_mark(&painter, art, config);
    }
    let ghost = art.size() * GHOST_SCALE;
    carry(ui, &response, entry, ghost, source, config);
    if response.hovered() || response.has_focus() {
        painter.rect_stroke(
            art,
            CARD_RADIUS,
            Stroke::new(1.5, config.theme.focus_ring),
            StrokeKind::Inside,
        );
    }
    let font = FontId::proportional(10.0);
    let color = config.theme.text_primary;
    let mut line = LayoutJob::simple_singleline(entry.label(shelves).to_owned(), font, color);
    // Имена таблиц длиннее плитки; целиком имя есть в подсказке.
    line.wrap = TextWrapping::truncate_at_width(rect.width());
    let line = painter.layout_job(line);
    let left = rect.center().x - line.size().x / 2.0;
    painter.galley(egui::pos2(left, art.bottom() + 4.0), line, color);
    report_button_accessibility(&response, Availability::enabled(), entry.label(shelves));
    response
}

/// Чего не хватает шаблону, если плитка — он.
fn template_trouble(entry: CreativeEntry, shelves: Shelves<'_>) -> Option<TemplateTrouble<'_>> {
    match entry {
        CreativeEntry::Template(key) => shelves.template(key)?.trouble(),
        _ => None,
    }
}

/// Таблица из папки пользователя, если плитка — она.
fn own_table(entry: CreativeEntry, library: &EffectLibrary) -> Option<&OwnLut> {
    match entry {
        CreativeEntry::Lut(key) => library.luts().get(key),
        _ => None,
    }
}

/// Почему файл таблицы негоден. `None` — годен или ещё не прочитан.
fn refusal(pictures: &HashMap<TileKey, EffectTile>, table: &OwnLut) -> Option<String> {
    match pictures.get(&TileKey::Lut(table.key()))? {
        EffectTile::Refused(problem) => Some(problem.clone()),
        EffectTile::Drawn { .. } => None,
    }
}

/// Звезда в углу плитки: у избранных видна всегда, у остальных — под мышью. `true` — нажали.
fn favorite_star(ui: &mut Ui, tile: &Response, is_favorite: bool, config: &AppConfig) -> bool {
    let corner = tile.rect.left_top() + Vec2::splat(STAR_INSET + STAR / 2.0);
    let place = Rect::from_center_size(corner, Vec2::splat(STAR));
    if !is_favorite && !tile.contains_pointer() {
        return false;
    }
    let star = ui.interact(place, tile.id.with("favorite"), Sense::click());
    let (icon, color, hint) = if is_favorite {
        let hint = "Remove from favorites";
        (IconKind::StarFilled, config.theme.accent, hint)
    } else {
        let hint = "Add to favorites";
        (IconKind::Star, config.theme.text_primary, hint)
    };
    let painter = ui.painter_at(tile.rect);
    painter.rect_filled(place, CARD_RADIUS, config.theme.overlay_bg);
    let sign = Rect::from_center_size(place.center(), Vec2::splat(icon_in(STAR)));
    draw_icon(&painter, sign, icon, color);
    report_button_accessibility(&star, Availability::enabled(), hint);
    star.leads_to(&["settings.set"])
        .on_hover_text(hint)
        .clicked()
}

/// Даёт перетащить `entry` на таймлайн. Копия плитки едет под указателем, чуть в стороне: место
/// броска остаётся видно.
fn carry(
    ui: &Ui,
    response: &Response,
    entry: CreativeEntry,
    ghost: Vec2,
    source: TileSource<'_>,
    config: &AppConfig,
) {
    response.dnd_set_drag_payload(entry);
    if response.dragged()
        && let Some(pointer) = ui.ctx().pointer_latest_pos()
    {
        let layer = LayerId::new(Order::Tooltip, response.id);
        let ghost = Rect::from_min_size(pointer + GHOST_OFFSET, ghost);
        tile_art::paint(&ui.ctx().layer_painter(layer), ghost, entry, source, config);
    }
}

/// Заголовок рисунков с кнопкой ввоза. Пока их нет, под ним сказано, что это такое.
fn drawings_heading(
    list: &mut Ui,
    group: &GroupTiles<'_>,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let size = Vec2::new(list.available_width(), list.spacing().interact_size.y);
    list.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |row| {
        let button = labelled_icon_button(row, IconKind::Plus, "Import SVG", config);
        let button = button.leads_to(LibraryAction::ImportDrawing.leads_to());
        if button.clicked() {
            actions.push(LibraryAction::ImportDrawing);
        }
        row.with_layout(Layout::left_to_right(Align::Center), |rest| {
            rest.colored_label(config.theme.text_secondary, group.title.as_ref());
        });
    });
    if group.is_empty() {
        let about = "Logos and icons. Sharp at any size, and every part can move.";
        list.colored_label(config.theme.text_secondary, about);
    }
}

/// Кнопка субтитра. Плитка ради единственного вида заняла бы полпанели, а место здесь нужно
/// тексту; умеет она то же самое.
pub(super) fn subtitle_button(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let entry = CreativeEntry::Subtitle;
    let source = tile_source(state);
    let button = labelled_icon_button(ui, IconKind::Plus, entry.label(source.shelves), config)
        .interact(Sense::drag())
        .on_hover_text(hint(entry));
    let ghost = Vec2::new(MIN_TILE_WIDTH, MIN_TILE_WIDTH * TILE_RATIO) * GHOST_SCALE;
    carry(ui, &button, entry, ghost, source, config);
    let button = button.leads_to(action_for(entry).leads_to());
    if button.clicked() {
        actions.push(action_for(entry));
    }
}

/// Меню эффекта говорит вслух о выборе, который иначе делает место броска.
fn show_menu(
    tile: &Response,
    entry: CreativeEntry,
    library: &EffectLibrary,
    selected_clips: usize,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let goes_on_clips = match entry {
        CreativeEntry::Effect { .. } | CreativeEntry::LutFile | CreativeEntry::Lut(_) => true,
        CreativeEntry::Transition(_) => false,
        CreativeEntry::Title
        | CreativeEntry::Subtitle
        | CreativeEntry::TitleStyle(_)
        | CreativeEntry::Shape(_)
        | CreativeEntry::Particles(_)
        | CreativeEntry::World(_)
        | CreativeEntry::Chart(_)
        | CreativeEntry::Counter
        | CreativeEntry::Instrument(_)
        | CreativeEntry::Drawing(_)
        // У шаблона меню своё.
        | CreativeEntry::Template(_) => return,
    };
    let own = entry.effect_id().and_then(|id| library.own_effect(id));
    tile.context_menu(|menu| {
        if goes_on_clips {
            let apply = match selected_clips {
                1 => "Apply to selected clip",
                _ => "Apply to selected clips",
            };
            if selected_clips > 0
                && menu_row(menu, apply, config)
                    .leads_to(action_for(entry).leads_to())
                    .clicked()
            {
                actions.push(action_for(entry));
                menu.close();
            }
            let layer = LibraryAction::AddEffectLayer { entry };
            let row = menu_row(menu, "Add as layer at playhead", config);
            let row = row.leads_to(layer.leads_to()).about(layer.at_playhead());
            if row.clicked() {
                actions.push(layer);
                menu.close();
            }
        }
        if let Some(id) = entry.effect_id()
            && let Some(effect) = library.effect(id)
            && let offers = EffectLibrary::offers_for_shelved(effect)
            && let Some(action) = effect_menu::rows(menu, &offers, config)
        {
            actions.push(LibraryAction::UseEffect { effect: id, action });
        }
        if let Some(own) = own {
            own_effects::menu_rows(menu, own, config, actions);
        }
        let folder = own_table(entry, library).and_then(|table| table.path().parent());
        if let Some(folder) = folder {
            own_effects::show_files_row(menu, folder, config, actions);
        }
    });
}

const fn hint(entry: CreativeEntry) -> &'static str {
    match entry {
        CreativeEntry::Chart(_) => {
            "Click to add it at the playhead or drag to the timeline. The numbers come from a table"
        }
        CreativeEntry::Title
        | CreativeEntry::Subtitle
        | CreativeEntry::Counter
        | CreativeEntry::TitleStyle(_) => "Click to add at the playhead or drag to the timeline",
        CreativeEntry::Instrument(_) => {
            "Click to add it at the playhead or drag to the timeline, then draw notes under it"
        }
        CreativeEntry::Drawing(_) => "Click to add at the playhead or drag to the timeline",
        CreativeEntry::Template(_) => {
            "Click to add it at the playhead, or drag it onto the timeline or the picture"
        }
        CreativeEntry::Shape(_) => {
            "Click to put it in the middle, or drag it onto the picture or the timeline"
        }
        CreativeEntry::World(piece) if piece.connects() => {
            "Select an object and click to attach it, or drag it onto the picture"
        }
        CreativeEntry::World(crate::library::WorldPiece::Matter(_)) => {
            "Click to add it at the playhead, or drag it onto the picture. It pushes everything with physics and is pushed back"
        }
        CreativeEntry::World(_) => {
            "Click to add it at the playhead, or drag it onto the picture. It acts on everything with physics"
        }
        CreativeEntry::Particles(_) => {
            "Click to add it at the playhead, or drag it onto the picture or the timeline"
        }
        CreativeEntry::Effect { .. } | CreativeEntry::LutFile | CreativeEntry::Lut(_) => {
            "Drag onto a clip, or past it to make a layer over everything beneath.\nClick or drag onto a selected clip: every selected clip gets it. With nothing selected a click makes a layer"
        }
        CreativeEntry::Transition(_) => {
            "Click: the nearest cut of the selected clip, or the start or end of a clip that stands alone.\nDrag: onto a cut or an edge of any clip"
        }
    }
}

fn action_for(entry: CreativeEntry) -> LibraryAction {
    match entry {
        CreativeEntry::Title => LibraryAction::CreateTitle,
        CreativeEntry::Subtitle => LibraryAction::CreateSubtitle,
        CreativeEntry::TitleStyle(style) => LibraryAction::CreateStyledTitle(style),
        CreativeEntry::Shape(kind) => LibraryAction::CreateShape(kind),
        CreativeEntry::Particles(preset) => LibraryAction::CreateParticles(preset),
        CreativeEntry::World(piece) => LibraryAction::CreateWorldPiece(piece),
        CreativeEntry::Chart(kind) => LibraryAction::CreateChart { kind, table: None },
        CreativeEntry::Counter => LibraryAction::CreateCounter,
        CreativeEntry::Instrument(kind) => LibraryAction::PlaceInstrument(kind),
        CreativeEntry::Drawing(compound) => LibraryAction::PlaceDrawing(compound),
        CreativeEntry::Template(key) => LibraryAction::PlaceTemplate(key),
        CreativeEntry::Effect { id, .. } => LibraryAction::AddClipEffect { effect: id },
        CreativeEntry::LutFile => LibraryAction::PickLutFile,
        CreativeEntry::Lut(key) => LibraryAction::AddLut { table: key },
        CreativeEntry::Transition(id) => LibraryAction::AddTransition { effect: id },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_the_panel_without_wrapping_early() {
        for panel in [60.0, 92.0, 250.0, 392.0, 455.5, 900.0_f32] {
            let width = tile_width(panel);
            assert!(width >= MIN_TILE_WIDTH);
            let columns = ((panel + GAP) / (width + GAP)).floor().max(1.0);
            let used = columns * width + (columns - 1.0) * GAP;
            assert!(panel - used < columns, "{panel}: пусто {}", panel - used);
        }
    }
}
