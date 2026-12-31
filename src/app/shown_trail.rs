//! Путь картинки глазами окна: какой монтаж отдали проигрывателю, какой кадр он вернул и какой ушёл на экран.
use crate::{
    editor::DocumentRevision,
    engine::{playback::DeviceFrame, to_project_time},
    model::ids::ClipId,
    session::screen::{DrawnFrame, Shows},
};
use protocol::Revision;
use std::{collections::VecDeque, time::Instant};
use trace::PlanId;

/// Столько последних монтажей помнят: кадр прежнего ещё в пути, когда отдан следующий. Не настройка: под рукой монтаж меняется каждый
/// кадр окна, а кадр опаздывает на несколько.
const REMEMBERED: usize = 16;

/// Монтаж, который отдали проигрывателю.
struct Sent {
    plan: PlanId,
    ordered_for: (Revision, Shows),
}

#[derive(Default)]
pub(super) struct ShownTrail {
    sent: VecDeque<Sent>,
    /// Последний кадр проигрывателя и план, по которому он нарисован.
    drawn: Option<(DrawnFrame, Option<PlanId>)>,
    /// Кадр, который панель рисует сейчас.
    presented: Option<(DrawnFrame, Option<PlanId>)>,
    /// Он же, когда окно с ним приняла система показа.
    on_screen: Option<(DrawnFrame, Option<PlanId>, Instant)>,
}

impl ShownTrail {
    pub fn send(&mut self, plan: PlanId, revision: DocumentRevision, shows: Shows) {
        if self.sent.len() == REMEMBERED {
            self.sent.pop_front();
        }
        self.sent.push_back(Sent {
            plan,
            ordered_for: (Revision(revision.value()), shows),
        });
    }

    pub fn arrive(&mut self, frame: &DeviceFrame) {
        let plan = frame.trace.plan;
        let sent = self.sent.iter().find(|own| Some(own.plan) == plan);
        let mut failed: Vec<_> = frame
            .issues
            .iter()
            .map(|issue| ClipId::from_value(issue.clip))
            .collect();
        failed.dedup();
        let drawn = DrawnFrame {
            frame: frame.trace.frame,
            ordered_for: sent.map(|own| own.ordered_for),
            at: to_project_time(frame.at),
            size: frame.picture.size(),
            is_rough: frame.is_rough,
            lacking: frame.lacking.clone(),
            failed,
        };
        self.drawn = Some((drawn, plan));
    }

    /// Панель взяла последний кадр.
    pub fn present(&mut self) {
        self.presented.clone_from(&self.drawn);
    }

    /// Показывать нечего: монтаж пуст.
    pub fn clear(&mut self) {
        self.presented = None;
    }

    /// Система показа приняла окно. `true` — в нём не тот кадр, что был на экране.
    pub fn reach_screen(&mut self, now: Instant) -> bool {
        let known = self
            .on_screen
            .as_ref()
            .map(|(frame, plan, _)| (frame, plan));
        let shown = self.presented.as_ref().map(|(frame, plan)| (frame, plan));
        if known == shown {
            return false;
        }
        let shown = self.presented.clone();
        self.on_screen = shown.map(|(frame, plan)| (frame, plan, now));
        true
    }

    /// Открыли другой проект.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    pub fn drawn(&self) -> Option<DrawnFrame> {
        self.drawn.as_ref().map(|(frame, _)| frame.clone())
    }

    pub fn on_screen(&self) -> Option<(DrawnFrame, Instant)> {
        let on_screen = self.on_screen.as_ref();
        on_screen.map(|(frame, _, since)| (frame.clone(), *since))
    }

    /// На экране последний кадр проигрывателя, и нарисован он по последнему монтажу.
    pub fn is_latest_on_screen(&self) -> bool {
        let Some((frame, plan, _)) = &self.on_screen else {
            return false;
        };
        let is_last_drawn = self.drawn.as_ref().is_some_and(|(own, _)| own == frame);
        is_last_drawn && self.sent.back().is_some_and(|own| Some(own.plan) == *plan)
    }
}
