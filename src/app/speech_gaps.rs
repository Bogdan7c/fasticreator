//! Паузы и запинки глазами приложения: найти, дать послушать и вырезать одной правкой.
use super::{
    EditorApp,
    shortened::{ShortenedMontage, place_after_cuts},
    window_controller::SeenVersion,
};
use crate::{
    editor::EditorCommand,
    model::{
        project::GapPolicy,
        settings::FrameRate,
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    spoken::{
        Seam, TranscriptLine,
        gaps::{CutGap, FoundGaps, GapKey, GapRules},
    },
    state::{
        player::TransportAction,
        transcript::{GapsView, TranscriptStage},
    },
    ui::{left_library::GapsAction, notices},
};
use std::{collections::HashSet, sync::Arc};

/// С какого разгона слушают место: успеть понять, о чём речь.
const LEAD_IN: Time = Time::from_ticks(TICKS_PER_SECOND);

/// По чему искали в последний раз.
struct Searched {
    lines: Arc<[TranscriptLine]>,
    seams: Arc<[Seam]>,
    rules: GapRules,
    rate: FrameRate,
}

#[derive(Default)]
pub(super) struct GapDesk {
    is_open: bool,
    skipped: Arc<HashSet<GapKey>>,
    searched: Option<Searched>,
    found: Arc<FoundGaps>,
    /// Для какого монтажа найденное верно. `None` — его ещё слушают.
    version: Option<SeenVersion>,
}

impl GapDesk {
    pub(super) fn forget_project(&mut self) {
        *self = Self::default();
    }

    /// Ищет заново, только когда текст или правила стали другими.
    fn search(&mut self, asked: Searched) {
        let is_known = self.searched.as_ref().is_some_and(|known| {
            Arc::ptr_eq(&known.lines, &asked.lines)
                && Arc::ptr_eq(&known.seams, &asked.seams)
                && known.rules == asked.rules
                && known.rate == asked.rate
        });
        if !is_known {
            let found = FoundGaps::find(&asked.lines, &asked.seams, &asked.rules, asked.rate);
            self.found = Arc::new(found);
            self.searched = Some(asked);
        }
    }

    /// Пока расслышано не всё, нерасслышанное выглядело бы паузой.
    fn find_nothing(&mut self) {
        self.version = None;
        self.found = Arc::default();
        self.searched = None;
    }

    fn toggle(&mut self, gap: GapKey) {
        let skipped = Arc::make_mut(&mut self.skipped);
        if !skipped.remove(&gap) {
            skipped.insert(gap);
        }
    }

    fn cuts(&self) -> Vec<TimeRange> {
        self.found
            .chosen(&self.skipped)
            .map(|gap| gap.cut)
            .collect()
    }
}

impl EditorApp {
    /// Держит найденное вровень с текстом, а пробный монтаж — с найденным.
    pub(super) fn follow_gaps(&mut self, is_watched: bool) {
        if !self.gaps.is_open {
            return;
        }
        let heard = self
            .engine_ports
            .heard()
            .in_project(self.controller.project_turn());
        let is_heard = self.transcript.has_heard(&self.controller, heard.version());
        let transcript = &self.state.transcript;
        let rules = self.workspace.settings().gaps.rules();
        // Правка на миг возвращает текст к чтению с диска; пробный монтаж текста не меняет.
        if transcript.stage == TranscriptStage::Done && is_heard {
            self.gaps.search(Searched {
                lines: transcript.lines.clone(),
                seams: self.transcript.seams().clone(),
                rules,
                rate: self.controller.document().settings().frame_rate(),
            });
            self.gaps.version = Some(self.controller.seen_version());
        } else {
            self.gaps.find_nothing();
        }
        if self.playback.trial().is_some() {
            if is_watched {
                self.retry_shortened();
            } else {
                // Кнопка «стоп» ушла с экрана вместе с вкладкой.
                self.stop_trial();
            }
        }
        self.state.transcript.gaps = Some(GapsView {
            rules,
            found: self.gaps.found.clone(),
            skipped: self.gaps.skipped.clone(),
            is_on_trial: self.playback.trial().is_some(),
            is_heard,
        });
    }

    pub(super) fn apply_gaps_action(&mut self, action: GapsAction) {
        match action {
            GapsAction::Open => {
                self.gaps.is_open = true;
                self.transcript.listen_to_the_rest(&self.controller);
            }
            GapsAction::Close => {
                self.gaps.is_open = false;
                self.gaps.find_nothing();
                self.stop_trial();
            }
            GapsAction::SetRules(rules) => {
                self.change_section(rules.map(Into::into), |own| &mut own.gaps);
            }
            GapsAction::Toggle(gap) => self.toggle_gap(gap),
            GapsAction::Return(gap) => self.return_gap(gap),
            GapsAction::Listen => self.try_shortened(),
            GapsAction::StopListening => self.stop_trial(),
            GapsAction::Shorten => self.shorten_gaps(),
        }
    }

    /// Плейхед встаёт перед местом: пробел сразу даёт его услышать.
    fn toggle_gap(&mut self, key: GapKey) {
        self.gaps.toggle(key);
        if self.playback.trial().is_some() {
            return;
        }
        let gap = self.gaps.found.open.iter().find(|gap| gap.key == key);
        if let Some(gap) = gap {
            let at = with_lead_in(gap.cut.start());
            self.apply_transport_action(TransportAction::Seek(at));
        }
    }

    fn return_gap(&mut self, gap: CutGap) {
        let restore = EditorCommand::RestoreCuts {
            places: vec![gap.place],
            spared: self.spared_tracks(),
        };
        if self.changed_by(restore).is_some() {
            self.apply_transport_action(TransportAction::Seek(with_lead_in(gap.at)));
        }
    }

    fn try_shortened(&mut self) {
        let cuts = self.gaps.cuts();
        let (Some(first), Some(last)) = (cuts.first(), cuts.last()) else {
            return;
        };
        // Дальше по монтажу ничего не меняется: слушать надо с начала изменений. Перемотка
        // заодно заканчивает запись голоса.
        let playhead = self.state.player.playhead();
        let from = if playhead < last.start() {
            playhead
        } else {
            with_lead_in(first.start())
        };
        self.apply_transport_action(TransportAction::Seek(from));
        self.try_out(cuts);
    }

    /// Правила или выбор поменяли, пока слушают: звучит уже новое, с того же места.
    fn retry_shortened(&mut self) {
        let cuts = self.gaps.cuts();
        let version = self.controller.seen_version();
        let spared = self.spared_tracks();
        let trial = self.playback.trial();
        if trial.is_some_and(|trial| trial.is_made_of(version, &cuts, &spared)) {
            return;
        }
        if cuts.is_empty() {
            self.stop_trial();
        } else {
            self.try_out(cuts);
        }
    }

    fn try_out(&mut self, cuts: Vec<TimeRange>) {
        let controller = &self.controller;
        let basis = (
            controller.stored_document(),
            controller.place(),
            controller.knowledge(),
        );
        let (version, spared) = (controller.seen_version(), self.spared_tracks());
        match ShortenedMontage::of(basis, version, cuts, spared) {
            Ok(montage) => {
                self.playback.try_out(montage);
                self.sync_playback_plan();
            }
            Err(error) => {
                self.stop_trial();
                self.state.notify(notices::command_error_text(&error));
            }
        }
    }

    fn stop_trial(&mut self) {
        if self.playback.end_trial() {
            self.sync_playback_plan();
        }
    }

    fn shorten_gaps(&mut self) {
        // Монтаж мог стать другим уже после того, как кнопку показали: вырезали бы не те места.
        if self.gaps.version != Some(self.controller.seen_version()) {
            return self.state.notify(notices::STILL_LISTENING);
        }
        let ranges = self.gaps.cuts();
        if ranges.is_empty() {
            return;
        }
        self.stop_trial();
        let playhead = place_after_cuts(&ranges, self.state.player.playhead());
        let shorter = ranges.iter().map(|range| range.duration().ticks()).sum();
        let count = ranges.len();
        let shorten = EditorCommand::RemoveRanges {
            ranges,
            gap: GapPolicy::Close,
            spared: self.spared_tracks(),
        };
        if self.changed_by(shorten).is_none() {
            return;
        }
        self.state.speech_selection.clear();
        self.state.timeline.range.clear();
        self.apply_transport_action(TransportAction::Seek(playhead));
        let done = notices::gaps_shortened(count, Time::from_ticks(shorter));
        self.state.notify(done);
    }
}

fn with_lead_in(at: Time) -> Time {
    Time::from_ticks((at.ticks() - LEAD_IN.ticks()).max(0))
}

#[cfg(test)]
#[path = "speech_gaps_tests.rs"]
mod tests;
