//! Список правок клипа: сверху вниз, как они считаются. Ручки показывает только открытая правка.
//!
//! Строка открывается щелчком, перетаскивается, переименовывается двойным щелчком и включается
//! точкой слева. Остальное — в меню правой кнопки. Папка — такая же строка, а щелчок сворачивает.
mod carry;
mod folded;
mod folder;
mod name;
mod row;

use super::{
    applies_to::EditedClips,
    rows::{Edits, is_low},
};
use crate::widgets::clicks::Clicks as _;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        creative::{EffectInstance, EffectKind, EffectPlacement, FolderContent},
        effects::{BuiltInEffect, EffectTarget},
        ids::{ClipId, EffectId},
    },
    state::effect_choice::ChosenEffect,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        icons::{IconKind, draw_icon},
        menu::{MENU_WIDTH, menu_row, menu_separator},
    },
};
use carry::{Carried, Landing};
use egui::{Id, Popup, Rect, Response, Stroke, Ui, Vec2, WidgetInfo, WidgetType, vec2};
use name::Named;
use row::{DOT_RADIUS, FOLDER_INDENT, MARK_SIZE, ROW_GAP, Switch, dot_center};

/// Что список просит у приложения: сам он документ и окно не меняет.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectListRequest {
    Choose {
        clip: ClipId,
        effect: ChosenEffect,
    },
    /// Ещё одна коррекция. Она сразу открывается.
    /// Ручки открыты у одного клипа из выделенных: вернуться ко всем.
    ShowAllSelected,
    AddCorrection {
        clip: ClipId,
        add: EditorCommand,
    },
    AddFolder {
        clip: ClipId,
        content: FolderContent,
    },
    OpenLibrary,
}

pub(super) struct EffectList<'a> {
    pub(super) config: &'a AppConfig,
    pub(super) clips: &'a EditedClips<'a>,
    pub(super) chosen: Option<ChosenEffect>,
    /// Показывать ли строку коррекции, которой ещё нет.
    pub(super) offers_correction: bool,
    pub(super) availability: Availability,
}

/// Как правку зовёт язык.
pub(super) fn named(instance: &EffectInstance) -> protocol::ObjectId {
    protocol::ObjectId::Effect(instance.id().value())
}

impl EffectList<'_> {
    pub(super) fn show(&self, ui: &mut Ui, edits: &mut Edits) {
        if is_low(ui) {
            self.show_folded(ui, edits);
        } else {
            self.show_whole(ui, edits);
        }
    }

    fn show_whole(&self, ui: &mut Ui, edits: &mut Edits) {
        let spacing = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        if self.offers_correction {
            self.offered_row(ui, edits);
        }
        let instances = self.clips.clip.effects().instances();
        if !self.clips.is_single() {
            // Папки и порядок — личное дело клипа: у нескольких сразу их не показать.
            for instance in instances {
                if self.clips.all_have(instance) {
                    self.row(ui, instance, edits);
                } else {
                    self.lonely_row(ui, instance, edits);
                }
            }
            ui.spacing_mut().item_spacing.y = spacing;
            ui.add_space(2.0);
            self.add_buttons(ui, edits);
            return;
        }
        for group in instances.chunk_by(|a, b| a.folder().is_some() && a.folder() == b.folder()) {
            let folder = group[0].folder();
            match folder.and_then(|id| self.clips.clip.effects().folder(id)) {
                Some(folder) => self.folder(ui, folder, group, edits),
                None => self.row(ui, &group[0], edits),
            }
        }
        if instances.last().is_some_and(|last| last.folder().is_some()) {
            self.end_strip(ui, edits);
        }
        ui.spacing_mut().item_spacing.y = spacing;
        ui.add_space(2.0);
        self.add_buttons(ui, edits);
    }

    fn choose(&self, effect: ChosenEffect, edits: &mut Edits) {
        let clip = self.clips.clip.id();
        edits.effect_list = Some(EffectListRequest::Choose { clip, effect });
    }

    fn offered_row(&self, ui: &mut Ui, edits: &mut Edits) {
        let id = ui.make_persistent_id("offered-correction");
        let row = self.background(ui, id, self.is_chosen(ChosenEffect::Offered));
        let label = EffectKind::from(BuiltInEffect::Correction)
            .label()
            .to_owned();
        let theme = &self.config.theme;
        // Пустое кольцо: правки ещё нет.
        let ring = Stroke::new(1.0, theme.text_disabled);
        ui.painter()
            .circle_stroke(dot_center(row.rect), DOT_RADIUS, ring);
        self.name(ui, row.rect, &label, 0.0, theme.text_secondary);
        self.report(&row, ChosenEffect::Offered, &label);
        if row.clicked() {
            self.choose(ChosenEffect::Offered, edits);
        }
        row.on_hover_text("Move any knob to add it to the clip");
    }

    /// Правка, которая есть только у первого из выделенных клипов. Щелчок раздаёт её остальным.
    fn lonely_row(&self, ui: &mut Ui, instance: &EffectInstance, edits: &mut Edits) {
        deed::about(ui, [named(instance)], |ui| {
            self.lonely_row_of(ui, instance, edits)
        });
    }

    fn lonely_row_of(&self, ui: &mut Ui, instance: &EffectInstance, edits: &mut Edits) {
        let id = Id::new(("lonely-effect-row", instance.id().value()));
        let row = self.background(ui, id, false);
        let theme = &self.config.theme;
        let ring = Stroke::new(1.0, theme.text_disabled);
        ui.painter()
            .circle_stroke(dot_center(row.rect), DOT_RADIUS, ring);
        let title = instance.title();
        let marks = self.note(ui, row.rect, "Apply to all");
        self.name(ui, row.rect, title, marks, theme.text_secondary);
        row.widget_info(|| {
            let label = format!("Apply {title} to all");
            WidgetInfo::labeled(WidgetType::Button, true, label)
        });
        if row.clicked() && self.availability.is_enabled() {
            edits.commands.push(self.clips.share_with_all(instance));
        }
        row.on_hover_text("Only the first selected clip has it. Click to share it with the rest");
    }

    /// Строка правки. Лежащая в папке сдвинута вправо.
    fn row(&self, ui: &mut Ui, instance: &EffectInstance, edits: &mut Edits) {
        // У нескольких клипов сразу папки не показаны.
        let folder = instance.folder().filter(|_| self.clips.is_single());
        let folder = folder.and_then(|id| self.clips.clip.effects().folder(id));
        let indent = if folder.is_some() { FOLDER_INDENT } else { 0.0 };
        ui.horizontal(|line| {
            line.spacing_mut().item_spacing.x = 0.0;
            line.add_space(indent);
            let is_working = self.clips.clip.effects().is_working(instance);
            deed::about(line, [named(instance)], |line| {
                self.effect_row(line, instance, is_working, edits)
            });
        });
    }

    fn effect_row(
        &self,
        ui: &mut Ui,
        instance: &EffectInstance,
        is_working: bool,
        edits: &mut Edits,
    ) {
        let effect = instance.id();
        let choice = ChosenEffect::Placed(effect);
        let id = Id::new(("effect-row", effect.value()));
        let row = self.background(ui, id, self.is_chosen(choice));
        let theme = &self.config.theme;
        let title = instance.title();
        let switch = Switch {
            title,
            enabled: instance.enabled(),
            leads_to: "effect.set_enabled",
        };
        if self.switch(ui, &row, switch) {
            edits.commands.push(EditorCommand::SetClipEffectEnabled {
                clip: self.clips.clip.id(),
                effect,
                enabled: !instance.enabled(),
            });
        }
        if self.typed_name(ui, &row, Named::Effect(effect), edits) {
            return;
        }
        let mut marks = match self.clips.sharing(instance) {
            Some(sharing) => self.note(ui, row.rect, &sharing.label()),
            None => 0.0,
        };
        if !instance.masks().masks().is_empty() {
            let center = row.rect.right_center() - vec2(MARK_SIZE + marks, 0.0);
            let place = Rect::from_center_size(center, Vec2::splat(MARK_SIZE));
            draw_icon(ui.painter(), place, IconKind::Mask, theme.text_secondary);
            marks += MARK_SIZE * 2.0;
        }
        let color = if is_working {
            theme.text_primary
        } else {
            theme.text_secondary
        };
        self.name(ui, row.rect, title, marks, color);
        self.report(&row, choice, title);
        // Открывается уже от нажатия: тот, кто потащил строку, видит, что он несёт.
        if row.clicked() || row.drag_started() {
            self.choose(choice, edits);
        }
        if !self.availability.is_enabled() {
            return;
        }
        if row.was_double_clicked() {
            self.start_typing(ui, Named::Effect(effect), title);
        }
        if self.clips.is_single() {
            self.carry(&row, Carried::Effect(effect));
            let landing = Landing {
                above: EffectPlacement::Before(effect),
                below: self.after(effect),
                below_indent: 0.0,
            };
            self.receive(ui, &row, landing, edits);
        }
        self.menu(&row, instance, edits);
    }

    fn after(&self, effect: EffectId) -> EffectPlacement {
        let after = self.clips.clip.effects().after(effect);
        after.unwrap_or(EffectPlacement::Last)
    }

    fn is_chosen(&self, effect: ChosenEffect) -> bool {
        self.chosen == Some(effect)
    }

    /// Для программы чтения с экрана список — выбор одного из нескольких.
    fn report(&self, row: &Response, effect: ChosenEffect, title: &str) {
        let is_chosen = self.is_chosen(effect);
        row.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, is_chosen, title));
    }

    fn menu(&self, row: &Response, instance: &EffectInstance, edits: &mut Edits) {
        let (clip, effect) = (self.clips.clip.id(), instance.id());
        let stack = self.clips.clip.effects();
        Popup::context_menu(row).show(|menu| {
            menu.set_min_width(MENU_WIDTH);
            menu.spacing_mut().item_spacing.y = 2.0;
            if menu_row(menu, "Rename", self.config)
                .leads_to(&["effect.rename"])
                .clicked()
            {
                self.start_typing(menu, Named::Effect(effect), instance.title());
            }
            let steps = [
                (stack.earlier(effect), "Apply earlier"),
                (stack.later(effect), "Apply later"),
            ];
            for (placement, label) in steps {
                let Some(placement) = placement.filter(|_| self.clips.is_single()) else {
                    continue;
                };
                if menu_row(menu, label, self.config)
                    .leads_to(&["effect.move"])
                    .clicked()
                {
                    edits.commands.push(EditorCommand::MoveClipEffect {
                        clip,
                        effect,
                        placement,
                    });
                }
            }
            menu_separator(menu, self.config);
            if menu_row(menu, "Remove", self.config)
                .leads_to(&["effect.remove"])
                .clicked()
            {
                edits.commands.extend(self.clips.remove(instance));
            }
            let is_shared = self.clips.sharing(instance).is_some();
            if is_shared
                && menu_row(menu, "Remove from all its clips", self.config)
                    .leads_to(&["effect.remove_shared"])
                    .clicked()
            {
                let remove = EditorCommand::RemoveSharedEffect { clip, effect };
                edits.commands.push(remove);
            }
        });
    }

    fn add_buttons(&self, ui: &mut Ui, edits: &mut Edits) {
        let clip = self.clips.clip.id();
        let button = |ui: &mut Ui, label, availability| {
            let plus = Some(IconKind::Plus);
            labelled_button(
                ui,
                plus,
                label,
                ButtonLook::Raised,
                availability,
                self.config,
            )
        };
        // В узком инспекторе кнопки переходят на новую строку.
        ui.horizontal_wrapped(|line| {
            // Коррекция правит картинку, у звука её нет.
            if self.has_picture()
                && button(line, "Correction", self.availability)
                    .leads_to(if self.clips.is_single() {
                        &["effect.add"]
                    } else {
                        &["effect.add_shared"]
                    })
                    .clicked()
            {
                let add = self.clips.add_correction(self.after_chosen());
                edits.effect_list = Some(EffectListRequest::AddCorrection { clip, add });
            }
            if button(line, "Effect", self.availability).clicked() {
                edits.effect_list = Some(EffectListRequest::OpenLibrary);
            }
            if !self.clips.is_single() {
                return;
            }
            let content = self.folder_content();
            let availability = match &content {
                Some(_) => self.availability,
                None => Availability::disabled("Select an effect outside of a folder"),
            };
            let folder = button(line, "Folder", availability).leads_to(&["effect_folder.add"]);
            if let Some(content) = content.filter(|_| folder.clicked()) {
                edits.effect_list = Some(EffectListRequest::AddFolder { clip, content });
            }
        });
    }

    fn has_picture(&self) -> bool {
        self.clips.clip.accepts_effects_on(EffectTarget::Picture)
    }

    /// Новая коррекция встаёт сразу за открытой правкой.
    fn after_chosen(&self) -> EffectPlacement {
        match self.chosen {
            Some(ChosenEffect::Placed(effect)) => self.after(effect),
            Some(ChosenEffect::Offered) | None => EffectPlacement::First,
        }
    }

    /// Чем начнётся новая папка: открытой правкой, а если та уже в папке — новой коррекцией.
    fn folder_content(&self) -> Option<FolderContent> {
        let loose = match self.chosen {
            Some(ChosenEffect::Placed(effect)) => {
                let instance = self.clips.clip.effects().instance(effect);
                instance.filter(|instance| instance.folder().is_none())
            }
            Some(ChosenEffect::Offered) | None => None,
        };
        let correction = || FolderContent::New(EffectKind::from(BuiltInEffect::Correction));
        loose
            .map(|instance| FolderContent::Existing(instance.id()))
            .or_else(|| self.has_picture().then(correction))
    }
}
