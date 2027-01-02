//! К чему относится Delete: к тому, что выбрали последним. Хозяин ответа один — этот файл.
//!
//! Выбранного на экране бывает сразу много: клип на дорожке, ключ под ним, булавка на кадре, карточка в библиотеке. Каждый стол
//! подсвечивает своё, и друг другу они не мешают, а цель у Delete одна. Поэтому методы выбора у столов видны только внутри
//! `state`: окно зовёт методы [`UiState`], и каждый записывает, что выбрали. Нажатие, которое ничего не выбирает и не снимает (пустое
//! место панели, кнопки плеера, линейка, когда на дорожках выбран только клип), цели не меняет.
//!
//! Правило держится на том, что видно: Delete о том, что подсвечено последним. Поэтому клипы, которые вернула отмена, — тоже выбор: окно их
//! выделяет, а прежнее гасит. Поставленное щелчком внутри клипа — тоже ([`Placed`]): следующий Delete убирает точку, а не всю фигуру.
//!
//! Человек сам снял выбор части — Escape, Done, щелчок по линейке или по пустому месту, — а клип остался подсвечен: на экране выбран
//! только он, и Delete снова о нём ([`UiState::let_go`]). Часть стёрли или она исчезла — цели нет: второй Delete подряд клипа не трогает.
//!
//! Чего не видно, того Delete не трогает: кто рисует выбранное, тот его и отмечает (`in_sight`). Отменённый жест кончает и выбор, который
//! начал.
//!
//! Ответа службы человек мог и не дождаться. Просьба помнит [`ChoiceTurn`] той минуты: выбрали с тех пор другое — готовое ложится в проект
//! молча, не выбирали ничего — оно и выбрано.
//!
//! Новый вид выбора начинается с имени в [`LastChoice`]: без него не соберутся ни удаление, ни копирование, ни таблица тестов.
use super::{
    UiState,
    effect_choice::ChosenEffect,
    key_desk::KeyframeSelection,
    mask_tool::{ColorPick, MaskGesture, MaskGrip},
    particle_desk::{ParticleGrip, ParticleHold},
    pin_tool::PinGrip,
    speech_selection::WordSpan,
    zone_desk::ZoneGrip,
};
use crate::{
    library::CardKey,
    model::{
        copies::ZoneNumber,
        ids::{ClipId, EffectId, MarkerId, MaskId, NoteId, ObjectId, TableId, TransitionId},
        mask::{MaskOwner, MaskVector},
        pins::PinNumber,
        simulation::ForceNumber,
        time::Time,
    },
};

/// Вещь, выбранная последней. Наборы (клипы, ключи, ноты, слова) лежат у своих столов: здесь только то, чей набор последний.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LastChoice {
    /// Ничего не выбирали, или выбранного больше нет. Прежний выбор на его место не встаёт.
    #[default]
    Nothing,
    Clips,
    Transition(TransitionId),
    Marker(MarkerId),
    /// Отрезок времени на линейке.
    Range,
    Keys,
    Notes,
    Mask(MaskId),
    /// Точка готового контура маски.
    MaskPoint {
        mask: MaskId,
        index: usize,
    },
    /// Точки контура, который ещё рисуют.
    Contour,
    /// Точки пути, который ведут пером.
    PenPath,
    Pin {
        clip: ClipId,
        pin: PinNumber,
    },
    Effect {
        clip: ClipId,
        effect: ChosenEffect,
    },
    /// Зона копий.
    Zone {
        clip: ClipId,
        zone: ZoneNumber,
    },
    /// Сила частиц.
    Force {
        clip: ClipId,
        force: ForceNumber,
    },
    /// Точка готового пути, нарисованного пером.
    Knot {
        clip: ClipId,
        index: usize,
    },
    /// Предмет, за которым следят.
    Tracked(ObjectId),
    /// Слова расшифровки.
    Words,
    Card(CardKey),
    /// Открытая таблица: её строки и колонки убирают только их собственным меню.
    TableCells,
}

impl LastChoice {
    /// Часть выделенного клипа: видна, только пока он выделен.
    pub const fn is_inside_clip(self) -> bool {
        match self {
            Self::Keys
            | Self::Notes
            | Self::Mask(_)
            | Self::MaskPoint { .. }
            | Self::Contour
            | Self::Pin { .. }
            | Self::Effect { .. }
            | Self::Zone { .. }
            | Self::Force { .. }
            | Self::Knot { .. }
            | Self::Tracked(_) => true,
            Self::Nothing
            | Self::Clips
            | Self::Transition(_)
            | Self::Marker(_)
            | Self::Range
            | Self::PenPath
            | Self::Words
            | Self::Card(_)
            | Self::TableCells => false,
        }
    }

    /// Собственного номера нет: ключ зовут по времени, точку — по порядку, и на том же месте может встать соседняя.
    pub const fn is_nameless(self) -> bool {
        matches!(
            self,
            Self::Keys | Self::Knot { .. } | Self::MaskPoint { .. }
        )
    }
}

/// Который это выбор по счёту.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChoiceTurn(u64);

/// То, что человек ставит щелчком прямо сейчас. Просьба поставить уже ушла, а самой вещи ещё нет: выбрана она станет, когда ляжет правка.
/// Отказали — не выбрано ничего нового.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Placed {
    Key(KeyframeSelection),
    Knot { clip: ClipId, index: usize },
    MaskPoint { mask: MaskId, index: usize },
}

impl UiState {
    /// Щёлкнули, чтобы поставить `placed`. Зовут вместе с правкой, которая это сделает.
    pub fn place(&mut self, placed: Placed) {
        self.placed = Some(placed);
    }

    pub fn forget_placed(&mut self) {
        self.placed = None;
    }

    pub fn take_placed(&mut self) -> Option<Placed> {
        self.placed.take()
    }

    /// Поставленное стоит, и дальше Delete о нём.
    pub fn choose_placed(&mut self, placed: Placed) {
        match placed {
            Placed::Key(key) => self.choose_keys(vec![key]),
            Placed::Knot { clip, index } => self.choose_knot(clip, index),
            Placed::MaskPoint { mask, index } => {
                self.record(LastChoice::MaskPoint { mask, index });
            }
        }
    }

    /// Выбранное последним, если оно ещё выбрано. Снятый выбор прежнему места не уступает.
    pub fn last_choice(&self) -> LastChoice {
        let is_still_chosen = match self.last_choice {
            LastChoice::Nothing => true,
            LastChoice::Clips => !self.selection.clips().is_empty(),
            LastChoice::Transition(transition) => self.selection.transition() == Some(transition),
            LastChoice::Marker(marker) => self.marker.is_selected(marker),
            LastChoice::Range => self.timeline.range.is_marked(),
            LastChoice::Keys => !self.timeline.keys.selected().is_empty(),
            LastChoice::Notes => !self.timeline.notes.selected().is_empty(),
            LastChoice::Mask(mask) | LastChoice::MaskPoint { mask, .. } => {
                self.mask_tool.edited() == Some(mask)
            }
            LastChoice::Contour => self.mask_tool.draft().is_some(),
            LastChoice::PenPath => self.draw_tool.pen().is_some(),
            LastChoice::Pin { clip, pin } => {
                self.pin_tool.clip() == Some(clip) && self.pin_tool.chosen() == Some(pin)
            }
            // Среди правок, зон и сил одна открыта всегда, и снять их выбор нельзя: можно только выбрать другое. Точка пути
            // выбрана, пока она последняя: усы видны только у неё.
            LastChoice::Effect { .. }
            | LastChoice::Zone { .. }
            | LastChoice::Force { .. }
            | LastChoice::Knot { .. } => true,
            LastChoice::Tracked(object) => self.track_tool.open_object() == Some(object),
            LastChoice::Words => self.speech_selection.span().is_some(),
            LastChoice::Card(key) => self.library.is_card_selected(key),
            LastChoice::TableCells => self.tables.open_table().is_some(),
        };
        if is_still_chosen {
            self.last_choice
        } else {
            LastChoice::Nothing
        }
    }

    pub(super) fn record(&mut self, choice: LastChoice) {
        self.last_choice = choice;
        self.choice_turn.0 += 1;
    }

    /// Взялись рукой. Уже выбранное остаётся прежним выбором, и отменённый жест его не кончает.
    fn hold(&mut self, choice: LastChoice) {
        if self.last_choice() != choice {
            self.record(choice);
        }
    }

    /// Тот же ключ, выбранный ещё раз, — уже другой выбор.
    pub const fn choice_turn(&self) -> ChoiceTurn {
        self.choice_turn
    }

    /// Цели у Delete больше нет, пока не выберут снова: сменилось место на экране.
    pub fn forget_choice(&mut self) {
        self.last_choice = LastChoice::Nothing;
    }

    /// Выбранного больше нет: его убрали или отменили. Подсветка снимается вместе с целью: вернись эта вещь повтором, она не
    /// выглядела бы выбранной.
    pub fn drop_choice(&mut self) {
        match self.last_choice {
            // Рука, которая вела ключи, тоже пуста: иначе с концом жеста они подсветились бы снова.
            LastChoice::Keys => {
                self.timeline.keys.end_drag();
                self.timeline.keys.clear_selection();
            }
            LastChoice::Pin { .. } => self.pin_tool.choose(None),
            LastChoice::Words => self.speech_selection.clear(),
            // Клипы, маркер, переход, ноты и карточку снимают их столы, когда меняется проект. У остальных подсветки нет: открыта
            // всегда какая-то.
            LastChoice::Nothing
            | LastChoice::Clips
            | LastChoice::Transition(_)
            | LastChoice::Marker(_)
            | LastChoice::Range
            | LastChoice::Notes
            | LastChoice::Mask(_)
            | LastChoice::MaskPoint { .. }
            | LastChoice::Contour
            | LastChoice::PenPath
            | LastChoice::Effect { .. }
            | LastChoice::Zone { .. }
            | LastChoice::Force { .. }
            | LastChoice::Knot { .. }
            | LastChoice::Tracked(_)
            | LastChoice::Card(_)
            | LastChoice::TableCells => {}
        }
        self.forget_choice();
    }

    /// Снова взялись за сами клипы, уже выделенные: ключ, нота и булавка внутри больше не выбраны.
    pub fn return_to_clips(&mut self) {
        self.timeline.keys.clear_selection();
        self.leave_parts();
        self.record(LastChoice::Clips);
    }

    /// Человек сам закончил с частью клипа: закрыл маску, булавки, слежение. Перед ним снова клип. Выбранное после этой части
    /// остаётся целью.
    fn step_out(&mut self, is_here: impl Fn(LastChoice) -> bool) {
        let last = self.last_choice();
        if last == LastChoice::Nothing || is_here(last) {
            self.return_to_lit();
        }
    }

    /// На дорожках осталось подсвеченным одно: клипы или переход.
    fn return_to_lit(&mut self) {
        let transition = self.selection.transition();
        self.record(transition.map_or(LastChoice::Clips, LastChoice::Transition));
    }

    /// Человек сам снял выбор: `unlight` гасит его. Целью был он — цель теперь то, что осталось подсвеченным. Снимать было нечего или
    /// последним выбрали другое — цель прежняя.
    fn let_go(&mut self, is_it: impl Fn(LastChoice) -> bool, unlight: impl FnOnce(&mut Self)) {
        let was_last = is_it(self.last_choice());
        unlight(self);
        if was_last {
            self.return_to_lit();
        }
    }

    pub fn leave_keys(&mut self) {
        self.let_go(
            |last| last == LastChoice::Keys,
            |own| own.timeline.keys.clear_selection(),
        );
    }

    pub fn leave_notes(&mut self) {
        self.let_go(
            |last| last == LastChoice::Notes,
            |own| own.timeline.notes.clear_selection(),
        );
    }

    /// Щёлкнули по пустому месту линейки.
    pub fn leave_marker(&mut self) {
        self.let_go(
            |last| matches!(last, LastChoice::Marker(_)),
            |own| own.marker.clear(),
        );
    }

    /// Инструмент рисования положили. Недоведённого пути больше нет.
    pub fn leave_drawing(&mut self) {
        self.let_go(
            |last| last == LastChoice::PenPath,
            |own| own.draw_tool.put_away(),
        );
    }

    /// На экране другое место: ключей и нот, выбранных в прежнем, здесь нет.
    pub fn forget_keys_and_notes(&mut self) {
        self.timeline.keys.clear_selection();
        self.timeline.notes.clear_selection();
    }

    pub fn choose_keys(&mut self, keys: Vec<KeyframeSelection>) {
        self.timeline.keys.select_all(keys);
        self.record(LastChoice::Keys);
    }

    /// Правой кнопкой щёлкнули по ключу: меню о нём, а если он среди выбранных — обо всех.
    pub fn point_at_key(&mut self, key: KeyframeSelection) {
        if self.last_choice() != LastChoice::Keys || !self.timeline.keys.is_selected(key) {
            self.choose_keys(vec![key]);
        }
    }

    /// Щелчок с Shift: ключ добавляется к выбранным или уходит из них. Выбирали с тех пор другое — набор начинается заново: за ключами
    /// тем временем не следили, и на месте выбранного мог встать сосед.
    pub fn toggle_key(&mut self, key: KeyframeSelection) {
        if self.last_choice() != LastChoice::Keys {
            self.timeline.keys.clear_selection();
        }
        self.timeline.keys.toggle_selected(key);
        self.record(LastChoice::Keys);
        if self.timeline.keys.selected().is_empty() {
            self.return_to_lit();
        }
    }

    /// Берёт ключ в руку. Он из выбранных — едут все, и выбор прежний. `false` — рука уже занята.
    pub fn take_key(&mut self, grabbed: KeyframeSelection, pressed_at: Time) -> bool {
        if self.timeline.keys.drag().is_some() {
            return false;
        }
        self.point_at_key(grabbed);
        self.timeline.keys.begin_drag(grabbed, pressed_at)
    }

    /// Раскрывает и сворачивает ряды ключей. Выбранное в свёрнутых остаётся выбранным: его не видно, и Delete его не трогает
    /// (`in_sight`), а на клип под ним не переезжает. Раскрыли снова — выбрано то же.
    pub fn toggle_key_panel(&mut self) {
        self.timeline.keys.toggle();
    }

    pub fn choose_notes(&mut self, notes: Vec<NoteId>) {
        self.timeline.notes.select(notes);
        self.record(LastChoice::Notes);
    }

    /// Ноты, которые только что поставили.
    pub fn choose_placed_notes(&mut self, notes: Vec<NoteId>) {
        self.timeline.notes.select_placed(notes);
        self.record(LastChoice::Notes);
    }

    /// Снова взялись за ноты, которые уже выбраны.
    pub fn return_to_notes(&mut self) {
        self.record(LastChoice::Notes);
    }

    /// Выбирали с тех пор другое — набор начинается заново, как у ключей.
    pub fn toggle_note(&mut self, note: NoteId) {
        if self.last_choice() != LastChoice::Notes {
            self.timeline.notes.clear_selection();
        }
        self.timeline.notes.toggle_selected(note);
        self.record(LastChoice::Notes);
        if self.timeline.notes.selected().is_empty() {
            self.return_to_lit();
        }
    }

    /// Только что поставленный маркер. Выделенные клипы остаются: маркер ставят и посреди работы с ними.
    pub fn choose_new_marker(&mut self, marker: MarkerId) {
        self.marker.select(marker);
        self.record(LastChoice::Marker(marker));
    }

    /// Открывает поле имени маркера: сам он при этом выбран.
    pub fn open_marker_name(&mut self, marker: MarkerId) {
        self.select_marker(marker);
        self.marker.open_editor(marker);
    }

    pub fn mark_range_start(&mut self, at: Time) {
        self.timeline.range.set_start(at);
        self.focus_range();
    }

    pub fn mark_range_end(&mut self, at: Time) {
        self.timeline.range.set_end(at);
        self.focus_range();
    }

    /// Отрезок начали тянуть по линейке.
    pub fn begin_range(&mut self, at: Time) {
        self.timeline.range.begin_drag(at);
        self.focus_range();
    }

    /// Открывает маску: в просмотре появляются её ручки, в инспекторе — её настройки.
    pub fn edit_mask(&mut self, mask: MaskId) {
        self.mask_tool.edit(mask);
        self.record(LastChoice::Mask(mask));
    }

    /// Взялись за ручки открытой маски, на кадре или в инспекторе.
    pub fn return_to_mask(&mut self) {
        if let Some(mask) = self.mask_tool.edited() {
            self.record(LastChoice::Mask(mask));
        }
    }

    /// Взялись за ручку на кадре. Ручка точки — это сама точка.
    pub fn hold_mask(&mut self, gesture: MaskGesture) {
        let (mask, grip) = (gesture.mask, gesture.grip);
        self.mask_tool.begin(gesture);
        match grip {
            MaskGrip::Point(index) | MaskGrip::Bend { point: index, .. } => {
                self.hold(LastChoice::MaskPoint { mask, index });
            }
            MaskGrip::Body
            | MaskGrip::Side { .. }
            | MaskGrip::Rotate
            | MaskGrip::Scale
            | MaskGrip::Feather => self.return_to_mask(),
        }
    }

    /// Новая точка контура сразу в руке, но на контуре её ещё нет: под её номером пока стоит соседняя.
    pub fn hold_placed_point(&mut self, gesture: MaskGesture, index: usize) {
        let mask = gesture.mask;
        self.mask_tool.begin(gesture);
        self.return_to_mask();
        self.place(Placed::MaskPoint { mask, index });
    }

    /// Нажали на цвет для открытой маски.
    pub fn pick_mask_color(&mut self, pick: ColorPick) {
        self.mask_tool.begin_pick(pick);
        self.return_to_mask();
    }

    /// Начинает контур новой маски.
    pub fn draw_mask(&mut self, clip: ClipId, owner: MaskOwner) {
        self.mask_tool.draw(clip, owner);
        self.record(LastChoice::Contour);
    }

    pub fn place_contour_point(&mut self, place: MaskVector) {
        if let Some(draft) = self.mask_tool.draft_mut() {
            draft.place(place);
            self.record(LastChoice::Contour);
        }
    }

    /// Человек закончил с маской или передумал её рисовать.
    pub fn leave_mask(&mut self) {
        self.step_out(|last| {
            matches!(
                last,
                LastChoice::Mask(_) | LastChoice::MaskPoint { .. } | LastChoice::Contour
            )
        });
        self.mask_tool.close();
    }

    /// Точка пути, который ведут пером. `at` — мгновение, с которого он начат.
    pub fn place_pen_point(&mut self, at: Time, place: MaskVector) {
        self.draw_tool.pen_from(at).place(place);
        self.record(LastChoice::PenPath);
    }

    /// `None` — выбор сняли.
    pub fn choose_pin(&mut self, clip: ClipId, pin: Option<PinNumber>) {
        if let Some(pin) = pin {
            self.pin_tool.choose(Some(pin));
            self.record(LastChoice::Pin { clip, pin });
        } else {
            self.let_go(
                |last| matches!(last, LastChoice::Pin { .. }),
                |own| own.pin_tool.choose(None),
            );
        }
    }

    pub fn hold_pin(&mut self, grip: PinGrip) {
        let (clip, pin) = (grip.clip.id(), grip.pin);
        self.pin_tool.hold(grip);
        self.record(LastChoice::Pin { clip, pin });
    }

    /// Человек закончил с булавками.
    pub fn leave_pins(&mut self) {
        self.step_out(|last| matches!(last, LastChoice::Pin { .. }));
        self.pin_tool.close();
    }

    pub fn choose_effect(&mut self, clip: ClipId, effect: ChosenEffect) {
        self.effect_choice.choose(clip, effect);
        self.record(LastChoice::Effect { clip, effect });
    }

    /// Предложенная коррекция легла на клип от движения ручки. Выбрана по-прежнему она, но теперь у неё есть номер.
    pub fn offer_landed(&mut self, clip: ClipId, effect: EffectId) {
        let effect = ChosenEffect::Placed(effect);
        self.effect_choice.choose(clip, effect);
        self.last_choice = LastChoice::Effect { clip, effect };
    }

    /// Открывает в инспекторе только что добавленный эффект.
    pub fn reveal_effect(&mut self, clip: ClipId, effect: EffectId) {
        self.choose_effect(clip, ChosenEffect::Placed(effect));
        self.added_effect = Some(effect);
    }

    /// Эффект положен сразу на несколько выделенных, а ручки показывают у клипа `clip`. Выделение остаётся.
    pub fn narrow_to_effect(&mut self, clip: ClipId, effect: EffectId) {
        self.effect_choice.narrow(clip, effect, &self.selection);
    }

    pub fn choose_zone(&mut self, clip: ClipId, zone: ZoneNumber) {
        self.zones.choose(clip, zone);
        self.record(LastChoice::Zone { clip, zone });
    }

    pub fn hold_zone(&mut self, grip: ZoneGrip) {
        let (clip, zone) = (grip.clip.id(), grip.zone);
        self.zones.hold(grip);
        self.record(LastChoice::Zone { clip, zone });
    }

    pub fn choose_force(&mut self, clip: ClipId, force: ForceNumber) {
        self.particles.choose(clip, force);
        self.record(LastChoice::Force { clip, force });
    }

    /// Источник и ветер у частиц одни: за них берутся, но не выбирают, и убрать их нельзя.
    pub fn hold_particles(&mut self, grip: ParticleGrip) {
        let clip = grip.clip.id();
        let held = match grip.hold {
            ParticleHold::Force(force) | ParticleHold::ForceEdge(force) => Some(force),
            ParticleHold::Source | ParticleHold::SourceEdge | ParticleHold::Wind => None,
        };
        self.particles.hold(grip);
        if let Some(force) = held {
            self.record(LastChoice::Force { clip, force });
        }
    }

    pub fn hold_knot(&mut self, clip: ClipId, index: usize) {
        self.hold(LastChoice::Knot { clip, index });
    }

    pub fn choose_knot(&mut self, clip: ClipId, index: usize) {
        self.record(LastChoice::Knot { clip, index });
    }

    /// Показывает на кадре рамку и путь предмета, по которому щёлкнули.
    pub fn choose_tracked(&mut self, object: ObjectId) {
        self.track_tool.open(object);
        self.record(LastChoice::Tracked(object));
    }

    /// Взялись за рамку или углы предмета, который уже показан.
    pub fn return_to_tracked(&mut self) {
        if let Some(object) = self.track_tool.open_object() {
            self.record(LastChoice::Tracked(object));
        }
    }

    /// Показывает предмет и даёт поправить его рамку.
    pub fn fix_tracked(&mut self, object: ObjectId) {
        self.track_tool.fix(object);
        self.record(LastChoice::Tracked(object));
    }

    /// Показывает предмет и даёт поставить углы его поверхности.
    pub fn fit_tracked(&mut self, object: ObjectId) {
        self.track_tool.fit(object);
        self.record(LastChoice::Tracked(object));
    }

    /// Поиск нашёл предмет, и его видно на кадре. Искал он сам по себе, пока человек занимался другим: выбором это не считается.
    pub fn show_tracked(&mut self, object: ObjectId) {
        self.track_tool.open(object);
    }

    /// Человек закончил с предметом: рамки и пути на кадре больше нет.
    pub fn leave_tracked(&mut self) {
        self.step_out(|last| matches!(last, LastChoice::Tracked(_)));
        self.track_tool.close_object();
    }

    pub fn choose_words(&mut self, words: WordSpan) {
        self.speech_selection.select(words);
        self.record(LastChoice::Words);
    }

    pub fn choose_card(&mut self, key: CardKey) {
        self.library.select_card(key);
        self.record(LastChoice::Card(key));
    }

    /// Файл дочитался, и вместо строки импорта в библиотеке стоит материал. Меняется только номер у выбранного: выбрали с тех пор
    /// другую карточку или клип — готовый файл их не трогает.
    pub fn card_became(&mut self, row: CardKey, ready: CardKey) {
        let is_last = self.last_choice() == LastChoice::Card(row);
        if self.library.is_card_selected(row) {
            self.library.select_card(ready);
        }
        if is_last {
            self.record(LastChoice::Card(ready));
        }
    }

    /// Отмена вернула клипы. Они выделены, и Delete теперь о них, а выбранное перед отменой гаснет: иначе на экране светилось бы одно, а
    /// стиралось другое.
    pub fn select_returned(&mut self, clips: &[ClipId]) {
        match self.last_choice() {
            LastChoice::Marker(_) => self.marker.clear(),
            LastChoice::Keys => self.timeline.keys.clear_selection(),
            LastChoice::Words => self.speech_selection.clear(),
            LastChoice::Card(_) => self.library.clear_card(),
            // Отрезок нужен не только Delete: им играют и выводят. Отмена его не снимает.
            LastChoice::Range => {}
            // Часть клипа видна, пока он выделен, а выделен теперь не он.
            LastChoice::Notes
            | LastChoice::Pin { .. }
            | LastChoice::Mask(_)
            | LastChoice::MaskPoint { .. }
            | LastChoice::Contour
            | LastChoice::Knot { .. }
            | LastChoice::Effect { .. }
            | LastChoice::Zone { .. }
            | LastChoice::Force { .. }
            | LastChoice::Tracked(_) => {}
            // Клипы и переход уступают выделению вернувшихся.
            LastChoice::Clips | LastChoice::Transition(_) => {}
            // Путь под пером и открытая таблица сами говорят, что ими заняты.
            LastChoice::PenPath | LastChoice::TableCells | LastChoice::Nothing => {}
        }
        self.set_selection(clips, false);
    }

    /// Открывает таблицу на месте таймлайна.
    pub fn open_table(&mut self, table: TableId) {
        self.tables.open(table);
        self.leave_parts();
        self.record(LastChoice::TableCells);
    }

    /// Щёлкнули по открытой таблице.
    pub fn choose_table_cells(&mut self) {
        self.record(LastChoice::TableCells);
    }

    /// Человек закрыл таблицу: на её месте снова дорожки с выделенными клипами.
    pub fn leave_table(&mut self) {
        self.step_out(|last| last == LastChoice::TableCells);
        self.tables.close();
    }
}

#[cfg(test)]
#[path = "last_choice_tests.rs"]
mod tests;
