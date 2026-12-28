//! Что в окне сейчас. Сравнивают это каждый кадр, поэтому слов языка здесь ещё нет: их пишут, только когда что-то изменилось.
use super::super::EditorApp;
use crate::{
    model::{
        difference::DocumentObject,
        ids::{ClipId, MarkerId, TableId, TransitionId},
        project::Place,
        time::{Time, TimeRange},
    },
    session::window::{in_passing, moment},
    spoken::TranscriptLine,
    state::{
        effect_choice::ChosenEffect, key_desk::KeyframeSelection, speech_selection::WordSpan,
        timeline::TimelineTool,
    },
};
use egui::Context;
use operations::{
    object_name, place_name,
    wire::{Wire, keys::KnobRef},
};
use protocol::{
    ObjectId, VariantId,
    window::{
        ChosenKey, ChosenObjects, ChosenWords, ClipTool, ExportForm, FrameTool, OpenObjects,
        PlayerSound, PlayerState, TimeSpan, WindowBusy, WindowPart, WindowState, WindowTools,
    },
};
use std::sync::Arc;

/// Первый снимок новый целиком.
pub(super) const EVERY_PART: [WindowPart; 8] = [
    WindowPart::Place,
    WindowPart::Player,
    WindowPart::Range,
    WindowPart::Chosen,
    WindowPart::Open,
    WindowPart::Tools,
    WindowPart::Export,
    WindowPart::Busy,
];

#[derive(Debug, Clone, PartialEq)]
struct PlayerSight {
    is_playing: bool,
    /// Показ идёт, но ждёт кадра или звука: плейхед при этом стоит.
    is_waiting: bool,
    rate: f64,
    until: Option<Time>,
    sound: PlayerSound,
    is_without_gaps: bool,
    /// Где плейхед, пока он стоит. На ходу он меняется сам, и переменой это не считают.
    stands_at: Option<Time>,
}

/// Выделенные слова и текст, в котором их нашли.
#[derive(Debug, Clone)]
struct WordsSight {
    span: WordSpan,
    lines: Arc<[TranscriptLine]>,
}

impl PartialEq for WordsSight {
    fn eq(&self, other: &Self) -> bool {
        self.span == other.span && Arc::ptr_eq(&self.lines, &other.lines)
    }
}

/// Выбранное. Лежит за указателем: клипов бывают тысячи, а меняется выбор редко.
#[derive(Debug, PartialEq)]
struct ChosenSight {
    clips: Vec<ClipId>,
    transition: Option<TransitionId>,
    marker: Option<MarkerId>,
    keys: Vec<KeyframeSelection>,
    words: Option<WordsSight>,
}

/// Чьи ручки открыты.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct OpenSight {
    effect: Option<DocumentObject>,
    mask: Option<DocumentObject>,
    pin: Option<DocumentObject>,
    zone: Option<DocumentObject>,
    force: Option<DocumentObject>,
    tracked_object: Option<DocumentObject>,
    table: Option<TableId>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Sight {
    variant: VariantId,
    place: Place,
    player: PlayerSight,
    range: Option<TimeRange>,
    chosen: Arc<ChosenSight>,
    open: OpenSight,
    tools: WindowTools,
    export: Option<ExportForm>,
    busy: Option<WindowBusy>,
}

impl Sight {
    /// Идёт ли показ на самом деле: пока он ждёт кадра, рассказывать о ходе нечего.
    pub(super) const fn is_walking(&self) -> bool {
        self.player.is_playing && !self.player.is_waiting
    }

    /// Так же ли сейчас идёт показ. Сам он ничего не изменил, но место между кадрами считают уже от другого.
    pub(super) const fn is_paced_like(&self, other: &Self) -> bool {
        self.player.is_waiting == other.player.is_waiting
    }

    pub(super) fn changed_since(&self, former: &Self) -> Vec<WindowPart> {
        let player = PlayerSight {
            is_waiting: self.player.is_waiting,
            ..former.player.clone()
        };
        let chosen = Arc::ptr_eq(&self.chosen, &former.chosen) || self.chosen == former.chosen;
        let is_same = [
            self.variant == former.variant && self.place == former.place,
            self.player == player,
            self.range == former.range,
            chosen,
            self.open == former.open,
            self.tools == former.tools,
            self.export == former.export,
            self.busy == former.busy,
        ];
        let parts = EVERY_PART.into_iter().zip(is_same);
        parts
            .filter_map(|(part, is_same)| (!is_same).then_some(part))
            .collect()
    }
}

impl EditorApp {
    /// `former` — прежний взгляд: неизменившееся берут из него, не копируя.
    pub(super) fn window_sight(&self, context: &Context, former: Option<&Sight>) -> Sight {
        let former = former.map(|former| &former.chosen);
        let chosen = former.filter(|former| self.still_chosen(former));
        Sight {
            variant: self.controller.variant(),
            place: self.controller.place(),
            player: self.player_sight(),
            range: self.selected_range(),
            chosen: chosen.map_or_else(|| Arc::new(self.chosen_sight()), Arc::clone),
            open: self.open_sight(),
            tools: self.tools_sight(),
            export: self.export_ui.told(),
            busy: self.busy_with(context),
        }
    }

    fn player_sight(&self) -> PlayerSight {
        let player = &self.state.player;
        let is_playing = player.is_playing();
        PlayerSight {
            is_playing,
            is_waiting: is_playing && self.playback.walk().is_none(),
            rate: player.rate(),
            until: self.playback.stops_at(),
            sound: if self.playback.has_no_sound_device() {
                PlayerSound::NoDevice
            } else if !player.monitor_audio {
                PlayerSound::Muted
            } else if !media_engine::playback::is_audible(player.rate()) {
                PlayerSound::TooFast
            } else {
                PlayerSound::Heard
            },
            is_without_gaps: self.playback.trial().is_some(),
            stands_at: (!is_playing).then(|| player.playhead()),
        }
    }

    fn still_chosen(&self, known: &ChosenSight) -> bool {
        let selection = self.state.selection();
        let words = known.words.as_ref().map(|words| (words.span, &words.lines));
        let now = self.state.speech_selection.span();
        let now = now.map(|span| (span, &self.state.transcript.lines));
        let is_same_text = match (words, now) {
            (Some((was, lines)), Some((is, others))) => was == is && Arc::ptr_eq(lines, others),
            (None, None) => true,
            _ => false,
        };
        is_same_text
            && known.clips == selection.clips()
            && known.transition == selection.transition()
            && known.marker == self.state.marker.selected()
            && known.keys == self.selected_keyframes()
    }

    fn chosen_sight(&self) -> ChosenSight {
        let selection = self.state.selection();
        let span = self.state.speech_selection.span();
        ChosenSight {
            clips: selection.clips().to_vec(),
            transition: selection.transition(),
            marker: self.state.marker.selected(),
            keys: self.selected_keyframes(),
            words: span.map(|span| WordsSight {
                span,
                lines: Arc::clone(&self.state.transcript.lines),
            }),
        }
    }

    fn open_sight(&self) -> OpenSight {
        let state = &self.state;
        let subject = self.controller.document();
        let subject = subject.sole_subject(state.selection().clips());
        let effect = subject.and_then(|clip| state.effect_choice.of(clip));
        let pins = &state.pin_tool;
        OpenSight {
            effect: effect.and_then(|chosen| match chosen {
                ChosenEffect::Placed(effect) => Some(DocumentObject::Effect(effect)),
                // Коррекция, которой на клипе ещё нет: имени у неё нет тоже.
                ChosenEffect::Offered => None,
            }),
            mask: state.mask_tool.edited().map(DocumentObject::Mask),
            pin: pins
                .clip()
                .zip(pins.chosen())
                .map(|(clip, pin)| DocumentObject::Pin { clip, pin }),
            zone: subject.and_then(|clip| {
                let (zone, clip) = (state.zones.open_of(clip)?, clip.id());
                Some(DocumentObject::Zone { clip, zone })
            }),
            force: subject.and_then(|clip| {
                let (force, clip) = (state.particles.open_of(clip)?, clip.id());
                Some(DocumentObject::Force { clip, force })
            }),
            tracked_object: state.track_tool.open_object().map(DocumentObject::Tracked),
            table: state.tables.open_table(),
        }
    }

    fn tools_sight(&self) -> WindowTools {
        let timeline = &self.state.timeline;
        let armed = self.state.recording.armed();
        WindowTools {
            on_clips: match timeline.tool {
                TimelineTool::Select => ClipTool::Select,
                TimelineTool::Split => ClipTool::Split,
                TimelineTool::Trim => ClipTool::Trim,
            },
            on_frame: self.frame_tool(),
            links_clips: timeline.linked_tracks,
            closes_gaps: timeline.main_magnet,
            records_motion_of: armed.map(|clip| ObjectId::Clip(clip.value())),
        }
    }

    /// Инструмент на кадре. Работает всегда что-то одно; старшинство здесь — то, в каком окно отдаёт им указатель.
    fn frame_tool(&self) -> Option<FrameTool> {
        let state = &self.state;
        let (mask, track) = (&state.mask_tool, &state.track_tool);
        let tools = [
            (state.canvas.crop_subject().is_some(), FrameTool::Crop),
            (state.title_tool.writing().is_some(), FrameTool::WriteText),
            (mask.draft().is_some(), FrameTool::DrawMask),
            (mask.showing().is_some(), FrameTool::PointAtObject),
            (mask.is_open(), FrameTool::Mask),
            (state.pin_tool.clip().is_some(), FrameTool::Pins),
            (state.color_hand.is_out(), FrameTool::Color),
            (state.draw_tool.kind().is_some(), FrameTool::DrawShape),
            (track.is_drawing(), FrameTool::BoxObject),
            (track.fixed_object().is_some(), FrameTool::FixBox),
            (track.fitted_object().is_some(), FrameTool::FitSurface),
        ];
        let mut tools = tools.into_iter();
        tools.find_map(|(is_out, tool)| is_out.then_some(tool))
    }

    /// Снимок словами языка.
    pub(super) fn window_told(&self, sight: &Sight) -> WindowState {
        WindowState {
            version: self.window_teller.version,
            place: place_name(sight.place, sight.variant),
            player: self.player_told(sight),
            range: sight.range.map(span_told),
            chosen: self.chosen_told(&sight.chosen),
            open: OpenObjects {
                effect: sight.open.effect.map(object_name),
                mask: sight.open.mask.map(object_name),
                pin: sight.open.pin.map(object_name),
                zone: sight.open.zone.map(object_name),
                force: sight.open.force.map(object_name),
                tracked_object: sight.open.tracked_object.map(object_name),
                table: sight.open.table.map(|table| ObjectId::Table(table.value())),
            },
            tools: sight.tools.clone(),
            export: sight.export.clone(),
            busy: sight.busy,
        }
    }

    pub(super) fn player_told(&self, sight: &Sight) -> PlayerState {
        let player = &sight.player;
        let playhead = self.state.player.playhead();
        PlayerState {
            // Где плейхед встал, говорят точно: к этому месту вернутся.
            at: moment(player.stands_at.unwrap_or_else(|| in_passing(playhead))),
            is_playing: player.is_playing,
            rate: player.rate,
            until: player.until.map(moment),
            sound: player.sound,
            is_without_gaps: player.is_without_gaps,
        }
    }

    fn chosen_told(&self, chosen: &ChosenSight) -> ChosenObjects {
        let clips = chosen.clips.iter();
        let keys = chosen.keys.iter().filter_map(|key| {
            Some(ChosenKey {
                clip: ObjectId::Clip(key.clip.value()),
                // Имя ручки состоит из строк и чисел: записаться ему ничто не мешает.
                knob: serde_json::to_value(KnobRef::write(&key.parameter)).ok()?,
                at: moment(key.at),
            })
        });
        let words = chosen.words.as_ref();
        ChosenObjects {
            clips: clips.map(|clip| ObjectId::Clip(clip.value())).collect(),
            transition: chosen
                .transition
                .map(|transition| ObjectId::Transition(transition.value())),
            marker: chosen.marker.map(|marker| ObjectId::Marker(marker.value())),
            keys: keys.collect(),
            words: words.and_then(|words| {
                let found = self.words_of(words.span)?;
                let (from, to) = found.heard()?;
                Some(ChosenWords {
                    from: moment(from),
                    to: moment(to),
                    text: Some(found.text()),
                })
            }),
        }
    }
}

fn span_told(range: TimeRange) -> TimeSpan {
    TimeSpan {
        from: moment(range.start()),
        to: moment(range.end()),
    }
}
