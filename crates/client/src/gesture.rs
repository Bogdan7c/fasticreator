//! Живая правка: ползунок под рукой, клип в движении. Пробы видит только этот клиент, а в истории останется одна запись.
use crate::{Client, Error, link::request};
use protocol::{
    Command, GestureId, GestureStep, Place, Preview, Receipt, Request, Revision, ServerMessage,
};

/// Открытый жест. Забытый снимает себя сам.
///
/// Живёт он вместе со связью: оборвалась она — пробы больше нет, и ответом будет [`Error::Disconnected`].
#[must_use = "жест кончается вместе с этим значением"]
pub struct Gesture {
    client: Client,
    id: GestureId,
    /// Последняя показанная проба: её и подтверждают.
    shown: u64,
    is_open: bool,
}

impl Client {
    pub fn gesture(&self, place: Place, expected: Revision) -> Result<Gesture, Error> {
        let id = self.keys.gesture();
        let begin = GestureStep::Begin {
            gesture: id,
            expected,
            place,
        };
        self.preview(begin)?;
        Ok(Gesture {
            client: self.clone(),
            id,
            shown: 0,
            is_open: true,
        })
    }

    fn preview(&self, step: GestureStep) -> Result<Preview, Error> {
        match self.ask(Request::Gesture(step))? {
            ServerMessage::Preview { preview, .. } => Ok(preview),
            _ => Err(Error::Unexpected),
        }
    }
}

impl Gesture {
    pub fn id(&self) -> GestureId {
        self.id
    }

    /// Показывает пробу вместо прошлой.
    pub fn show(&mut self, commands: Vec<Command>) -> Result<Preview, Error> {
        let preview = self.client.preview(GestureStep::Show {
            gesture: self.id,
            number: self.shown + 1,
            commands,
        })?;
        self.shown = preview.number;
        Ok(preview)
    }

    /// Подтверждает то, что показано. Чужая правка изменила увиденное — приходит отказ `gesture.recounted` с новой пробой, и
    /// следующий вызов подтвердит уже её.
    pub fn commit(&mut self) -> Result<Receipt, Error> {
        let mut commit = request(Request::Gesture(GestureStep::Commit {
            gesture: self.id,
            number: self.shown,
            operation: self.client.new_operation()?,
        }));
        let done = self.client.receipt(&mut commit, &mut None);
        match &done {
            Ok(_) => self.is_open = false,
            Err(error) => {
                let recounted = error.refusal().and_then(|refusal| {
                    let preview = refusal.details.get("preview")?;
                    preview.get("number")?.as_u64()
                });
                self.shown = recounted.unwrap_or(self.shown);
            }
        }
        done
    }

    /// Снимает пробу.
    pub fn cancel(mut self) -> Result<(), Error> {
        self.is_open = false;
        let cancel = GestureStep::Cancel { gesture: self.id };
        self.client.ask(Request::Gesture(cancel)).map(drop)
    }
}

impl Drop for Gesture {
    fn drop(&mut self) {
        if self.is_open {
            let cancel = GestureStep::Cancel { gesture: self.id };
            self.client.link.tell(Request::Gesture(cancel));
        }
    }
}
