//! Пустить показ, встать на время, послушать без пауз. И время, каким его пишут программы.
use super::super::EditorApp;
use crate::{
    model::{
        project::Project,
        time::{Time, TimeRange},
    },
    session::window::moment,
    state::player::{PlayOrder, PlayRate, TransportAction},
};
use egui::Context;
use kernel::reasons;
use operations::{
    Names, reasons as language,
    wire::{Around, Wire, time::Moment},
};
use protocol::{
    Refusal, RefusalCode,
    window::{PlayerPlay, PlayerSeek, TimeSpan},
};

impl EditorApp {
    pub(super) fn play_wanted(&mut self, play: &PlayerPlay) -> Result<(), Refusal> {
        self.look_at_player()?;
        let is_asked_nothing = play.from.is_none() && play.until.is_none() && play.rate.is_none();
        if is_asked_nothing && self.state.player.is_playing() {
            // Уже играет, и ничего другого не просят. Пробы без пауз это тоже касается: звучит она, а не монтаж.
            return Ok(());
        }
        let document = self.controller.document();
        let from = play
            .from
            .as_deref()
            .map(|at| self.moment_of(document, at, "from"));
        let from = from.transpose()?;
        let until = play
            .until
            .as_deref()
            .map(|at| self.moment_of(document, at, "until"));
        let until = until.transpose()?;
        let rate = play.rate.map(|rate| {
            PlayRate::new(rate).ok_or_else(|| {
                let refusal = Refusal::new(RefusalCode::OutOfRange).because(reasons::PLAYER_SPEED);
                refusal
                    .in_field("rate")
                    .with("least", PlayRate::SLOWEST)
                    .with("most", PlayRate::FASTEST)
            })
        });
        let rate = rate.transpose()?;
        let player = &self.state.player;
        // Скорость не назвали: прежняя, если показ идёт, иначе обычная.
        let going = player.is_playing().then(|| PlayRate::new(player.rate()));
        let speed = rate.or(going.flatten()).unwrap_or(PlayRate::USUAL);
        let end = document.content_duration();
        let start = from.unwrap_or_else(|| match player.playhead() {
            // Из самого конца играют с начала, как все проигрыватели.
            at if at >= end && !speed.is_backward() => Time::ZERO,
            at => at,
        });
        let is_wall = if speed.is_backward() {
            start <= Time::ZERO
        } else {
            start >= end
        };
        if is_wall {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            return Err(refusal.because(reasons::PLAYER_NOTHING_TO_PLAY));
        }
        let is_behind = until.is_some_and(|until| match speed.is_backward() {
            true => until >= start,
            false => until <= start,
        });
        if is_behind {
            let refusal = Refusal::new(RefusalCode::OutOfRange).because(language::RANGE_EMPTY);
            return Err(refusal.in_field("until").with("from", moment(start)));
        }
        let order = PlayOrder { from, until, rate };
        self.apply_transport_action(TransportAction::Play(order));
        Ok(())
    }

    pub(super) fn seek_wanted(&mut self, seek: &PlayerSeek) -> Result<(), Refusal> {
        self.look_at_player()?;
        let at = self.moment_of(self.controller.document(), &seek.at, "at")?;
        self.apply_transport_action(TransportAction::Seek(at));
        Ok(())
    }

    pub(super) fn listen_wanted(&mut self, context: &Context) -> Result<(), Refusal> {
        self.look_at_player()?;
        self.hear_speech()?;
        if self.playback.trial().is_some() {
            return Ok(());
        }
        if !self.finds_gaps() {
            let refusal = Refusal::new(RefusalCode::NotFound);
            return Err(refusal.because(reasons::SPEECH_NO_GAPS));
        }
        if !self.listen_without_gaps() {
            // Собрать такой монтаж не вышло: человеку причину уже сказали, а играет всё прежнее.
            return Err(Refusal::new(RefusalCode::Failed).because(reasons::SPEECH_NOT_SHORTENED));
        }
        // Остановить пробу человек сможет там же, где сам её пускает.
        self.show_speech(context);
        Ok(())
    }

    /// Момент монтажа, открытого в документе. Дальше его конца плейхеду вставать незачем, и об этом говорят отказом, а не молча
    /// двигают.
    fn moment_of(&self, document: &Project, text: &str, field: &str) -> Result<Time, Refusal> {
        let created = Names::default();
        let around = Around::new(document, &created, self.controller.knowledge());
        let at = Moment(text.to_owned()).read(&around);
        let at = at.map_err(|fault| Refusal::from(fault).in_field(field))?;
        let end = document.content_duration();
        if (Time::ZERO..=end).contains(&at) {
            return Ok(at);
        }
        let refusal = Refusal::new(RefusalCode::OutOfRange).because(language::VALUE_OUT_OF_RANGE);
        let refusal = refusal.with("least", moment(Time::ZERO));
        Err(refusal.with("most", moment(end)).in_field(field))
    }

    pub(super) fn span_of(
        &self,
        document: &Project,
        span: &TimeSpan,
        field: &str,
    ) -> Result<TimeRange, Refusal> {
        let from = self.moment_of(document, &span.from, &format!("{field}.from"))?;
        let to = self.moment_of(document, &span.to, &format!("{field}.to"))?;
        TimeRange::new(from, to).map_err(|_| {
            let refusal = Refusal::new(RefusalCode::OutOfRange).because(language::RANGE_EMPTY);
            refusal.in_field(field)
        })
    }
}
