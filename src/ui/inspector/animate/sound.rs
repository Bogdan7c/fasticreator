//! Ручки движения под звук: что слушать и как двигаться.
use super::knobs::Panel;
use crate::{
    model::{
        ear::{Ear, EarParameter},
        motion::{Cycle, CycleKind, MotionKind, MotionParameter, Subject, TextUnit},
    },
    ui::inspector::{ear_rows::EarRows, rows::details_open},
};
use egui::Ui;

impl<'a> Panel<'_, 'a, '_, '_> {
    pub(super) fn sound(&mut self, ui: &mut Ui, cycle: &Cycle, ear: &Ear) {
        let rows: EarRows<'a> = EarRows {
            config: self.rows.config,
            document: self.rows.selection.document(),
            borders: self.rows.panel.sound.borders,
            availability: self.rows.availability,
        };
        if let Some(clip) = self.rows.selection.single_clip() {
            rows.strip(ui, clip, ear, self.rows.selection.playhead());
        }
        let source = rows.source(ui, ear);
        let pitch = rows.pitch(ui, ear);
        self.put_ear(source.or(pitch));
        self.movement_of_beat(ui, cycle);
        self.number(ui, MotionParameter::Strength);
        self.ear_number(ui, &rows, ear, EarParameter::Fade);
        self.parts_of_cycle(ui, cycle);
        if !details_open(ui, "animate", self.rows.config) {
            return;
        }
        let reaction = rows.reaction(ui, ear);
        self.put_ear(reaction);
        for parameter in [
            EarParameter::Quiet,
            EarParameter::Low,
            EarParameter::High,
            EarParameter::Delay,
        ] {
            self.ear_number(ui, &rows, ear, parameter);
        }
        let is_spelled = !matches!(cycle.unit, TextUnit::Whole | TextUnit::Copy);
        if self.subject == Subject::Letters && is_spelled {
            self.ear_number(ui, &rows, ear, EarParameter::Spread);
        }
        if cycle.kind == CycleKind::Shake {
            self.number(ui, MotionParameter::Period);
        }
        if self.subject.is_picture() && !self.goes_by_copies() && self.kind.may_bare_edges() {
            self.edges(ui, cycle.edges);
        }
    }

    /// Что клип делает на удар. У слоя эффектов выбора нет: меняется только его сила.
    fn movement_of_beat(&mut self, ui: &mut Ui, cycle: &Cycle) {
        let suits = |kind: &CycleKind| {
            MotionKind::Cycle(Cycle::new(*kind, self.subject)).suits(self.subject)
        };
        let kinds = CycleKind::ALL.into_iter().filter(suits);
        let kinds: Vec<_> = kinds.map(|kind| (kind, kind.label())).collect();
        if kinds.len() < 2 {
            return;
        }
        if let Some(kind) = self.choice(ui, "Movement", &kinds, Some(cycle.kind)) {
            self.rows.change(self.index, |known| {
                if let MotionKind::Cycle(cycle) = known {
                    cycle.kind = kind;
                }
            });
        }
    }

    fn ear_number(&mut self, ui: &mut Ui, rows: &EarRows<'_>, ear: &Ear, parameter: EarParameter) {
        let changed = rows.number(ui, ear, parameter, &mut self.rows.edits.drag);
        self.put_ear(changed);
    }

    fn put_ear(&mut self, changed: Option<Ear>) {
        let Some(changed) = changed else {
            return;
        };
        self.rows.change(self.index, |kind| {
            if let MotionKind::Cycle(Cycle { ear: Some(ear), .. }) = kind {
                *ear = changed.clone();
            }
        });
    }
}
