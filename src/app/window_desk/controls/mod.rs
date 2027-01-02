//! Где в окне управление, которым делают действие: чтение `window.controls` и подсветка управления, на которое указала программа.
//!
//! Каждое управление само говорит, до чего доводит и о ком оно ([`crate::widgets::deed`]), но говорит в дерево доступности, а его строят, только когда кто-то слушает. Поэтому
//! на вопрос окно отвечает со следующего кадра, прослушав один, а пока никто не спрашивает и не указывает, всё это не стоит ничего.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `screen` | Управления нынешнего кадра |
//! | `panels` | В каких панелях бывает управление каждого действия и как открыть панель |
mod panels;
mod screen;

#[cfg(test)]
pub(in crate::app) use panels::TABLE as PANELS_OF_DEEDS;

use super::super::EditorApp;
use crate::{
    session::{
        project::{Finding, Reply},
        window::moved_to,
    },
    state::pointing::ControlNote,
    ui::{program_notes, variants::words::quote},
    widgets::deed,
};
use egui::{
    Context, Event, Id,
    accesskit::{Action, ActionRequest, NodeId, TreeId},
};
use kernel::reasons;
use operations::place_name;
use protocol::{
    Ask, Availability, ObjectId, Refusal, RefusalCode, Request, RequestId, ServerMessage,
    window::{FindControls, FoundControls, HiddenControls},
};
use screen::OnScreen;
use std::sync::PoisonError;

/// Вопросы программ и то, слушают ли ради них дерево доступности.
#[derive(Default)]
pub(in crate::app) struct ControlDesk {
    asked: Vec<(Finding, Reply)>,
    /// Дерево включили мы. Включённое кем-то другим — чтецом экрана — не выключают.
    is_ours: bool,
    bring: Bring,
}

/// Человек нажал Show, а управление лежит за краем прокрутки: его подвозят.
#[derive(Default, PartialEq)]
enum Bring {
    #[default]
    Nothing,
    /// Найти его и подвезти. Увидят его, когда панель откроется.
    Wanted,
    /// Нашли. Прокрутит к нему следующий кадр.
    To(Id),
}

impl ControlDesk {
    /// Дерево придёт с этого кадра, если его уже слушают, или со следующего.
    fn listen(&mut self, context: &Context) {
        if deed::is_tree_built(context) || self.is_ours {
            return;
        }
        context.enable_accesskit();
        self.is_ours = true;
        context.request_repaint();
    }

    fn stop_listening(&mut self, context: &Context) {
        if std::mem::take(&mut self.is_ours) {
            context.disable_accesskit();
        }
    }
}

impl EditorApp {
    /// Берёт вопрос, где стоит управление. Ответ даст нарисованный кадр.
    pub(in crate::app) fn look_for_control(
        &mut self,
        finding: Finding,
        answer: Reply,
        context: &Context,
    ) {
        self.controls.asked.push((finding, answer));
        self.controls.listen(context);
    }

    /// Раз в кадр, после панелей: отвечает спросившим и обводит управление, на которое указали. Нет ни тех, ни других — не делает ничего.
    pub(in crate::app) fn show_asked_controls(&mut self, context: &Context) {
        let pointed = self.state.pointing.control();
        let is_needed = pointed.is_some() || !self.controls.asked.is_empty();
        if !is_needed {
            self.controls.stop_listening(context);
            return;
        }
        self.controls.listen(context);
        if !deed::is_tree_built(context) {
            return;
        }
        for (finding, answer) in std::mem::take(&mut self.controls.asked) {
            // Срок вышел, и спросившему уже отказали.
            if answer.begin() {
                answer.give(self.find(&finding, context));
            }
        }
        if let Some(note) = pointed {
            self.outline_control(&note, context);
        }
        if self.state.pointing.control().is_none() {
            self.controls.stop_listening(context);
        }
    }

    fn find(&mut self, finding: &Finding, context: &Context) -> Result<(), Refusal> {
        self.controller.check_project(finding.project)?;
        let here = place_name(self.controller.place(), self.controller.variant());
        if here != finding.place {
            return Err(moved_to(&here));
        }
        let drawn = screen::drawn(context, &finding.wanted);
        let shown: Vec<_> = drawn.into_iter().filter(|own| own.is_visible).collect();
        let hidden = match shown.is_empty() {
            true => Some(self.why_hidden(&finding.wanted)?),
            false => None,
        };
        let found = FoundControls {
            shown: shown.into_iter().map(|own| own.told).collect(),
            hidden,
        };
        *finding.found.lock().unwrap_or_else(PoisonError::into_inner) = found;
        Ok(())
    }

    /// Почему управления не видно. О самом действии спрашивают ядро: причины у окна и у программы одни.
    fn why_hidden(&self, wanted: &FindControls) -> Result<HiddenControls, Refusal> {
        let panels = panels::of(wanted);
        let refused = self.why_not_now(wanted)?;
        let because = match (refused, panels.as_slice()) {
            (_, []) => {
                Refusal::new(RefusalCode::NotAllowedHere).because(reasons::WINDOW_NO_CONTROL)
            }
            (Some(refusal), _) => refusal,
            (None, _) => {
                Refusal::new(RefusalCode::NotReady).because(reasons::WINDOW_CONTROL_HIDDEN)
            }
        };
        Ok(HiddenControls {
            because,
            panels: panels.into_iter().map(str::to_owned).collect(),
        })
    }

    /// Отказ, который это действие получило бы сейчас. `Err` — действия с таким именем нет.
    fn why_not_now(&self, wanted: &FindControls) -> Result<Option<Refusal>, Refusal> {
        let chosen = self.state.selection().clips().iter();
        let chosen = chosen.map(|clip| ObjectId::Clip(clip.value()));
        let objects = match &wanted.object {
            Some(object) => vec![object.clone()],
            None => chosen.collect(),
        };
        let ask = Ask {
            place: place_name(self.controller.place(), self.controller.variant()),
            operations: vec![wanted.operation.clone()],
            objects,
            at: Some(crate::session::window::moment(self.state.player.playhead())),
        };
        let (session, link) = self.controller.line_for_reading();
        let answered = session.handle(link, RequestId(0), Request::Availability(ask));
        let ServerMessage::Availability { list, .. } = answered else {
            return Err(Refusal::new(RefusalCode::Failed));
        };
        match list.get(&wanted.operation) {
            Some(Availability::Refused(refusal))
                if refusal.code == RefusalCode::UnknownOperation =>
            {
                Err(refusal.clone().because(reasons::ACTION_UNKNOWN))
            }
            Some(Availability::Refused(refusal)) => Ok(Some(refusal.clone())),
            _ => Ok(None),
        }
    }

    /// Можно ли на такое указать. Нельзя сделать сейчас — нечего и показывать: причина та же.
    pub(super) fn check_control(&self, wanted: &FindControls) -> Result<(), Refusal> {
        let refused = self.why_not_now(wanted)?;
        if panels::of(wanted).is_empty() {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            return Err(refusal.because(reasons::WINDOW_NO_CONTROL));
        }
        refused.map_or(Ok(()), Err)
    }

    /// Как назвать управление, пока его не видно: «a control in Inspector › Video».
    pub(super) fn title_of_control(wanted: &FindControls) -> String {
        let panel = panels::of(wanted).first().map(|panel| panels::words(panel));
        format!("a control in {}", panel.unwrap_or_default())
    }

    /// Открывает панель управления, на которое указали. Подсветка остаётся: ради неё и открывали.
    pub(super) fn open_control(&mut self, wanted: &FindControls, context: &Context) {
        if let Some(panel) = panels::of(wanted).first() {
            self.open_panel(panel, context);
        }
        self.controls.bring = Bring::Wanted;
        context.request_repaint();
    }

    fn outline_control(&mut self, note: &ControlNote, context: &Context) {
        let drawn = screen::drawn(context, &note.wanted);
        if let Some(seen) = drawn.iter().find(|own| own.is_visible) {
            self.controls.bring = Bring::Nothing;
            self.name_control(note, seen);
            let name = note.by.as_str();
            program_notes::outline(context, seen.place, name, &self.config);
        } else if let Some(beyond) = drawn.first()
            && self.controls.bring == Bring::Wanted
        {
            self.controls.bring = Bring::To(beyond.id);
            context.request_repaint();
        }
    }

    /// Прокручивает к управлению то, внутри чего оно лежит: так же его подвёл бы чтец экрана.
    pub(in crate::app) fn bring_control(&mut self, context: &Context) {
        let Bring::To(id) = self.controls.bring else {
            return;
        };
        self.controls.bring = Bring::Nothing;
        let scroll = ActionRequest {
            action: Action::ScrollIntoView,
            target_node: NodeId(id.value()),
            target_tree: TreeId::ROOT,
            data: None,
        };
        context.input_mut(|input| input.events.push(Event::AccessKitActionRequest(scroll)));
        context.request_repaint();
    }

    /// Увиденное зовут так, как оно подписано.
    fn name_control(&mut self, note: &ControlNote, seen: &OnScreen) {
        let Some(label) = seen.told.label.as_ref().filter(|own| !own.is_empty()) else {
            return;
        };
        let panel = seen.told.panel.as_deref().map(panels::words);
        let place = panel.map_or_else(String::new, |panel| format!(" in {panel}"));
        let title = format!("{}{place}", quote(label));
        self.state.pointing.rename(note.number, title);
    }
}
