//! Правки: пакет команд, примерка, отмена и повтор.
use crate::{Client, Error, link::request};
use protocol::{
    ClientMessage, Command, EditMode, OperationId, OutOfRange, Place, Receipt, Request, Revision,
    ServerMessage, Unit, Value, VariantId,
};

/// Пакет команд: применится целиком или никак.
///
/// Ключ повтора у него один на всю жизнь, поэтому послать его можно сколько угодно раз: применится он однажды. Так повторяют
/// после [`Error::TooLate`].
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
        }
    }

    /// Снимает последнюю свою операцию, не трогая чужих.
    pub fn undo(&self, variant: VariantId, expected: Revision) -> Result<Receipt, Error> {
        let operation = self.new_operation()?;
        self.receipt(&mut request(Request::Undo {
            operation,
            variant,
            expected,
        }))
    }

    /// Возвращает последнюю отменённую.
    pub fn redo(&self, variant: VariantId, expected: Revision) -> Result<Receipt, Error> {
        let operation = self.new_operation()?;
        self.receipt(&mut request(Request::Redo {
            operation,
            variant,
            expected,
        }))
    }

    pub(crate) fn new_operation(&self) -> Result<OperationId, Error> {
        self.keys.operation().map_err(|_| Error::Unexpected)
    }

    pub(crate) fn receipt(&self, message: &mut ClientMessage) -> Result<Receipt, Error> {
        match self.ask_again(message)? {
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

    /// Применяет пакет.
    pub fn send(&self) -> Result<Receipt, Error> {
        let operation = self.operation.clone().map_err(|_| Error::Unexpected)?;
        self.carry_out(operation, EditMode::Apply)
    }

    /// Рассказывает, что изменилось бы, и ничего не меняет. Ключ у примерки свой: послать пакет по-настоящему можно и после
    /// неё.
    pub fn try_on(&self) -> Result<Receipt, Error> {
        let operation = self.client.new_operation()?;
        self.carry_out(operation, EditMode::DryRun)
    }

    fn carry_out(&self, operation: OperationId, mode: EditMode) -> Result<Receipt, Error> {
        let edit = protocol::Edit {
            operation,
            place: self.place.clone(),
            expected: self.expected,
            reads: self.reads.clone(),
            commands: self.commands.clone(),
            mode,
            label: self.label.clone(),
        };
        self.client.receipt(&mut request(Request::Edit(edit)))
    }
}
