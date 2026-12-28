//! Запись движения рукой: ведёт дубль от первого движения до отпускания мыши.
//!
//! Пока рука держит клип или ползунок, документ меняется обычным живым предпросмотром, а стол
//! записывает то, что видно на каждом кадре. Когда руку отпустили, предпросмотр отменяется, и в
//! историю одной записью ложатся готовые ключи.
use super::EditorApp;
use crate::{
    editor::{EditorAction, EditorCommand, GestureOutcome},
    model::{
        keyframe::KeyframeParameter,
        mask::MaskVector,
        project::{Clip, KnobTake},
        time::Time,
    },
    state::{
        canvas::CanvasMode,
        player::TransportAction,
        recording::{RecordRequest, TakeView},
    },
};
use property::KnobValue;

/// Рука на взведённом клипе: ещё только держит или уже ведёт.
#[derive(Debug, Default)]
pub(super) enum Hand {
    #[default]
    Away,
    /// Взялись, но ещё ничего не сдвинули. Здесь клип, каким он был до руки.
    Holding(Clip),
    Leading(Take),
}

impl Hand {
    /// Забирает дубль, если он идёт. Рука после этого свободна.
    fn let_go(&mut self) -> Option<Take> {
        match std::mem::take(self) {
            Self::Leading(take) => Some(take),
            Self::Away | Self::Holding(_) => None,
        }
    }
}

/// Дубль, который снимают прямо сейчас.
#[derive(Debug)]
pub(super) struct Take {
    /// Клип, каким он был до руки: по нему видно, какие ручки она ведёт.
    before: Clip,
    /// Где стоял курсор: туда он вернётся.
    began: Time,
    /// Показ уже идёт. Включённый только что, он начнётся лишь со следующего кадра.
    is_rolling: bool,
    knobs: Vec<KnobTake>,
}

impl Take {
    /// Записывает значение ручки. Второй взгляд на тот же кадр заменяет первый.
    fn note(knob: &mut KnobTake, local: Time, value: KnobValue) {
        match knob.samples.last_mut() {
            Some((at, known)) if *at >= local => *known = value,
            _ => knob.samples.push((local, value)),
        }
    }

    fn view(&self, now: Time) -> TakeView {
        let position = |knob: &&KnobTake| knob.parameter == KeyframeParameter::Position;
        let places = self.knobs.iter().find(position);
        let places = places.into_iter().flat_map(|knob| &knob.samples);
        TakeView {
            length: Time::from_ticks((now.ticks() - self.began.ticks()).max(0)),
            trail: places
                .filter_map(|(_, value)| match value.vector()? {
                    &[x, y] => Some(MaskVector::new(x, y)),
                    _ => None,
                })
                .collect(),
        }
    }
}

impl EditorApp {
    pub(super) fn follow_record_request(&mut self, request: RecordRequest) {
        match request {
            RecordRequest::Arm(clip) => self.state.recording.arm(clip),
            RecordRequest::Disarm => self.state.recording.disarm(),
            RecordRequest::Settings(settings) => {
                self.change_section(settings, |own| &mut own.recording);
            }
        }
    }

    /// Жест начался: запоминает взведённый клип таким, каким его взяли.
    pub(super) fn feel_hand(&mut self) {
        let armed = self.state.recording.armed();
        let clip = armed.and_then(|clip| self.controller.document().clip(clip));
        self.hand = clip.cloned().map_or(Hand::Away, Hand::Holding);
    }

    /// Смотрит на руку раз за кадр, когда правки панелей уже в документе.
    pub(super) fn follow_recording(&mut self, context: &egui::Context) {
        self.state.recording.settings = self.workspace.settings().recording;
        if !matches!(self.hand, Hand::Leading(_)) {
            let armed = self.state.recording.armed();
            // Выбрали другой клип: запись, о которой забыли, не должна сработать на нём.
            if armed.is_some_and(|clip| !self.state.is_clip_selected(clip)) {
                self.state.recording.disarm();
                return;
            }
            if !self.start_take() {
                return;
            }
        }
        let is_over = !self.observe_take();
        if is_over {
            // Клип кончился, а рука ещё держит: дубль готов, дальше вести нечего.
            context.stop_dragging();
            self.state.canvas.finish_pointer_gesture();
            self.state.zones.release();
            self.state.particles.release();
            self.state.pin_tool.release();
            self.finish_take();
        }
        context.request_repaint();
    }

    /// Начинает дубль с первого движения. `false` — рука ещё ничего не сдвинула.
    fn start_take(&mut self) -> bool {
        let is_held = self.state.recording.holds_knob()
            || self.state.zones.grip().is_some()
            || self.state.particles.grip().is_some()
            || self.state.pin_tool.grip().is_some()
            || (self.state.canvas.gesture().is_some()
                && self.state.canvas.mode() == CanvasMode::Transform);
        let Hand::Holding(before) = &self.hand else {
            return false;
        };
        if !is_held || !self.controller.gesture_active() {
            return false;
        }
        let at = self.state.player.playhead();
        let Some(live) = self.controller.document().clip(before.id()) else {
            return false;
        };
        // Клип подвинули или ускорили: ручки поехали вместе с ним, но рука вела не их.
        let same_time = before.timeline() == live.timeline();
        if !same_time || !live.timeline().contains(at) || moved_knobs(before, live, at).is_empty() {
            return false;
        }
        self.hand = Hand::Leading(Take {
            before: before.clone(),
            began: at,
            is_rolling: false,
            knobs: Vec::new(),
        });
        if !self.state.player.is_playing() {
            self.route_playback_transport(TransportAction::TogglePlayback);
        }
        true
    }

    /// Записывает этот кадр. `false` — вести больше нечего: клип кончился или показ остановили.
    fn observe_take(&mut self) -> bool {
        let at = self.state.player.playhead();
        let Some(mut take) = self.hand.let_go() else {
            return false;
        };
        let live = self.controller.document().clip(take.before.id()).cloned();
        let live = live.filter(|clip| clip.timeline().contains(at));
        let is_playing = self.state.player.is_playing();
        let goes_on = live.is_some() && (is_playing || !take.is_rolling);
        take.is_rolling |= is_playing;
        if let Some(live) = live {
            let mut released = Vec::new();
            for parameter in moved_knobs(&take.before, &live, at) {
                if take.knobs.iter().any(|knob| knob.parameter == parameter) {
                    continue;
                }
                take.knobs.push(KnobTake {
                    parameter,
                    samples: Vec::new(),
                });
                released.extend(released_from_keys(&live, parameter, at));
            }
            for knob in &mut take.knobs {
                if let Some(value) = live.parameter_at(knob.parameter, at) {
                    Take::note(knob, live.local_time(at), value);
                }
            }
            // Старые ключи не должны спорить с рукой: на время дубля ручка стоит там, где рука.
            let released = released.into_iter().map(EditorAction::Command).collect();
            self.apply_actions(released);
        }
        self.state.recording.show_take(Some(take.view(at)));
        self.hand = Hand::Leading(take);
        goes_on
    }

    /// Заканчивает дубль: ключи ложатся одной записью истории. `false` — дубля не было.
    pub(super) fn finish_take(&mut self) -> bool {
        let Some(take) = self.hand.let_go() else {
            return false;
        };
        self.leave_take(&take);
        let settings = self.workspace.settings().recording;
        if !settings.stays_armed {
            self.state.recording.disarm();
        }
        self.apply_actions(vec![EditorAction::Command(
            EditorCommand::RecordClipKnobs {
                clip: take.before.id(),
                takes: take.knobs,
                care: settings.care(),
            },
        )]);
        true
    }

    /// Бросает дубль: документ остаётся таким, каким был. `false` — дубля не было.
    pub(super) fn drop_take(&mut self) -> bool {
        let Some(take) = self.hand.let_go() else {
            return false;
        };
        self.leave_take(&take);
        true
    }

    /// Останавливает показ и снимает живой предпросмотр.
    fn leave_take(&mut self, take: &Take) {
        self.state.recording.show_take(None);
        self.state.recording.release_knob();
        match self.controller.cancel_gesture() {
            Ok(GestureOutcome::Cancelled) => self.resync_selection(),
            Ok(_) => {}
            Err(refusal) => self.lose_hand(&refusal),
        }
        if self.state.player.is_playing() {
            self.route_playback_transport(TransportAction::TogglePlayback);
        }
        if self.workspace.settings().recording.returns_to_start {
            self.route_playback_transport(TransportAction::Seek(take.began));
        }
    }
}

/// Ручки, которые рука увела от прежнего значения.
fn moved_knobs(before: &Clip, live: &Clip, at: Time) -> Vec<KeyframeParameter> {
    let knobs = live.recordable_knobs().into_iter();
    knobs
        .filter(|knob| before.parameter_at(*knob, at) != live.parameter_at(*knob, at))
        .collect()
}

/// Снимает с ручки ключи, оставляя то, что видно сейчас.
fn released_from_keys(
    live: &Clip,
    parameter: KeyframeParameter,
    at: Time,
) -> Option<EditorCommand> {
    live.keyframe_track(parameter)?;
    let shown = live.parameter_at(parameter, at)?;
    Some(EditorCommand::StopClipAnimation {
        clip: live.id(),
        parameter,
        value: live.own_for_shown(parameter, shown, at)?,
    })
}
