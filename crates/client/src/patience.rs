//! Отказы, которые ещё не ответ: «позже» и «спросили владельца».
use crate::{
    Client, Error, OwnerDecides,
    link::{Basis, Decided, Sent, request},
};
use protocol::{
    ClientMessage, QuestionId, Refusal, RefusalCode, Request, ServerMessage, SessionId,
};
use std::time::{Duration, Instant};

/// Перерывы между повторами растут от первого к последнему. Не настройки: сколько повторять всего, решает
/// [`Settings::retry_for`](crate::Settings::retry_for).
const FIRST_PAUSE: Duration = Duration::from_millis(20);
const LONGEST_PAUSE: Duration = Duration::from_millis(500);

/// Запас сверх срока вопроса: известие о том, что он вышел, ещё в дороге.
const NEWS_ON_THE_WAY: Duration = Duration::from_secs(2);

impl Client {
    pub(crate) fn ask(&self, wanted: Request) -> Result<ServerMessage, Error> {
        self.ask_again(&mut request(wanted), &mut None, &Basis::AnyKernel)
    }

    /// Ответ вместе с запуском ядра, чьи в нём номера.
    pub(crate) fn ask_naming_the_kernel(
        &self,
        wanted: Request,
        basis: &Basis,
    ) -> Result<(ServerMessage, SessionId), Error> {
        let mut sent = None;
        let answer = self.ask_again(&mut request(wanted), &mut sent, basis)?;
        let kernel = sent.and_then(Sent::answered_by).ok_or(Error::Unexpected)?;
        Ok((answer, kernel))
    }

    /// `sent` — посылали ли её раньше: см. [`Sent`].
    pub(crate) fn ask_again(
        &self,
        message: &mut ClientMessage,
        sent: &mut Option<Sent>,
        basis: &Basis,
    ) -> Result<ServerMessage, Error> {
        let give_up = Instant::now() + self.link.settings().retry_for;
        let mut pause = FIRST_PAUSE;
        loop {
            let refusal = match self.link.ask(message, sent, basis)? {
                ServerMessage::Refused { refusal, .. } => refusal,
                answer => return Ok(answer),
            };
            match refusal.code {
                RefusalCode::NeedsConfirmation => self.wait_for_owner(refusal)?,
                RefusalCode::NotReady | RefusalCode::Busy if Instant::now() < give_up => {
                    self.link.pause(pause)?;
                    pause = (pause * 2).min(LONGEST_PAUSE);
                }
                _ => return Err(refusal.into()),
            }
        }
    }

    /// Дождался решения — просьбу пора прислать снова: и согласие, и запрет ядро назовёт в ответе само.
    fn wait_for_owner(&self, refusal: Refusal) -> Result<(), Error> {
        if self.link.settings().owner_decides == OwnerDecides::TellMe {
            return Err(refusal.into());
        }
        let number = |name: &str| refusal.details.get(name)?.as_u64();
        let (Some(question), Some(left)) = (number("question"), number("expires_in_ms")) else {
            return Err(refusal.into());
        };
        let within = Duration::from_millis(left).saturating_add(NEWS_ON_THE_WAY);
        match self.link.wait_for_owner(QuestionId(question), within)? {
            Decided::Allowed | Decided::Denied => Ok(()),
            Decided::Unanswered => Err(refusal.into()),
        }
    }
}
