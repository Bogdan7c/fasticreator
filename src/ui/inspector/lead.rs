//! Кто ведёт ручку: другая ручка или звук.
//!
//! В покое об этом ничего не напоминает: предложения лежат в меню ромбика под правой кнопкой. У
//! ведомой ручки вместо ромбика стоит цепочка, и щелчок по ней раскрывает настройку прямо под
//! строкой. Пересчёт записан так, как о нём говорят: «пока та идёт от — до, эта идёт от — до».
use super::columns::label_width;
use super::ear_rows::EarRows;
use super::formula::{self, FormulaRows};
use super::outside;
use super::rows::{
    Edits, Home, NumberRowSpec, ROW_HEIGHT, TypedRange, combo_row, details_open, label_column,
    number_row,
};
use super::selection_view::{InspectorSelection, PropertyValue};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::{
        ear::{Ear, EarParameter, PitchRange},
        ids::ClipId,
        keyframe::{KeyframeParameter, TimeShift},
        lead::{KnobAddress, Lead, LeadScale, LeadSource, LeadWay},
        project::Clip,
        time::Time,
    },
    theme::shape::TINY_ICON,
    widgets::{
        chrome::{SliderScale, report_button_accessibility, toggle_switch_with},
        control::{Availability, Selection},
        icons::{IconKind, draw_icon},
        menu::{MENU_WIDTH, menu_header, menu_marked_row, menu_row},
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        segmented::segmented,
    },
};
use egui::{Align, Id, Layout, Popup, Pos2, Rect, Response, Sense, Ui, Vec2};
use property::{KnobKind, NumberKnob};
use std::cmp::Reverse;

/// Отступ раскрытой настройки: видно, к какой ручке она относится.
const INDENT: f32 = 10.0;
/// Ширина поля в паре «от — до».
const PAIR_FIELD: f32 = 62.0;
const CHAIN_SIZE: f32 = TINY_ICON;
/// От начала подписей до середины цепочки: она стоит на поле панели.
const CHAIN_GAP: f32 = 5.0;
/// Какую часть хода ползунка ручка проходит под звук сначала.
const USUAL_PUSH: f32 = 0.25;

/// Слова пары «от — до».
struct PairWords {
    /// Имена двух полей для egui.
    salts: [&'static str; 2],
    label: &'static str,
    hint: &'static str,
}

const LEADING: PairWords = PairWords {
    salts: ["lead-from-start", "lead-from-end"],
    label: "While it goes",
    hint: "The leading control goes from here to here",
};
const LED: PairWords = PairWords {
    salts: ["lead-to-start", "lead-to-end"],
    label: "This goes",
    hint: "This control goes from here to here. Swap the numbers to go the other way",
};

/// Чья настройка раскрыта и какой клип в ней смотрят, пока ведущую ещё не выбрали.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Opened {
    reader: KnobAddress,
    browsing: Option<ClipId>,
}

fn opened_id() -> Id {
    Id::new("knob-lead-opened")
}

fn opened(ui: &Ui) -> Option<Opened> {
    ui.data(|kept| kept.get_temp::<Option<Opened>>(opened_id()))
        .flatten()
}

fn open(ui: &Ui, opened: Option<Opened>) {
    ui.data_mut(|kept| kept.insert_temp(opened_id(), opened));
}

/// Ручку целиком решает ведущая: крутить её незачем, и об этом сказано.
pub(super) fn availability(
    selection: &InspectorSelection<'_>,
    parameter: KeyframeParameter,
    usual: Availability,
) -> Availability {
    let lead = selection
        .single_clip()
        .and_then(|clip| clip.lead(parameter));
    let decides = usual.is_enabled() && lead.is_some_and(Lead::decides);
    if decides && lead.is_some_and(|lead| lead.formula().is_some()) {
        return Availability::disabled(
            "A formula sets this control. Click the chain to change it.",
        );
    }
    if decides {
        return Availability::disabled(
            "Another control leads this one. Click the chain to change it.",
        );
    }
    usual
}

/// Всё, что нужно строкам настройки.
struct LeadRows<'a> {
    config: &'a AppConfig,
    selection: &'a InspectorSelection<'a>,
    clip: &'a Clip,
    parameter: KeyframeParameter,
    availability: Availability,
}

/// Где у ручки стоит цепочка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChainPlace {
    /// Ручку никто не ведёт.
    Absent,
    /// Перед названием: у ручки есть и своё значение, ключи ей по-прежнему нужны.
    BeforeLabel,
    /// На месте ромбика: ключи такой ручки ничего бы не изменили.
    OverDiamond,
}

/// Цепочка у ручки, за которой кто-то стоит, и раскрытая настройка под строкой.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    parameter: KeyframeParameter,
    slot: Rect,
    availability: Availability,
    edits: &mut Edits,
) -> ChainPlace {
    let Some(clip) = selection.single_clip() else {
        return ChainPlace::Absent;
    };
    let reader = KnobAddress {
        clip: clip.id(),
        knob: parameter,
    };
    let lead = clip.lead(parameter);
    let shown = opened(ui).filter(|opened| opened.reader == reader);
    if lead.is_none() && shown.is_none() {
        return ChainPlace::Absent;
    }
    let (chain_place, slot) = if lead.is_some_and(Lead::decides) {
        (ChainPlace::OverDiamond, slot)
    } else {
        let left = Pos2::new(ui.max_rect().left() - CHAIN_GAP, slot.center().y);
        let before = Rect::from_center_size(left, Vec2::new(CHAIN_SIZE, slot.height()));
        (ChainPlace::BeforeLabel, before)
    };
    let label = clip.parameter_label(parameter).unwrap_or_default();
    let id = ui.make_persistent_id(("lead-chain", parameter));
    let chain = ui.interact(slot, id, Sense::click());
    let hint = match (lead, shown.is_some()) {
        (_, true) => format!("Close the link of {label}"),
        (Some(lead), false) => match lead.formula() {
            Some(formula) => format!("{label} = {}", formula.text()),
            None => format!("{label} follows {}", leader_name(selection, lead)),
        },
        (None, false) => String::new(),
    };
    report_button_accessibility(&chain, Availability::enabled(), &hint);
    let color = match lead {
        Some(lead) if lead.is_on => config.theme.accent,
        _ => config.theme.text_secondary,
    };
    let place = Rect::from_center_size(slot.center(), Vec2::splat(CHAIN_SIZE));
    draw_icon(ui.painter(), place, IconKind::Link, color);
    if chain.stays_here().on_hover_text(hint).clicked() {
        let next = shown.is_none().then_some(Opened {
            reader,
            browsing: None,
        });
        open(ui, next);
    }
    if let Some(shown) = shown {
        let rows = LeadRows {
            config,
            selection,
            clip,
            parameter,
            availability,
        };
        ui.push_id(("lead", parameter), |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: INDENT as i8,
                    top: 2,
                    bottom: 8,
                    right: 0,
                })
                .show(ui, |ui| match lead {
                    Some(lead) => {
                        deed::leading(ui, &["knob.lead"], |ui| rows.lead(ui, shown, lead, edits));
                    }
                    None => {
                        deed::leading(ui, &["knob.lead"], |ui| rows.leader(ui, shown, None, edits));
                    }
                });
        });
    }
    chain_place
}

/// Предложения в меню ромбика: их видно, только если спросить.
pub(super) fn offers(
    menu: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    parameter: KeyframeParameter,
    ready: &mut Vec<EditorAction>,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    deed::leading(menu, &["outside_list.show", "outside_list.hide"], |menu| {
        outside::offer_row(menu, config, selection, parameter, ready)
    });
    if !clip.takes_lead(parameter) {
        return;
    }
    let open = |menu: &Ui| open(menu, Some(usual_view(clip.id(), parameter)));
    if deed::leading(menu, &["knob.lead"], |menu| {
        formula::offer_row(menu, config, selection, parameter, ready)
    }) {
        open(menu);
    }
    if let Some(number) = number_of(clip, parameter)
        && menu_row(menu, "Follow sound", config)
            .leads_to(&["knob.lead"])
            .clicked()
    {
        let lead = sound_lead(selection, clip, number);
        ready.push(EditorAction::Command(EditorCommand::LeadClipKnob {
            clip: clip.id(),
            parameter,
            lead: Some(Box::new(lead)),
        }));
        open(menu);
        menu.close();
    }
    let another = menu_row(menu, "Follow another control\u{2026}", config);
    if another.stays_here().clicked() {
        open(menu);
        menu.close();
    }
}

/// Одна строка про формулу для меню на названии ручки.
pub(super) fn offer_formula(
    menu: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    parameter: KeyframeParameter,
    ready: &mut Vec<EditorAction>,
) {
    if let Some(clip) = selection.single_clip()
        && deed::leading(menu, &["knob.lead"], |menu| {
            formula::offer_row(menu, config, selection, parameter, ready)
        })
    {
        open(menu, Some(usual_view(clip.id(), parameter)));
    }
}

/// Раскрытая настройка, в которой ещё ничего не искали.
const fn usual_view(clip: ClipId, knob: KeyframeParameter) -> Opened {
    Opened {
        reader: KnobAddress { clip, knob },
        browsing: None,
    }
}

/// Меню ромбика у ручки без ключей: в нём одни предложения.
pub(super) fn offers_menu(
    response: &Response,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    parameter: KeyframeParameter,
    ready: &mut Vec<EditorAction>,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    if !clip.takes_lead(parameter) {
        return;
    }
    Popup::context_menu(response).show(|menu| {
        menu.set_width(MENU_WIDTH);
        menu.spacing_mut().item_spacing.y = 2.0;
        let title = clip.parameter_label(parameter).unwrap_or_default();
        menu_header(menu, &title, config);
        offers(menu, config, selection, parameter, ready);
    });
}

fn number_of(clip: &Clip, parameter: KeyframeParameter) -> Option<&NumberKnob> {
    match clip.knob_of(parameter)?.kind() {
        KnobKind::Number(number) => Some(number),
        _ => None,
    }
}

/// Звук толкает ручку от её значения туда, где у ползунка больше места.
fn sound_lead(selection: &InspectorSelection<'_>, clip: &Clip, number: &NumberKnob) -> Lead {
    let sound = selection.sound();
    let from = selection.document().sound_under(clip.id(), &sound.music);
    let ear = Ear::new(from, sound.borders.of(PitchRange::Bass));
    let slider = number.slider();
    let own = number.default();
    let whole = slider.most - slider.least;
    let is_high = own > slider.least + whole / 2.0;
    let push = whole * USUAL_PUSH * if is_high { -1.0 } else { 1.0 };
    Lead::new(
        LeadSource::Sound(ear),
        LeadWay::OnTop,
        LeadScale::Numbers {
            from: [0.0, 1.0],
            to: [0.0, push],
        },
    )
}

/// За кем идёт ручка: словами для подсказки.
fn leader_name(selection: &InspectorSelection<'_>, lead: &Lead) -> String {
    let Some(piece) = lead.pieces().first() else {
        return "the sound".to_owned();
    };
    let clip = selection.document().clip(piece.clip);
    let knob = clip.and_then(|clip| clip.parameter_label(piece.knob));
    match (knob, clip) {
        (Some(knob), Some(clip)) => format!("{knob} of {}", clip.title()),
        _ => "another control".to_owned(),
    }
}

impl LeadRows<'_> {
    fn reader(&self) -> KnobAddress {
        KnobAddress {
            clip: self.clip.id(),
            knob: self.parameter,
        }
    }

    fn put(&self, lead: Lead, edits: &mut Edits) {
        edits.commands.push(EditorCommand::LeadClipKnob {
            clip: self.clip.id(),
            parameter: self.parameter,
            lead: Some(Box::new(lead)),
        });
    }

    /// Настройка существующей связи.
    fn lead(&self, ui: &mut Ui, shown: Opened, lead: &Lead, edits: &mut Edits) {
        if let Some(formula) = lead.formula() {
            let rows = FormulaRows {
                config: self.config,
                selection: self.selection,
                clip: self.clip,
                parameter: self.parameter,
                availability: self.availability,
            };
            rows.show(ui, lead, formula, edits);
            self.farewell(ui, lead, edits);
            return;
        }
        let mut changed = lead.clone();
        ui.horizontal(|row| {
            label_column(row, "Linked", self.config);
            let state = Selection::of(lead.is_on);
            let switch = toggle_switch_with(row, state, "Linked", self.availability, self.config);
            if switch.clicked() {
                changed.is_on = !lead.is_on;
            }
        });
        match &lead.source {
            LeadSource::Knob { delay, .. } => {
                self.leader(ui, shown, Some(lead), edits);
                self.scale(ui, lead, &mut changed, edits);
                self.delay(ui, *delay, &mut changed, edits);
            }
            LeadSource::Sound(ear) => self.sound(ui, lead, ear, &mut changed, edits),
            // Её строки показаны выше.
            LeadSource::Formula(_) => {}
        }
        if changed != *lead {
            self.put(changed, edits);
        }
        self.farewell(ui, lead, edits);
    }

    /// Как расстаться со связью: оставить движение или вернуться к своему значению.
    fn farewell(&self, ui: &mut Ui, lead: &Lead, edits: &mut Edits) {
        let is_formula = lead.formula().is_some();
        let (kept, parting) = if is_formula {
            (
                "Makes ordinary keyframes. The formula stays here, turned off, and can be turned on again",
                "Remove formula",
            )
        } else {
            (
                "Keeps the movement and forgets where it came from",
                "Unlink",
            )
        };
        ui.horizontal(|row| {
            // Спящую формулу в ключи уже превратили.
            // Ключи у всех копий клипа общие: свой ответ для каждой ими не записать.
            let can_bake = (lead.is_on || !is_formula) && !lead.differs_per_copy();
            if can_bake
                && row
                    .link("Turn into keyframes")
                    .leads_to(&["knob.bake"])
                    .on_hover_text(kept)
                    .clicked()
            {
                edits.commands.push(EditorCommand::BakeClipLead {
                    clip: self.clip.id(),
                    parameter: self.parameter,
                });
                if !is_formula {
                    open(row, None);
                }
            }
            row.with_layout(Layout::right_to_left(Align::Center), |end| {
                end.add_space(INDENT);
                if end.link(parting).clicked() {
                    edits.commands.push(EditorCommand::LeadClipKnob {
                        clip: self.clip.id(),
                        parameter: self.parameter,
                        lead: None,
                    });
                    open(end, None);
                }
            });
        });
    }

    /// Выбор ведущей: сначала клип, потом его ручка.
    fn leader(&self, ui: &mut Ui, shown: Opened, lead: Option<&Lead>, edits: &mut Edits) {
        let document = self.selection.document();
        let piece = lead.and_then(|lead| lead.pieces().first().copied());
        let current = shown.browsing.or(piece.map(|piece| piece.clip));
        // Ещё ничего не выбрали: показывается ближайший клип, которому есть чем вести.
        let current = current
            .or_else(|| self.nearest_clips().next().map(Clip::id))
            .unwrap_or(self.clip.id());
        let name = |clip: &Clip| {
            if clip.id() == self.clip.id() {
                "This clip".to_owned()
            } else {
                clip.title().to_owned()
            }
        };
        let label = document.clip(current).map(name).unwrap_or_default();
        combo_row(ui, self.config, "Clip", &label, self.availability, |menu| {
            for clip in self.nearest_clips() {
                let marked = clip.id() == current;
                if menu_marked_row(menu, &name(clip), marked, self.config).clicked() && !marked {
                    open(
                        menu,
                        Some(Opened {
                            browsing: Some(clip.id()),
                            ..shown
                        }),
                    );
                }
            }
        });
        let Some(clip) = document.clip(current) else {
            return;
        };
        let marked = piece.filter(|piece| piece.clip == current);
        let label = marked.and_then(|piece| clip.parameter_label(piece.knob));
        let label = label.unwrap_or_else(|| "Choose".to_owned());
        combo_row(
            ui,
            self.config,
            "Control",
            &label,
            self.availability,
            |menu| {
                let suited: Vec<_> = self.suited(clip).collect();
                if suited.is_empty() {
                    let note = "Nothing here can lead this control";
                    menu.colored_label(self.config.theme.text_secondary, note);
                }
                // Ведут обычно то, что уже движется: оно и стоит первым.
                let (moving, still): (Vec<_>, Vec<_>) = suited
                    .into_iter()
                    .partition(|source| clip.moves(source.knob));
                let has_moving = !moving.is_empty();
                let first_still = still.first().copied();
                if has_moving {
                    menu_header(menu, "Already moving", self.config);
                }
                for source in moving.into_iter().chain(still) {
                    if has_moving && first_still == Some(source) {
                        menu_header(menu, "Everything else", self.config);
                    }
                    let label = clip.parameter_label(source.knob).unwrap_or_default();
                    let is_current = marked == Some(source);
                    if menu_marked_row(menu, &label, is_current, self.config).clicked()
                        && !is_current
                        && let Some(lead) = document.usual_lead(source, self.reader())
                    {
                        self.put(lead, edits);
                        open(
                            menu,
                            Some(Opened {
                                browsing: None,
                                ..shown
                            }),
                        );
                    }
                }
            },
        );
    }

    /// Ручки клипа, которые могут вести эту. Остальных в списке нет: выбирать их незачем.
    fn suited(&self, clip: &Clip) -> impl Iterator<Item = KnobAddress> {
        let (clip, knobs) = (clip.id(), clip.leading_knobs());
        let sources = knobs
            .into_iter()
            .map(move |knob| KnobAddress { clip, knob });
        sources.filter(|source| self.selection.document().can_lead(*source, self.reader()))
    }

    /// Клипы, которым есть чем вести: сначала этот, дальше — чем дольше они на экране вместе с ним,
    /// тем выше. Сосед по склейке касается его только краем и стоит уже после них.
    fn nearest_clips(&self) -> impl Iterator<Item = &Clip> {
        // У разошедшихся клипов общее время отрицательное: чем дальше клип, тем он ниже.
        let together = |clip: &Clip| {
            let start = clip.start().max(self.clip.start());
            let end = clip.end().min(self.clip.end());
            end.ticks() - start.ticks()
        };
        let tracks = self.selection.document().tracks().iter();
        let clips = tracks.flat_map(|track| track.clips());
        let mut clips: Vec<&Clip> = clips.collect();
        clips.sort_by_key(|clip| (clip.id() != self.clip.id(), Reverse(together(clip))));
        let clips = clips.into_iter();
        clips.filter(|clip| self.suited(clip).next().is_some())
    }

    fn scale(&self, ui: &mut Ui, lead: &Lead, changed: &mut Lead, edits: &mut Edits) {
        match lead.scale {
            LeadScale::Numbers { from, to } => {
                let document = self.selection.document();
                let leader = lead.pieces().first().and_then(|piece| {
                    let clip = document.clip(piece.clip)?;
                    Some((clip, piece.knob))
                });
                let from = leader.map_or(from, |(clip, knob)| {
                    self.pair(ui, &LEADING, (clip, knob), from, edits)
                });
                let to = self.pair(ui, &LED, (self.clip, self.parameter), to, edits);
                changed.scale = LeadScale::Numbers { from, to };
                self.way(ui, lead, changed);
            }
            LeadScale::Place { share } => {
                let spec = NumberRowSpec {
                    label: "Share",
                    id_salt: "lead-share",
                    range: -200.0..=200.0,
                    typed: TypedRange::Wider(-10_000.0..=10_000.0),
                    suffix: "%",
                    decimals: 0,
                    step: 1.0,
                    scale: SliderScale::Linear,
                    home: Home::At(100.0),
                };
                if let Some(share) = self.number(ui, spec, share, edits) {
                    changed.scale = LeadScale::Place { share };
                }
                self.way(ui, lead, changed);
            }
            LeadScale::Copy => {}
        }
    }

    fn way(&self, ui: &mut Ui, lead: &Lead, changed: &mut Lead) {
        let ways = LeadWay::ALL.map(|way| (way, way.label()));
        let mut way = lead.way;
        ui.horizontal(|row| {
            label_column(row, "Own value", self.config);
            let width = row.available_width() - INDENT;
            row.allocate_ui(Vec2::new(width, ROW_HEIGHT), |place| {
                place.set_max_width(width);
                segmented(place, &ways, &mut way, self.config);
            });
        })
        .response
        .on_hover_text(
            "Instead: the leading control decides everything. On top: its movement is added to this control's own value",
        );
        if self.availability.is_enabled() {
            changed.way = way;
        }
    }

    fn delay(&self, ui: &mut Ui, delay: TimeShift, changed: &mut Lead, edits: &mut Edits) {
        let spec = NumberRowSpec {
            label: "Delay",
            id_salt: "lead-delay",
            ..NumberRowSpec::of(EarParameter::Delay.described(), Home::At(0.0))
        };
        let shown = delay.as_secs_f64() as f32;
        let Some(seconds) = self.number(ui, spec, shown, edits) else {
            return;
        };
        if let LeadSource::Knob { delay, .. } = &mut changed.source {
            *delay = shift_of(seconds);
        }
    }

    fn sound(&self, ui: &mut Ui, lead: &Lead, ear: &Ear, changed: &mut Lead, edits: &mut Edits) {
        let rows = EarRows {
            config: self.config,
            document: self.selection.known(),
            borders: self.selection.sound().borders,
            availability: self.availability,
        };
        rows.strip(ui, self.clip, ear, self.selection.playhead());
        let mut edited = rows.source(ui, ear);
        edited = edited.or(rows.pitch(ui, ear));
        if let (LeadScale::Numbers { from, to }, Some(number)) =
            (lead.scale, number_of(self.clip, self.parameter))
        {
            let whole = number.slider().most - number.slider().least;
            let spec = NumberRowSpec {
                label: "Push",
                id_salt: "lead-push",
                range: -whole..=whole,
                typed: TypedRange::Wider(-whole * 10.0..=whole * 10.0),
                suffix: number.unit().suffix(),
                decimals: number.decimals(),
                step: f64::from(number.step()),
                scale: SliderScale::Linear,
                home: Home::Absent,
            };
            if let Some(push) = self.number(ui, spec, to[1] - to[0], edits) {
                let to = [to[0], to[0] + push];
                changed.scale = LeadScale::Numbers { from, to };
            }
        }
        edited = edited.or(rows.number(ui, ear, EarParameter::Fade, &mut edits.drag));
        if details_open(ui, "lead", self.config) {
            edited = edited.or(rows.reaction(ui, ear));
            for parameter in [EarParameter::Quiet, EarParameter::Delay] {
                edited = edited.or(rows.number(ui, ear, parameter, &mut edits.drag));
            }
        }
        if let Some(ear) = edited {
            changed.source = LeadSource::Sound(ear);
        }
    }

    fn number(
        &self,
        ui: &mut Ui,
        spec: NumberRowSpec<'_>,
        value: f32,
        edits: &mut Edits,
    ) -> Option<f32> {
        let shown = PropertyValue::Single(value);
        let (config, drag) = (self.config, &mut edits.drag);
        number_row(ui, config, spec, shown, self.availability, drag).value
    }

    /// Два числа одной ручки: «от — до».
    fn pair(
        &self,
        ui: &mut Ui,
        words: &PairWords,
        (clip, knob): (&Clip, KeyframeParameter),
        values: [f32; 2],
        edits: &mut Edits,
    ) -> [f32; 2] {
        let Some(number) = number_of(clip, knob) else {
            return values;
        };
        let label = words.label;
        let mut changed = values;
        let row = ui.horizontal(|row| {
            label_column(row, label, self.config);
            for (index, value) in values.into_iter().enumerate() {
                let limits = number.limits();
                let name = format!("{label}, {}", if index == 0 { "start" } else { "end" });
                let spec = NumberSpec::new(words.salts[index], &name)
                    .suffix(number.unit().suffix())
                    .range(f64::from(limits.least)..=f64::from(limits.most))
                    .step(f64::from(number.step()))
                    .decimals(number.decimals())
                    .width(PAIR_FIELD);
                let field = NumberField::new(spec, NumberValue::Single(value.into()), self.config);
                let answer = field.show(row, self.availability);
                edits.drag.follow(&answer.response);
                if let NumberEdit::Changed(entered) = answer.edit {
                    changed[index] = entered as f32;
                }
                if index == 0 {
                    row.colored_label(self.config.theme.text_secondary, "\u{2192}");
                }
            }
        });
        let place = row.response.rect;
        let width = label_width(ui, ui.available_width(), self.config);
        let label = Rect::from_min_size(place.min, Vec2::new(width, ROW_HEIGHT));
        ui.interact(label, ui.id().with(words.salts), Sense::hover())
            .on_hover_text(words.hint);
        changed
    }
}

fn shift_of(seconds: f32) -> TimeShift {
    let length = Time::try_from_secs_f64(f64::from(seconds.abs())).unwrap_or(Time::ZERO);
    if seconds < 0.0 {
        TimeShift::between(length, Time::ZERO)
    } else {
        TimeShift::between(Time::ZERO, length)
    }
}
