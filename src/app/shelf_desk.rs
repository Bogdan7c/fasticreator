//! Окно и личные полки: снимок, который показывают панели, просьбы к хозяину и что делать, когда он ответил.
//!
//! Файлов и папок полок окно не открывает: их держит [`ShelvesHome`], и правит он их одинаково для человека, службы и чужих программ.
//! Просьбу он исполняет в своём потоке, поэтому ответ приходит в одном из следующих кадров, а рисование диска не ждёт.
use super::{EditorApp, aim_effect::DroppedTable, creative_actions::EffectDestination};
use crate::{
    editor::{CompoundEdit, EditorAction, EditorCommand},
    model::{ids::CompoundId, project::TemplateMark},
    personal_file::IfTaken,
    shelves::{
        Also, Content, Contents, Deed, Done, NotDone, Order, Pace, ShelfHands, ShelvesHome, Source,
        Taken, Ticket, words::not_done,
    },
    state::{effect_note::EffectSubject, last_choice::ChoiceTurn},
    ui::{inspector::FontTarget, notices},
};
use effect_catalog::Effect;
use property::Id;
use protocol::{ObjectId, ShelfItem, ShelfName};
use std::{collections::HashMap, path::PathBuf, sync::Arc};

pub(super) struct ShelfDesk {
    home: ShelvesHome,
    /// Работают с диском. В проверках их нет, пока проверка не заведёт сама: просьбы окна тогда исполняет его же кадр.
    hands: Option<ShelfHands>,
    /// Снимок, который показывают панели.
    turn: u64,
    version: u64,
    waiting: HashMap<Ticket, Awaited>,
}

/// Что сделать, когда хозяин ответит.
pub(super) enum Awaited {
    /// Сказать, что вышло.
    Word(&'static str),
    /// Сказать, что прежнее под этим именем заменили.
    Replaced(String),
    /// Выгрузить эффект.
    Exported,
    /// Графика, которой достанется отметка шаблона.
    Template(Option<CompoundId>),
    ImportedTemplate,
    RenamedTemplate,
    /// Показать папку шаблонов проводником.
    TemplatesFolder,
    /// Надеть добавленный шрифт на титры, ради которых его искали.
    Font {
        target: FontTarget,
        file: PathBuf,
    },
    /// Поставить таблицу цвета.
    Table {
        destination: EffectDestination,
        dropped: Option<DroppedTable>,
        /// На каком ходу выбора о ней просили.
        asked: ChoiceTurn,
    },
    /// Поставить копию эффекта на место оригинала и открыть её файлы.
    Copy {
        subject: EffectSubject,
        code: Arc<Effect>,
    },
}

impl ShelfDesk {
    pub(super) fn new(home: ShelvesHome) -> Self {
        Self {
            home,
            hands: None,
            turn: 0,
            version: 0,
            waiting: HashMap::new(),
        }
    }

    pub(super) const fn home(&self) -> &ShelvesHome {
        &self.home
    }

    /// Версия снимка, который показывают панели.
    pub(super) const fn version(&self) -> u64 {
        self.version
    }

    /// Ждут ли ещё ответа хозяина.
    pub(super) fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Проект сменился: номера в нём другие, и ответ прежнему его больше не касается.
    pub(super) fn forget_project(&mut self) {
        for awaited in self.waiting.values_mut() {
            if let Awaited::Template(marked) = awaited {
                *marked = None;
            }
        }
        self.waiting.retain(|_, awaited| {
            !matches!(
                awaited,
                Awaited::Font { .. } | Awaited::Table { .. } | Awaited::Copy { .. }
            )
        });
    }
}

impl EditorApp {
    /// С этого мига просьбы исполняются и без кадров окна, а чужие перемены на полках видны сами.
    pub(super) fn keep_shelves(&mut self) -> anyhow::Result<()> {
        let pace = Pace::from(&self.config.background);
        self.shelves.hands = Some(ShelfHands::start(&self.shelves.home, pace)?);
        Ok(())
    }

    /// Полки, просьбы к которым доделывает тот, кто уже убрал окно: [`ShelvesHome::finish`].
    pub(crate) fn shelves_home(&self) -> ShelvesHome {
        self.shelves.home.clone()
    }

    /// Просит хозяина полок. Что сделать с ответом, говорит `awaited`.
    pub(super) fn ask_shelf(&mut self, order: impl Into<Order>, awaited: Awaited) {
        let order: Order = order.into();
        #[cfg(test)]
        super::reached::note_deed(&order.deed);
        let ticket = self
            .shelves
            .home
            .ask_as_owner(self.controller.sign(), order);
        self.shelves.waiting.insert(ticket, awaited);
    }

    /// Кладёт вещь в полку-список. Прежнюю под тем же именем человек заменяет, только если видит её: появилась она или сменилась после
    /// последнего взгляда — остаётся чужая, и об этом говорят.
    pub(super) fn put_in_list(&mut self, item: ShelfItem, content: Content, done: &'static str) {
        let name = item.name.trim().to_owned();
        let item = ShelfItem { name, ..item };
        let is_shown = self.shows(content.shelf(), &item);
        let (if_taken, expected, awaited) = match is_shown {
            true => {
                let awaited = Awaited::Replaced(item.name.clone());
                (IfTaken::Replace, Some(self.shelves.version), awaited)
            }
            false => (IfTaken::Refuse, None, Awaited::Word(done)),
        };
        let deed = Deed::Put {
            item,
            content: Box::new(content),
            if_taken,
        };
        self.ask_shelf(Order { deed, expected }, awaited);
    }

    pub(super) fn remove_from_list(
        &mut self,
        shelf: ShelfName,
        item: ShelfItem,
        done: &'static str,
    ) {
        // Убирают то, что видят: сменилось оно только что — человек ещё не знает, что теряет.
        let order = Order {
            deed: Deed::Remove { shelf, item },
            expected: Some(self.shelves.version),
        };
        self.ask_shelf(order, Awaited::Word(done));
    }

    /// Лежит ли вещь на полке, какой её сейчас показывает окно.
    fn shows(&self, shelf: ShelfName, item: &ShelfItem) -> bool {
        match shelf {
            ShelfName::EffectPresets => {
                let effect = item.effect.as_deref().and_then(Id::new);
                let own = effect.map(|id| self.state.effect_presets.of(id).iter());
                own.is_some_and(|mut own| own.any(|own| own.name == item.name))
            }
            ShelfName::Curves => {
                let mut own = self.state.curves.saved().iter();
                own.any(|own| own.name == item.name)
            }
            ShelfName::TitleStyles => {
                let mut own = self.state.title_styles.saved().iter();
                own.any(|own| own.name == item.name)
            }
            _ => false,
        }
    }

    /// Берёт вещь для полки из подтверждённого монтажа, каким его видно в окне. О неудаче говорит сам.
    pub(super) fn take_for_shelf(
        &mut self,
        shelf: ShelfName,
        from: &ObjectId,
        at: Option<crate::model::time::Time>,
    ) -> Option<Taken> {
        let document = self.controller.confirmed_as_seen();
        let source = Source {
            document: &document,
            knowledge: self.controller.knowledge(),
        };
        match source.take(shelf, from, at) {
            Ok(taken) => Some(taken),
            Err(why) => {
                self.state.notify(not_done(&why));
                None
            }
        }
    }

    /// Показывает новый снимок полок и разбирает ответы хозяина.
    pub(super) fn follow_shelves(&mut self) {
        if self.shelves.hands.is_none() {
            self.shelves.home.do_asked();
            #[cfg(test)]
            self.shelves.home.look_now();
        }
        let seen = self.shelves.home.seen();
        if seen.turn != self.shelves.turn {
            self.shelves.turn = seen.turn;
            self.shelves.version = seen.version;
            self.show_shelves(seen.contents);
        }
        for complaint in self.shelves.home.take_complaints() {
            self.state.notify(self.complaint(&complaint));
        }
        // Пока клип тянут, документ меняет рука: ответы подождут.
        while !self.controller.gesture_active()
            && let Some((ticket, answer)) = self.shelves.home.take_answer()
        {
            if let Some(awaited) = self.shelves.waiting.remove(&ticket) {
                self.take_shelf_answer(awaited, answer);
            }
        }
    }

    fn show_shelves(&mut self, contents: Contents) {
        let Contents {
            presets,
            curves,
            styles,
            effects,
            templates,
            fonts: _,
        } = contents;
        self.state.effect_presets = presets;
        self.state.curves.show(curves);
        self.state.title_styles = styles;
        self.take_effects(effects);
        let tiles = &mut self.state.library.templates;
        tiles.all.clone_from(&templates.all);
        tiles.unreadable.clone_from(&templates.unreadable);
    }

    fn complaint(&self, about: &NotDone) -> String {
        match about {
            NotDone::NotRead { path, why }
                if Some(path.as_path()) == self.shelves.home.templates_folder() =>
            {
                notices::templates_unreadable(why)
            }
            about => not_done(about),
        }
    }

    fn take_shelf_answer(&mut self, awaited: Awaited, answer: Result<Done, NotDone>) {
        let done = match answer {
            Ok(done) => done,
            Err(why) => {
                #[cfg(test)]
                super::reached::note_refused_by_shelf(&why);
                self.call_off_closing();
                let text = match awaited {
                    Awaited::Template(_) => notices::template_not_saved(&why),
                    Awaited::RenamedTemplate => notices::template_not_changed(&why),
                    Awaited::TemplatesFolder => notices::folder_not_made(&why),
                    _ => not_done(&why),
                };
                return self.state.notify(text);
            }
        };
        let name = done.item.map(|item| item.name).unwrap_or_default();
        match (awaited, done.also) {
            (Awaited::Word(word), _) => self.state.notify(word),
            (Awaited::Replaced(name), _) => {
                self.state.notify(format!("“{name}” is replaced."));
            }
            (Awaited::Exported, Also::Place(place)) => {
                let text = format!("The effect is saved to {}.", place.display());
                self.state.notify(text);
            }
            (Awaited::Template(compound), Also::Template { mark, left_fonts }) => {
                self.mark_saved(compound, mark);
                let text = notices::template_saved(&name, &left_fonts);
                self.state.notify(text);
            }
            (Awaited::ImportedTemplate, _) => {
                self.state.notify(notices::template_imported(&name));
            }
            (Awaited::Font { target, file }, Also::Font { families, unsaved }) => {
                if let Some(reason) = unsaved {
                    self.state
                        .notify(notices::font_unsaved_text(&reason, &file));
                }
                if let Some(family) = families.into_iter().next() {
                    self.wear_font(target, family);
                }
            }
            (
                Awaited::Table {
                    destination,
                    dropped,
                    asked,
                },
                Also::Table(table),
            ) => self.answering(asked, |app| {
                let added = app.put_table(destination, table);
                if let (Some(effect), Some(dropped)) = (added, dropped) {
                    app.follow_dropped(effect, dropped);
                }
            }),
            (Awaited::TemplatesFolder, Also::Place(folder)) => self.show_folder(&folder),
            (Awaited::Copy { subject, code }, Also::Place(folder)) => {
                self.wear_copy(subject, code);
                self.show_folder(&folder);
            }
            _ => {}
        }
    }

    /// Графика помнит свой шаблон: та же плитка даст ещё одну копию, а не вторую такую же графику.
    fn mark_saved(&mut self, compound: Option<CompoundId>, mark: TemplateMark) {
        // Пока файл писался, графику могли удалить.
        let document = self.controller.document();
        let Some(compound) = compound.filter(|id| document.compound(*id).is_some()) else {
            return;
        };
        let edit = CompoundEdit::MarkTemplate { compound, mark };
        self.apply_actions(vec![EditorAction::Command(EditorCommand::Compound(edit))]);
    }
}

/// Место правки, перехода или движения на языке, на котором просят и чужие программы. `None` — эффект лежит в библиотеке.
pub(super) fn place_of(subject: EffectSubject) -> Option<ObjectId> {
    Some(match subject {
        EffectSubject::Placed(id) => ObjectId::Effect(id.value()),
        EffectSubject::Joining(id) => ObjectId::Transition(id.value()),
        EffectSubject::OnEdge(id) => ObjectId::Motion(id.value()),
        EffectSubject::Library(_) => return None,
    })
}
