//! Паузы и запинки глазами приложения: найти, дать послушать и вырезать одной правкой.
use super::{
    EditorApp,
    shortened::{ShortenedMontage, place_after_cuts},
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
        let rules = self.workspace.settings().gaps.rules();
        self.look_for_gaps(rules);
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
        });
    }

    /// Правка на миг возвращает текст к чтению с диска; пробный монтаж текста не меняет.
    fn look_for_gaps(&mut self, rules: GapRules) {
        let transcript = &self.state.transcript;
        if transcript.stage == TranscriptStage::Done {
            self.gaps.search(Searched {
                lines: transcript.lines.clone(),
                seams: self.transcript.seams().clone(),
                rules,
                rate: self.controller.document().settings().frame_rate(),
            });
        } else {
            self.gaps.find_nothing();
        }
    }

    /// Есть ли в расслышанной речи паузы и запинки, которые человек не отказался убирать.
    pub(super) fn finds_gaps(&mut self) -> bool {
        self.look_for_gaps(self.workspace.settings().gaps.rules());
        !self.gaps.cuts().is_empty()
    }

    /// Пускает пробу так же, как кнопка человека: список найденного открыт, и остановить её можно там же. `false` — собрать монтаж
    /// без пауз не вышло, и показ никто не трогал.
    pub(super) fn listen_without_gaps(&mut self) -> bool {
        if !self.try_shortened() {
            return false;
        }
        self.gaps.is_open = true;
        true
    }

    pub(super) fn apply_gaps_action(&mut self, action: GapsAction) {
        match action {
            GapsAction::Open => {
                self.gaps.is_open = true;
                self.transcript.listen_to_the_rest();
            }
            GapsAction::Close => {
                self.gaps.is_open = false;
                self.gaps.find_nothing();
                self.stop_trial();
            }
            GapsAction::SetRules(rules) => self.workspace.set_gap_rules(rules),
            GapsAction::Toggle(gap) => self.toggle_gap(gap),
            GapsAction::Return(gap) => self.return_gap(gap),
            GapsAction::Listen => {
                self.try_shortened();
            }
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

    /// Отвечает, пошла ли проба. Монтаж собирают прежде, чем трогать показ: не вышло — играет то, что играло.
    fn try_shortened(&mut self) -> bool {
        let cuts = self.gaps.cuts();
        let (Some(first), Some(last)) = (cuts.first(), cuts.last()) else {
            return false;
        };
        // Дальше по монтажу ничего не меняется: слушать надо с начала изменений.
        let playhead = self.state.player.playhead();
        let from = if playhead < last.start() {
            playhead
        } else {
            with_lead_in(first.start())
        };
        let Some(montage) = self.shortened(cuts.clone()) else {
            return false;
        };
        self.apply_transport_action(TransportAction::Seek(from));
        // Перемотка заодно заканчивает запись голоса, а дубль ложится в монтаж: тогда собирают заново.
        if montage.is_current(self.controller.seen_version()) {
            self.play_shortened(montage);
        } else {
            self.try_out(cuts);
        }
        self.playback.trial().is_some()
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
        match self.shortened(cuts) {
            Some(montage) => self.play_shortened(montage),
            None => self.stop_trial(),
        }
    }

    fn play_shortened(&mut self, montage: ShortenedMontage) {
        self.playback.try_out(montage);
        self.sync_playback_plan();
    }

    /// Монтаж без этих кусков. `None` — собрать не вышло, и человеку сказано почему.
    fn shortened(&mut self, cuts: Vec<TimeRange>) -> Option<ShortenedMontage> {
        let controller = &self.controller;
        let basis = (
            controller.stored_document(),
            controller.place(),
            controller.knowledge(),
        );
        let (version, spared) = (controller.seen_version(), self.spared_tracks());
        match ShortenedMontage::of(basis, version, cuts, spared) {
            Ok(montage) => Some(montage),
            Err(error) => {
                self.state.notify(notices::command_error_text(&error));
                None
            }
        }
    }

    fn stop_trial(&mut self) {
        if self.playback.end_trial() {
            self.sync_playback_plan();
        }
    }

    fn shorten_gaps(&mut self) {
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
