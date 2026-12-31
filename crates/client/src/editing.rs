//! Правки: пакет команд, примерка, отмена и повтор.
use crate::{
    Client, Error,
    link::{Basis, Sent, request},
};
use protocol::{
    ClientMessage, Command, EditMode, OperationId, OutOfRange, Place, Receipt, Refusal,
    RefusalCode, Request, Revision, ServerMessage, Unit, Value, VariantId,
};
use std::sync::{Arc, Mutex, PoisonError};

/// Пакет команд: применится целиком или никак.
///
/// Ключ повтора у него один на всю жизнь, поэтому послать его можно сколько угодно раз: применится он однажды. Так повторяют
/// после [`Error::TooLate`]. Ядро за это время нас забыло — ответом будет [`Error::OutcomeUnknown`], а не вторая правка.
#[derive(Clone)]
#[must_use = "пакет ничего не меняет, пока его не послали"]
pub struct Edit {
    client: Client,
    operation: Result<OperationId, OutOfRange>,
    place: Place,
    expected: Revision,
    reads: Vec<Unit>,
    commands: Vec<Command>,
    label: Option<String>,
    /// О каком проекте решено: каким его видела программа, когда начала пакет.
    basis: Basis,
    /// Судьба пакета одна на все его копии.
    fate: Arc<Mutex<Fate>>,
}

/// Что с пакетом стало.
#[derive(Default)]
enum Fate {
    /// Не посылали, или всякий раз отказывали: он точно не применён.
    #[default]
    NotApplied,
    /// Послали, а ответа не дождались.
    InDoubt(Box<protocol::Edit>, Sent),
    Applied(Box<protocol::Edit>, Receipt),
}

impl Fate {
    /// Каким пакет ушёл, если назад его уже не взять.
    const fn sent_as(&self) -> Option<&protocol::Edit> {
        match self {
            Self::NotApplied => None,
            Self::InDoubt(packet, _) | Self::Applied(packet, _) => Some(packet),
        }
    }
}

impl Client {
    /// Начинает пакет. `expected` — версия, по которой программа принимала решение: её называет любое чтение.
    pub fn edit(&self, place: Place, expected: Revision) -> Edit {
        Edit {
            client: self.clone(),
            operation: self.keys.operation(),
            place,
            expected,
            reads: Vec::new(),
            commands: Vec::new(),
            label: None,
            basis: self.link.basis(),
            fate: Arc::default(),
        }
    }

    /// Снимает последнюю свою операцию, не трогая чужих.
    pub fn undo(&self, variant: VariantId, expected: Revision) -> Result<Receipt, Error> {
        let undo = Request::Undo {
            operation: self.new_operation()?,
            variant,
            expected,
        };
        self.receipt(&mut request(undo), &mut None, &self.link.basis())
    }

    /// Возвращает последнюю отменённую.
    pub fn redo(&self, variant: VariantId, expected: Revision) -> Result<Receipt, Error> {
        let redo = Request::Redo {
            operation: self.new_operation()?,
            variant,
            expected,
        };
        self.receipt(&mut request(redo), &mut None, &self.link.basis())
    }

    pub(crate) fn new_operation(&self) -> Result<OperationId, Error> {
        self.keys.operation().map_err(|_| Error::Unexpected)
    }

    pub(crate) fn receipt(
        &self,
        message: &mut ClientMessage,
        sent: &mut Option<Sent>,
        basis: &Basis,
    ) -> Result<Receipt, Error> {
        match self.ask_again(message, sent, basis)? {
            ServerMessage::Receipt { receipt, .. } => Ok(receipt),
            _ => Err(Error::Unexpected),
        }
    }
}

impl Edit {
    pub fn command(self, op: &str, input: Value) -> Self {
        self.add(op, input, None)
    }

    /// Команда, созданное которой понадобится следующим: они назовут его `{"$created": "имя"}`.
    pub fn command_as(self, name: &str, op: &str, input: Value) -> Self {
        self.add(op, input, Some(name.to_owned()))
    }

    fn add(mut self, op: &str, input: Value, created_as: Option<String>) -> Self {
        self.commands.push(Command {
            op: op.to_owned(),
            input,
            created_as,
        });
        self
    }

    /// Как назвать запись истории.
    pub fn labelled(mut self, label: &str) -> Self {
        self.label = Some(label.to_owned());
        self
    }

    /// На чём построено решение, хотя сама правка этого не трогает. Изменил это кто-то другой — правка не пройдёт.
    pub fn relying_on(mut self, reads: Vec<Unit>) -> Self {
        self.reads = reads;
        self
    }

    /// Применяет пакет. Уже применённый второй раз не посылают: ответ прежний, с пометкой о повторе. Дополненный после этого —
    /// уже другой пакет, и ему нужен новый [`Client::edit`]: под прежним ключом он не пройдёт.
    pub fn send(&self) -> Result<Receipt, Error> {
        let operation = self.operation.clone().map_err(|_| Error::Unexpected)?;
        let packet = Box::new(self.packet(operation, EditMode::Apply));
        // Замок держат до ответа: копия, посланная тем временем другим потоком, узнает ту же судьбу.
        let mut fate = self.fate.lock().unwrap_or_else(PoisonError::into_inner);
        if fate.sent_as().is_some_and(|known| *known != *packet) {
            return Err(changed().into());
        }
        let mut sent = match std::mem::take(&mut *fate) {
            Fate::Applied(packet, receipt) => {
                *fate = Fate::Applied(packet, receipt.clone());
                return Ok(Receipt {
                    repeated: true,
                    ..receipt
                });
            }
            Fate::InDoubt(_, sent) => Some(sent),
            Fate::NotApplied => None,
        };
        let done = self.carry_out(protocol::Edit::clone(&packet), &mut sent);
        *fate = match (&done, sent) {
            (Ok(receipt), _) => Fate::Applied(packet, receipt.clone()),
            (Err(_), Some(sent)) if sent.is_in_doubt() => Fate::InDoubt(packet, sent),
            (Err(_), _) => Fate::NotApplied,
        };
        done
    }

    /// Рассказывает, что изменилось бы, и ничего не меняет. Ключ у примерки свой: послать пакет по-настоящему можно и после
    /// неё.
    pub fn try_on(&self) -> Result<Receipt, Error> {
        let operation = self.client.new_operation()?;
        self.carry_out(self.packet(operation, EditMode::DryRun), &mut None)
    }

    fn packet(&self, operation: OperationId, mode: EditMode) -> protocol::Edit {
        protocol::Edit {
            operation,
            place: self.place.clone(),
            expected: self.expected,
            reads: self.reads.clone(),
            commands: self.commands.clone(),
            mode,
            label: self.label.clone(),
        }
    }

    fn carry_out(&self, packet: protocol::Edit, sent: &mut Option<Sent>) -> Result<Receipt, Error> {
        self.client
            .receipt(&mut request(Request::Edit(packet)), sent, &self.basis)
    }
}

/// Теми же словами отказало бы ядро. Но оно могло нас и забыть, а тогда применило бы прежние команды ещё раз.
fn changed() -> Refusal {
    Refusal::new(RefusalCode::OperationMismatch)
        .because("operation.changed")
        .in_field("operation")
}
