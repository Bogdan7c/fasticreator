//! Ручки открытого движения. Сначала то, что крутят все, остальное — под «Details».
use super::{Index, MotionRows};
use crate::curve_shelf::CurveShelf;
use crate::{
    model::{
        ear::{Ear, PitchBorders, PitchRange},
        keyframe::{Easing, EasingPreset, Spring},
        motion::{
            CopiesMove, Crowd, Cycle, Edges, Leaves, Motion, MotionKind, MotionParameter,
            MoveOrder, MovePreset, Movement, Subject, TextUnit, TravelPreset,
        },
    },
    ui::inspector::{
        creative::{show_effect_menu, show_notes},
        effect_presets::PresetMenu,
        knob_owner::KnobOwner,
        knobs::{self, KnobPanel},
        rows::{
            Home, NumberRowSpec, combo_row, details_open, explain, label_column, number_row,
            segmented_row,
        },
        sections::SWITCH_INSET,
        selection_view::PropertyValue,
    },
    widgets::{
        chrome::toggle_switch_with, control::Selection, curve_editor::curve_editor,
        menu::menu_marked_row,
    },
};
use egui::{Pos2, Ui};

const POSE: [MotionParameter; 6] = [
    MotionParameter::FromX,
    MotionParameter::FromY,
    MotionParameter::FromScale,
    MotionParameter::FromAngle,
    MotionParameter::FromBlur,
    MotionParameter::FromOpacity,
];
/// Свои ручки у фигур и графики: какая часть линии нарисована и когда проступает заливка.
const DRAWING: [MotionParameter; 3] = [
    MotionParameter::FromDrawn,
    MotionParameter::FillFrom,
    MotionParameter::Pen,
];
const TRAVEL: [MotionParameter; 4] = [
    MotionParameter::SpeedX,
    MotionParameter::SpeedY,
    MotionParameter::Zoom,
    MotionParameter::Turn,
];

pub(super) fn show(
    ui: &mut Ui,
    rows: &mut MotionRows<'_, '_>,
    subject: Subject,
    index: Index,
    motion: &Motion,
) {
    let mut panel = Panel {
        subject,
        index,
        kind: motion.kind(),
        usual: usual(motion.kind(), subject, rows.panel.sound.borders),
        rows,
    };
    match motion.kind() {
        MotionKind::Move { movement, .. } => panel.movement(ui, movement),
        MotionKind::Join { .. } => panel.join(ui, motion),
        MotionKind::Cycle(cycle) => panel.cycle(ui, cycle),
        MotionKind::Travel(travel) => {
            for parameter in TRAVEL {
                panel.number(ui, parameter);
            }
            if subject.is_picture() {
                panel.edges(ui, travel.edges);
            }
        }
    }
}

/// Каким это движение было, пока его не трогали: туда возвращает сброс строки.
fn usual(kind: &MotionKind, subject: Subject, pitch: PitchBorders) -> Option<MotionKind> {
    Some(match kind {
        MotionKind::Move { edge, movement } => MotionKind::Move {
            edge: *edge,
            movement: MovePreset::nearest(movement, subject)?.movement(subject),
        },
        MotionKind::Cycle(cycle) => {
            let fresh = Cycle::new(cycle.kind, subject);
            MotionKind::Cycle(match &cycle.ear {
                Some(ear) => fresh.heard_by(Ear::new(ear.from, pitch.of(PitchRange::Bass))),
                None => fresh,
            })
        }
        MotionKind::Travel(travel) => {
            MotionKind::Travel(TravelPreset::nearest(travel).travel(subject))
        }
        MotionKind::Join { .. } => return None,
    })
}

pub(super) struct Panel<'a, 'b, 'c, 'project> {
    pub(super) rows: &'a mut MotionRows<'b, 'project>,
    pub(super) subject: Subject,
    pub(super) index: Index,
    pub(super) kind: &'c MotionKind,
    pub(super) usual: Option<MotionKind>,
}

impl Panel<'_, '_, '_, '_> {
    fn movement(&mut self, ui: &mut Ui, movement: &Movement) {
        self.number(ui, MotionParameter::Length);
        self.number(ui, MotionParameter::Bounce);
        if self.subject == Subject::Letters {
            self.unit(ui, movement.unit);
        } else if !movement.draws() {
            self.copies_move(ui);
        }
        if self.goes_by_copies() {
            self.order_of_copies(ui, movement.order);
            self.number(ui, MotionParameter::Overlap);
        }
        if movement.draws() {
            self.drawing(ui, movement);
        }
        if !details_open(ui, "animate", self.rows.config) {
            return;
        }
        let is_drawn_in_turn = movement.draws() && movement.unit == TextUnit::Part;
        let is_spelled = self.subject == Subject::Letters
            && !matches!(movement.unit, TextUnit::Whole | TextUnit::Copy);
        if is_spelled || is_drawn_in_turn {
            let orders = MoveOrder::OF_PARTS.map(|order| (order, order.label()));
            if let Some(order) = self.choice(ui, "Order", &orders, Some(movement.order)) {
                self.change_movement(|movement| movement.order = order);
            }
            self.number(ui, MotionParameter::Overlap);
        }
        if self.subject != Subject::Layer {
            // Группе размывать нечего: картинки у неё нет. А картинка копий одна на всех, и размыть её можно
            // только у всех сразу.
            let blurs = self.subject != Subject::Group && !self.goes_by_copies();
            let is_shown =
                |parameter: &MotionParameter| blurs || *parameter != MotionParameter::FromBlur;
            for parameter in POSE.into_iter().filter(is_shown).collect::<Vec<_>>() {
                self.number(ui, parameter);
            }
            if matches!(self.subject, Subject::Drawing | Subject::Graphic) {
                for parameter in DRAWING {
                    self.number(ui, parameter);
                }
            }
        }
        let presets = EasingPreset::ALL.map(|preset| (preset.easing(), preset.label()));
        let mut shapes = presets.to_vec();
        // Пружина с другим отскоком — всё та же пружина.
        let spring = match movement.easing {
            Easing::Spring(_) => movement.easing,
            Easing::Hold | Easing::Curve(_) => Easing::Spring(Spring::USUAL),
        };
        shapes.push((spring, "Spring"));
        let shelf = self.rows.selection.curves();
        let saved = shelf.map_or(&[][..], CurveShelf::saved).iter();
        shapes.extend(saved.map(|curve| (curve.easing, curve.name.as_str())));
        if let Some(easing) = self.choice(ui, "Easing", &shapes, Some(movement.easing)) {
            self.change_movement(|movement| movement.easing = easing);
        }
        let width = ui.available_width();
        let edit = curve_editor(ui, movement.easing, width, self.rows.config);
        for handle in &edit.handles {
            self.rows.edits.drag.follow(handle);
        }
        let is_enabled = self.rows.availability.is_enabled();
        if let Some(easing) = edit.changed.filter(|_| is_enabled) {
            self.change_movement(|movement| movement.easing = easing);
        }
    }

    /// Как рисуются линии: все детали разом или по очереди и что остаётся потом.
    fn drawing(&mut self, ui: &mut Ui, movement: &Movement) {
        if self.subject == Subject::Graphic {
            let turns = [(TextUnit::Whole, "Together"), (TextUnit::Part, "In turn")];
            if let Some(unit) = self.switch(ui, "Parts", &turns, movement.unit) {
                self.change_movement(|movement| movement.unit = unit);
            }
        }
        let leaves = Leaves::ALL.map(|leaves| (leaves, leaves.label()));
        if let Some(leaves) = self.switch(ui, "Then", &leaves, movement.draw.leaves) {
            self.change_movement(|movement| movement.draw.leaves = leaves);
        }
    }

    /// Выбор из двух-трёх слов, которые видны сразу. `None` — выбор прежний.
    fn switch<T: Copy + PartialEq>(
        &self,
        ui: &mut Ui,
        label: &'static str,
        choices: &[(T, &'static str)],
        current: T,
    ) -> Option<T> {
        let (config, availability) = (self.rows.config, self.rows.availability);
        let wanted = segmented_row(ui, config, label, choices, current, availability);
        (wanted != current).then_some(wanted)
    }

    fn cycle(&mut self, ui: &mut Ui, cycle: &Cycle) {
        if let Some(ear) = &cycle.ear {
            self.sound(ui, cycle, ear);
            return;
        }
        self.number(ui, MotionParameter::Strength);
        self.number(ui, MotionParameter::Period);
        self.parts_of_cycle(ui, cycle);
        if self.subject != Subject::Letters && !self.goes_by_copies() && self.kind.may_bare_edges()
        {
            self.edges(ui, cycle.edges);
        }
    }

    /// Чем клип повторяет движение: буквами, копиями или весь разом.
    pub(super) fn parts_of_cycle(&mut self, ui: &mut Ui, cycle: &Cycle) {
        if self.subject == Subject::Letters {
            self.unit(ui, cycle.unit);
        } else {
            self.copies_move(ui);
        }
        if self.goes_by_copies() {
            self.order_of_copies(ui, cycle.order);
            self.number(ui, MotionParameter::Crossing);
        }
    }

    /// Все выделенные клипы повторены: движению есть по чему идти.
    fn has_copies(&self) -> bool {
        let mut clips = self.rows.selection.clips();
        clips.all(|clip| clip.crowd() == Crowd::Copied)
    }

    pub(super) fn goes_by_copies(&self) -> bool {
        self.has_copies() && self.kind.goes_by_copies()
    }

    /// Копии движутся все вместе или одна за другой.
    fn copies_move(&mut self, ui: &mut Ui) {
        if !self.has_copies() {
            return;
        }
        let current = if self.kind.goes_by_copies() {
            CopiesMove::InTurn
        } else {
            CopiesMove::Together
        };
        let choices = [
            (CopiesMove::Together, "Together"),
            (CopiesMove::InTurn, "In turn"),
        ];
        if let Some(turns) = self.switch(ui, "Copies", &choices, current) {
            self.rows
                .change(self.index, |kind| kind.go_by_copies(turns));
        }
    }

    fn order_of_copies(&mut self, ui: &mut Ui, order: MoveOrder) {
        let orders = MoveOrder::OF_COPIES.map(|order| (order, order.label()));
        let Some(wanted) = self.choice(ui, "Order", &orders, Some(order)) else {
            return;
        };
        self.rows.change(self.index, |kind| match kind {
            MotionKind::Move { movement, .. } => movement.order = wanted,
            MotionKind::Cycle(cycle) => cycle.order = wanted,
            MotionKind::Join { .. } | MotionKind::Travel(_) => {}
        });
    }

    /// Переход из каталога: те же ручки, что у перехода на склейке.
    fn join(&mut self, ui: &mut Ui, motion: &Motion) {
        self.number(ui, MotionParameter::Length);
        let MotionKind::Join { effect, .. } = self.kind else {
            return;
        };
        let Some(clip) = self.rows.selection.single_clip() else {
            return;
        };
        let owner = KnobOwner::Edge {
            clip: clip.id(),
            motion,
            effect,
        };
        let (config, availability) = (self.rows.config, self.rows.availability);
        let tools = self.rows.panel.tools;
        ui.horizontal(|row| {
            label_column(row, "Presets", config);
            let presets = PresetMenu {
                config,
                owner,
                presets: tools.presets,
                availability,
            };
            show_effect_menu(row, &presets, tools.library, self.rows.edits);
        });
        show_notes(ui, config, tools, owner, availability, self.rows.edits);
        let panel = KnobPanel {
            config,
            owner,
            availability,
            frame_aspect: tools.masks.frame.aspect_ratio(),
        };
        knobs::show(ui, &panel, self.rows.edits);
    }

    pub(super) fn number(&mut self, ui: &mut Ui, parameter: MotionParameter) {
        let Some(value) = parameter.read(self.kind) else {
            return;
        };
        let home = self.usual.as_ref().and_then(|kind| parameter.read(kind));
        let described = parameter.described();
        let spec = NumberRowSpec::of(described, home.map_or(Home::Absent, Home::At));
        let shown = PropertyValue::Single(value);
        let top = ui.cursor().min;
        let (config, availability) = (self.rows.config, self.rows.availability);
        let drag = &mut self.rows.edits.drag;
        let row = number_row(ui, config, spec, shown, availability, drag);
        explain(
            ui,
            described.knob(),
            Pos2::new(top.x, row.key_slot.center().y),
            config,
        );
        if let Some(value) = row.value {
            self.rows
                .change(self.index, |kind| parameter.write(kind, value));
        }
    }

    pub(super) fn unit(&mut self, ui: &mut Ui, unit: TextUnit) {
        let own = if self.has_copies() {
            &[TextUnit::Copy][..]
        } else {
            &[]
        };
        let units = TextUnit::ALL.iter().chain(own);
        let units: Vec<_> = units.map(|unit| (*unit, unit.label())).collect();
        if let Some(unit) = self.choice(ui, "Animate by", &units, Some(unit)) {
            self.rows.change(self.index, |kind| match kind {
                kind if unit == TextUnit::Copy => kind.go_by_copies(CopiesMove::InTurn),
                MotionKind::Move { movement, .. } => movement.unit = unit,
                MotionKind::Cycle(cycle) => cycle.unit = unit,
                MotionKind::Join { .. } | MotionKind::Travel(_) => {}
            });
        }
    }

    /// Закрывать ли край кадра, который показался бы из-под сдвинутой картинки.
    pub(super) fn edges(&mut self, ui: &mut Ui, edges: Edges) {
        let is_on = edges == Edges::Covered;
        let (config, availability) = (self.rows.config, self.rows.availability);
        let clicked = ui.horizontal(|row| {
            label_column(row, "Hide edges", config);
            row.add_space(SWITCH_INSET);
            let state = Selection::of(is_on);
            toggle_switch_with(row, state, "Hide edges", availability, config)
                .on_hover_text("Enlarges the picture just enough to keep the frame filled while it moves and turns")
                .clicked()
        });
        if clicked.inner {
            let edges = if is_on { Edges::Bare } else { Edges::Covered };
            self.rows.change(self.index, |kind| match kind {
                MotionKind::Cycle(cycle) => cycle.edges = edges,
                MotionKind::Travel(travel) => travel.edges = edges,
                MotionKind::Move { .. } | MotionKind::Join { .. } => {}
            });
        }
    }

    fn change_movement(&mut self, change: impl Fn(&mut Movement)) {
        self.rows.change(self.index, |kind| {
            if let MotionKind::Move { movement, .. } = kind {
                change(movement);
            }
        });
    }

    /// Список значений; `None` — действующее значение своё, в списке его нет.
    pub(super) fn choice<T: Copy + PartialEq>(
        &self,
        ui: &mut Ui,
        label: &'static str,
        choices: &[(T, &str)],
        current: Option<T>,
    ) -> Option<T> {
        let config = self.rows.config;
        let shown = choices.iter().find(|(value, _)| Some(*value) == current);
        let shown = shown.map_or("Custom", |(_, label)| label);
        let mut chosen = None;
        combo_row(ui, config, label, shown, self.rows.availability, |menu| {
            for (value, label) in choices {
                let marked = Some(*value) == current;
                if menu_marked_row(menu, label, marked, config).clicked() && !marked {
                    chosen = Some(*value);
                }
            }
        });
        chosen
    }
}
