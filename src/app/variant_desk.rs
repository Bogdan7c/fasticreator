//! Хозяин веток в окне: просит сравнить, исполняет просьбы меню и панели, показывает ветку плееру.
//!
//! Меню и панель рисуют [`VariantsView`](crate::state::variants::VariantsView) и отдают [`VariantWish`]. Сравнивает отдельный
//! поток ([`super::variant_comparer`]), и пересчитывают только то, у чего сменилась версия одной из двух веток. Документ
//! меняет один путь — [`super::window_controller::WindowController`].
use super::{
    EditorApp,
    variant_comparer::{Comparer, Done, Task},
    variant_reading::{Pair, names_of},
    window_controller::NotShown,
};
use crate::{
    model::project::Project,
    state::{
        client_view::Seat,
        player::TransportAction,
        variants::{Comparison, Reading, Rehearsed, Spot, Taking},
    },
    ui::{
        editor_request::{EditorActionRequest, main_chord_of},
        inspector::{LivePreview, OtherVariant},
        notices,
        settings::SettingsAction,
        variants::{self, MAIN, VariantWish, changes, free_name, name_of},
    },
    workspace::{PanelId, WorkspaceAction},
};
use egui::{Context, Key, Modifiers, Ui};
use kernel::{Link, Session};
use protocol::{AcceptWork, EditMode, Refusal, Revision, Unit, Variant, VariantId};
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
pub(super) struct VariantDesk {
    /// Пусто, пока веток не больше одной: сравнивать нечего.
    comparer: Option<Comparer>,
    known: HashMap<Pair, Compared>,
    /// Который это проект по счёту.
    world: u64,
    /// Ветка, под которую настроены инструменты окна. Показанную меняют и без него: чужая программа убрала её.
    shown: Option<VariantId>,
    /// Поток занят, и новых дел ему не дают.
    is_busy: bool,
    /// Поток не завёлся или упал: об этом уже сказали, и до другого проекта заново его не заводят.
    is_broken: bool,
    /// Примерка, которую уже просили: второй раз её не ждут, даже если она не удалась.
    rehearsing: Option<u64>,
    peeked: Option<Peeked>,
    /// Панель открыли, а место под неё спрятано.
    wants_panel: bool,
}

/// Последний ответ о двух ветках и версии, к которым он относится.
struct Compared {
    versions: (Revision, Revision),
    reading: Result<Arc<Comparison>, String>,
}

/// Ветка, которую показывает плеер, пока на неё смотрят.
struct Peeked {
    seat: Seat,
    revision: Revision,
    document: Arc<Project>,
}

impl VariantDesk {
    /// Номера веток у каждого проекта свои.
    pub(super) fn forget_project(&mut self) {
        self.known.clear();
        self.world += 1;
        self.shown = None;
        self.is_busy = false;
        self.is_broken = false;
        self.rehearsing = None;
        self.peeked = None;
    }

    /// Подменяет поток, чтобы посмотреть, как окно живёт с упавшим.
    #[cfg(test)]
    pub(super) fn compare_with(&mut self, comparer: Comparer) {
        self.comparer = Some(comparer);
        self.known.clear();
    }

    #[cfg(test)]
    pub(super) fn is_waiting(&self) -> bool {
        self.is_busy
    }

    /// Поток заводится при первой второй ветке. Не завёлся — окно скажет об этом один раз и живёт без сравнения.
    fn start(&mut self, (session, link): (Session, Link), context: &Context) -> Option<String> {
        if self.comparer.is_some() || self.is_broken {
            return None;
        }
        let context = context.clone();
        match Comparer::start(session, link, move || context.request_repaint()) {
            Ok(comparer) => {
                self.comparer = Some(comparer);
                None
            }
            Err(error) => {
                self.is_broken = true;
                Some(format!("Variants cannot be compared: {error}"))
            }
        }
    }

    /// Поток упал и больше не ответит. Отвечает, случилось ли это только что.
    fn has_just_broken(&mut self) -> bool {
        if !self.comparer.as_ref().is_some_and(Comparer::has_stopped) {
            return false;
        }
        self.comparer = None;
        self.is_busy = false;
        self.is_broken = true;
        true
    }

    fn ask(&mut self, task: Task) {
        let comparer = self.comparer.as_ref();
        self.is_busy = comparer.is_some_and(|comparer| comparer.ask(self.world, task));
    }
}

/// Версии веток пары в списке, который окно видит сейчас.
fn versions_of(variants: &[Variant], pair: Pair) -> Option<(Revision, Revision)> {
    let of = |id| {
        let mut known = variants.iter();
        known.find(|own| own.id == id).map(|own| own.revision)
    };
    of(pair.from).zip(of(pair.into))
}

/// Ветка и та, из которой она выросла.
fn grown(variant: &Variant) -> Option<Pair> {
    Some(Pair {
        from: variant.id,
        into: variant.parent?,
    })
}

fn named(variants: &[Variant], id: VariantId) -> String {
    let own = variants.iter().find(|own| own.id == id);
    own.map_or(MAIN, name_of).to_owned()
}

impl EditorApp {
    /// Раз в кадр: ответы потока, новые просьбы к нему и панель, у которой могли убрать ветку.
    pub(super) fn follow_variants(&mut self, context: &Context) {
        if std::mem::take(&mut self.variants.wants_panel) {
            self.reveal_place(context);
        }
        self.follow_shown();
        self.take_answers();
        if self.variants.has_just_broken() {
            let told = "Variants cannot be compared until the project is opened again.";
            self.state.notify(told);
            if let Some(taking) = &mut self.state.variants.taking {
                taking.follow(Reading::Failed(told.to_owned()));
            }
        }
        self.check_panel();
        let variants = self.controller.variants();
        if variants.len() < 2 {
            if !self.variants.known.is_empty() {
                self.variants.known.clear();
                self.state.variants.ahead.clear();
            }
            return;
        }
        let line = self.controller.line_for_reading();
        if let Some(problem) = self.variants.start(line, context) {
            self.state.notify(problem);
        }
        self.show_known();
        if !self.variants.is_busy
            && let Some(task) = self.next_task()
        {
            self.variants.ask(task);
        }
    }

    /// Возвращает спрятанный инспектор тем же действием, каким его возвращает человек из меню: панель встаёт на его место.
    fn reveal_place(&mut self, context: &Context) {
        let place = PanelId::Inspector;
        if !self.workspace.settings().panel_visible(place) {
            let show = WorkspaceAction::TogglePanel(place);
            self.apply_setting(SettingsAction::Workspace(show), context);
        }
    }

    fn take_answers(&mut self) {
        let desk = &mut self.variants;
        while let Some((world, done)) = desk.comparer.as_ref().and_then(Comparer::answer) {
            // Поток берёт по одному делу, и ответ о прежнем проекте мог прийти уже при новом.
            if world != desk.world {
                continue;
            }
            desk.is_busy = false;
            match done {
                Done::Compared {
                    pair,
                    versions,
                    reading,
                } => {
                    desk.known.insert(pair, Compared { versions, reading });
                }
                Done::Rehearsed { turn, outcome } => {
                    if let Some(taking) = &mut self.state.variants.taking {
                        taking.hear(Rehearsed { turn, outcome });
                    }
                }
            }
        }
    }

    /// Панель живёт, пока на экране та ветка, куда принимают, и есть та, откуда.
    fn check_panel(&mut self) {
        let Some(taking) = &self.state.variants.taking else {
            return;
        };
        let is_here = self.controller.has_variant(taking.from);
        if is_here && self.controller.variant() == taking.into {
            return;
        }
        if !is_here {
            let name = &taking.from_name;
            let gone = format!("“{name}” was removed, so there is nothing to take from it.");
            self.state.notify(gone);
        }
        self.close_changes();
    }

    /// Передаёт посчитанное меню и панели.
    fn show_known(&mut self) {
        let variants = self.controller.variants();
        let known = &mut self.variants.known;
        known.retain(|pair, _| versions_of(variants, *pair).is_some());
        let view = &mut self.state.variants;
        let ahead = variants.iter().filter_map(|own| {
            let compared = known.get(&grown(own)?)?;
            Some((own.id, compared.reading.as_ref().ok()?.count()))
        });
        view.ahead = ahead.collect();
        if let Some(taking) = &mut view.taking {
            let pair = Pair {
                from: taking.from,
                into: taking.into,
            };
            let reading = known.get(&pair).map(|own| match &own.reading {
                Ok(comparison) => Reading::Ready(Arc::clone(comparison)),
                Err(why) => Reading::Failed(why.clone()),
            });
            if let Some(reading) = reading.filter(|own| !is_same_reading(own, &taking.reading)) {
                taking.follow(reading);
            }
        }
    }

    /// Что посчитать следующим: сперва то, на что человек смотрит.
    fn next_task(&mut self) -> Option<Task> {
        let variants = self.controller.variants();
        let desk = &mut self.variants;
        let is_stale = |pair: &Pair| {
            let now = versions_of(variants, *pair);
            let known = desk.known.get(pair).map(|own| own.versions);
            now.is_some() && now != known
        };
        if let Some(taking) = &self.state.variants.taking {
            let pair = Pair {
                from: taking.from,
                into: taking.into,
            };
            if is_stale(&pair) {
                return Some(Task::Compare(pair));
            }
            let turn = taking.turn();
            if taking.rehearsed_now().is_none()
                && desk.rehearsing != Some(turn)
                && let Some(plan) = taking.plan()
            {
                desk.rehearsing = Some(turn);
                return Some(Task::Rehearse {
                    turn,
                    plan: Box::new(plan),
                });
            }
        }
        let mut pairs = variants.iter().filter_map(grown);
        pairs.find(is_stale).map(Task::Compare)
    }

    pub(super) fn show_variant_questions(&mut self, ui: &mut Ui) {
        let variants = self.controller.variants();
        let view = &mut self.state.variants;
        let wish = variants::naming::show(ui, &self.config, variants, view);
        if let Some(wish) = wish {
            self.follow_variant_wish(wish);
        }
    }

    pub(super) fn follow_variant_wish(&mut self, wish: VariantWish) {
        match wish {
            VariantWish::Show(variant) => {
                self.show_variant(variant);
            }
            VariantWish::Make(name) => self.make_variant(name),
            VariantWish::Rename(variant, name) => {
                let done = self.controller.rename_variant(variant, &name);
                self.explain_refusal(done);
                if let Some(taking) = &mut self.state.variants.taking {
                    taking.from_name = named(self.controller.variants(), taking.from);
                }
            }
            VariantWish::Remove(variant) => {
                let name = named(self.controller.variants(), variant);
                let done = self.controller.remove_variant(variant);
                if self.explain_refusal(done).is_some() {
                    // О закрывшейся панели говорить незачем: ветку убрал сам человек.
                    self.state
                        .variants
                        .taking
                        .take_if(|own| own.from == variant);
                    self.follow_shown();
                    self.state.notify(format!("“{name}” is removed."));
                }
            }
            VariantWish::OpenChanges(from) => self.open_changes(from),
            VariantWish::CloseChanges => self.close_changes(),
            VariantWish::Take => self.take_changes(),
            VariantWish::GoTo(spot) => self.go_to_change(spot),
        }
    }

    /// Говорит, почему не вышло, и отдаёт то, что вышло.
    fn explain_refusal<T>(&mut self, done: Result<T, Refusal>) -> Option<T> {
        match done {
            Ok(done) => Some(done),
            Err(refusal) => {
                self.state.notify(notices::core_refusal_text(&refusal));
                None
            }
        }
    }

    /// Показывает ветку. Объяснить отказ — дело того, кто просил.
    pub(super) fn try_show_variant(&mut self, variant: VariantId) -> Result<(), NotShown> {
        // Дубль принадлежит ветке, под которую говорили, а открытая обрезка — тому, что на экране.
        self.keep_voice_take_now();
        self.finish_open_crop();
        self.controller.show_variant(variant)?;
        self.follow_shown();
        Ok(())
    }

    /// То же по просьбе человека: причину отказа он прочитает в окне. Отвечает, на экране ли ветка.
    pub(super) fn show_variant(&mut self, variant: VariantId) -> bool {
        match self.try_show_variant(variant) {
            Ok(()) => true,
            Err(NotShown::GestureOpen) => {
                self.state.notify("Finish the current change first.");
                false
            }
            Err(NotShown::Refused(refusal)) => {
                self.state.notify(notices::core_refusal_text(&refusal));
                false
            }
        }
    }

    /// На экране другая ветка: инструменты, открытые на клипах прежней, закрываются, выделение живых клипов остаётся.
    fn follow_shown(&mut self) {
        let now = self.controller.variant();
        let was = self.variants.shown.replace(now);
        if was.is_none_or(|was| was == now) {
            return;
        }
        self.state.canvas.reset();
        self.state.mask_tool.close();
        self.state.pin_tool.close();
        self.state.color_hand.put_away();
        self.state.track_tool.close();
        self.state.title_tool = Default::default();
        self.state.timeline.cancel_interaction();
        self.state.timeline.keys.clear_selection();
        self.state.marker.cancel_interaction();
        self.preview = None;
        self.resync_selection();
        self.resync_marker();
        self.resync_library_selection();
        self.sync_playback_plan();
    }

    fn make_variant(&mut self, name: Option<String>) {
        let name = name.unwrap_or_else(|| free_name(self.controller.variants()));
        let made = self.controller.make_variant(&name);
        if let Some(made) = self.explain_refusal(made)
            && self.show_variant(made)
        {
            let now = "The project it grew from stays as it was.";
            self.state.notify(format!("You are in “{name}” now. {now}"));
        }
    }

    /// Открывает работу ветки. На экране встаёт та, куда её принимают: отмечают клипы на ней.
    fn open_changes(&mut self, from: VariantId) {
        let variants = self.controller.variants();
        let parent = |id| variants.iter().find(|own| own.id == id)?.parent;
        let shown = self.controller.variant();
        // Свежее из родителя берут в ту, что выросла из него и показана; во всех остальных случаях работа идёт к родителю.
        let into = if parent(shown) == Some(from) {
            Some(shown)
        } else {
            parent(from)
        };
        let from_name = named(variants, from);
        let open = self.state.variants.taking.as_ref();
        if open.is_some_and(|open| (open.from, Some(open.into)) == (from, into)) {
            // Уже открыта: снятые галочки остаются снятыми.
            self.variants.wants_panel = true;
            return;
        }
        if let Some(into) = into
            && self.show_variant(into)
        {
            self.state.variants.taking = Some(Taking::of(from, into, from_name));
            self.variants.wants_panel = true;
        }
    }

    pub(super) fn close_changes(&mut self) {
        self.state.variants.taking = None;
        self.variants.rehearsing = None;
        self.variants.peeked = None;
    }

    /// Escape закрывает панель. Меню, вопросы и поля берут его раньше.
    pub(super) fn follow_changes_key(&mut self, ui: &Ui) {
        let context = ui.ctx();
        let is_free = self.state.variants.taking.is_some()
            && !self.modal_blocks_editor_input()
            && !context.text_edit_focused()
            && !egui::Popup::is_any_open(context)
            && !self.controller.gesture_active();
        let pressed = || context.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if is_free && pressed() {
            self.close_changes();
        }
    }

    /// Принимает выбранное: одной записью истории.
    fn take_changes(&mut self) {
        let Some(taking) = &mut self.state.variants.taking else {
            return;
        };
        let count = taking.chosen();
        let rehearsed = taking.rehearsed_now().map(|own| &own.outcome);
        let work = rehearsed.and_then(|own| own.as_ref().ok()?.work.as_ref());
        let Some(work) = work else {
            // Без примерки человек не узнал бы, что едет следом.
            return self
                .state
                .notify("Still checking what comes along. Try again in a moment.");
        };
        let name = taking.from_name.clone();
        let work = AcceptWork {
            mode: EditMode::Apply,
            label: Some(name.clone()),
            ..work.clone()
        };
        match self.controller.accept_work(&work) {
            Ok(_) => {
                self.close_changes();
                self.resync_selection();
                self.resync_marker();
                self.sync_playback_plan();
                let undo = main_chord_of(EditorActionRequest::Undo).unwrap_or_default();
                let taken = changes(count);
                self.state.notify(format!(
                    "Took {taken} from “{name}”. {undo} takes them back."
                ));
            }
            Err(refusal) => {
                let told = self.untaken(&work, &refusal);
                if let Some(taking) = &mut self.state.variants.taking {
                    taking.problem = Some(told);
                }
            }
        }
    }

    fn untaken(&self, work: &AcceptWork, refusal: &Refusal) -> String {
        notices::untaken_text(refusal, |units: &[Unit]| {
            let ours = self.controller.stored_document();
            let place = self.controller.place();
            let theirs = self.controller.read_near(Seat {
                variant: work.from,
                place,
            });
            let theirs = theirs.as_deref().unwrap_or(ours);
            names_of(units, [theirs, ours])
        })
    }

    fn go_to_change(&mut self, spot: Spot) {
        self.open_sequence(spot.sequence);
        if let Some(clip) = spot.clip {
            self.state.select_clip(clip);
        }
        if let Some(marker) = spot.marker {
            self.state.marker.select(marker);
        }
        self.apply_transport_action(TransportAction::Seek(spot.at));
    }

    /// Что показать плееру вместо принимающей ветки, пока на глаз нажимают. Документ и таймлайн остаются прежними.
    pub(super) fn peeked_variant(&mut self) -> Option<LivePreview> {
        let taking = self.state.variants.taking.as_ref();
        let Some(from) = taking.filter(|own| own.is_peeking()).map(|own| own.from) else {
            self.variants.peeked = None;
            return None;
        };
        let mut variants = self.controller.variants().iter();
        let revision = variants.find(|own| own.id == from)?.revision;
        // Составной клип, вид и формат в той ветке могут быть другими: тогда видно ближайшее к ним.
        let seat = Seat {
            variant: from,
            place: self.controller.place(),
        };
        let known = self.variants.peeked.as_ref();
        let is_fresh = known.is_some_and(|own| own.seat == seat && own.revision == revision);
        if !is_fresh {
            // Отказ — ветку только что убрали: в следующем кадре закроется и сама панель.
            let document = self.controller.read_near(seat).ok()?;
            self.variants.peeked = Some(Peeked {
                seat,
                revision,
                document,
            });
        }
        let peeked = self.variants.peeked.as_ref()?;
        Some(LivePreview::Variant(OtherVariant::new(&peeked.document)))
    }
}

fn is_same_reading(one: &Reading, other: &Reading) -> bool {
    match (one, other) {
        (Reading::Ready(one), Reading::Ready(other)) => Arc::ptr_eq(one, other),
        _ => one == other,
    }
}
