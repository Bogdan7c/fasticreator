//! Операции: имя по смыслу, вход и описание каждой команды документа.
//!
//! Операции разложены по областям, в каждой — своё перечисление. Из него выводятся и разбор, и схема: описание поля —
//! это его же комментарий. С командами документа операции сопоставлены в [`table`].
mod checks;
mod clips;
mod compounds;
mod effects;
mod group;
#[cfg(test)]
mod inventory_tests;
mod keys;
mod library;
mod masks;
mod physics;
mod repeats;
mod table;
mod timeline;
mod titles;

pub use clips::ClipOperation;
pub use compounds::GraphicOperation;
pub use effects::EffectOperation;
pub use group::GroupOperation;
pub use keys::KeyOperation;
pub use library::LibraryOperation;
pub use masks::MaskOperation;
pub use physics::PhysicsOperation;
pub use repeats::RepeatOperation;
pub use timeline::TimelineOperation;
pub use titles::TitleOperation;

use crate::{
    fault::Fault,
    reading, reasons,
    wire::{Around, leads},
};
use document::editor::EditorCommand;
use protocol::{ObjectKind, RefusalCode};
use schemars::{Schema, SchemaGenerator};
use serde::Serialize;
use serde_json::Value;

/// То, что об операции известно, кроме схемы её входа.
#[derive(Clone, Copy, Debug)]
pub struct Description {
    pub name: &'static str,
    /// Причины отказа, свойственные ей самой. Общие для всех — разбор входа, место, ожидание расчёта — в
    /// [`crate::reasons`].
    pub refusals: &'static [&'static str],
    /// Что она заводит в проекте.
    pub creates: &'static [ObjectKind],
    /// Вход, который выполнится на подходящем проекте. Номера в нём — роли: «clip:5» — титр, «clip:6» —
    /// прямоугольник.
    pub example: fn() -> Value,
}

/// Объявляет операции одной области.
macro_rules! operations {
    (
        $(#[$note:meta])*
        $area:ident {
            $(
                $(#[$about:meta])*
                $name:literal $operation:ident {
                    $( $(#[$field_note:meta])* $field:ident : $type:ty ),* $(,)?
                }
                $( refuses [ $($reason:ident),* $(,)? ] )?
                $( creates [ $($kind:ident),* $(,)? ] )?
                example $example:tt;
            )+
        }
    ) => {
        $(#[$note])*
        #[derive(
            Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
        )]
        #[serde(deny_unknown_fields)]
        pub enum $area {
            $(
                $(#[$about])*
                #[serde(rename = $name)]
                $operation { $( $(#[$field_note])* $field : $type ),* }
            ),+
        }

        impl $area {
            pub(super) const LIST: &'static [$crate::commands::Description] = &[
                $($crate::commands::Description {
                    name: $name,
                    refusals: &[$( $($crate::reasons::$reason),* )?],
                    creates: &[$( $(protocol::ObjectKind::$kind),* )?],
                    example: || serde_json::json!($example),
                }),+
            ];
        }
    };
}
use operations;

macro_rules! areas {
    ($($area:ident ( $operations:ident )),+ $(,)?) => {
        /// Одна операция с разобранным входом.
        #[derive(Clone, Debug, PartialEq)]
        pub enum Operation {
            $($area(Box<$operations>)),+
        }

        impl Operation {
            /// Собирает операцию из имени и входа. Ссылки на объекты и ручки проверит [`Operation::read`].
            pub fn parse(name: &str, input: &Value) -> Result<Self, Fault> {
                $(
                    if $operations::LIST.iter().any(|known| known.name == name) {
                        return reading::read_variant(name, input).map(Self::$area);
                    }
                )+
                let unknown = Fault::with_code(
                    RefusalCode::UnknownOperation,
                    reasons::OPERATION_UNKNOWN,
                );
                Err(unknown.with("got", name))
            }

            /// Имя и вход, из которых операция собирается обратно.
            pub fn print(&self) -> (String, Value) {
                match self {
                    $(Self::$area(operation) => print(operation)),+
                }
            }

            /// Все операции языка по областям.
            pub fn all() -> impl Iterator<Item = &'static Description> {
                let areas: &[&'static [Description]] = &[$($operations::LIST),+];
                areas.to_vec().into_iter().flatten()
            }

            /// Схемы областей: у каждой операции в них свой вариант.
            pub(crate) fn schemas(generator: &mut SchemaGenerator) -> Vec<Schema> {
                vec![$(<$operations as schemars::JsonSchema>::json_schema(generator)),+]
            }
        }
    };
}

areas! {
    Timeline(TimelineOperation),
    Clip(ClipOperation),
    Key(KeyOperation),
    Title(TitleOperation),
    Repeat(RepeatOperation),
    Physics(PhysicsOperation),
    Effect(EffectOperation),
    Mask(MaskOperation),
    Graphic(GraphicOperation),
    Library(LibraryOperation),
    Group(GroupOperation),
}

/// Операция — объект с единственным ключом: её именем.
fn print(operation: &impl Serialize) -> (String, Value) {
    match crate::printing::value_of(operation) {
        Value::Object(table) => table
            .into_iter()
            .next()
            .unwrap_or_else(|| (String::new(), Value::Null)),
        other => (other.as_str().unwrap_or_default().to_owned(), Value::Null),
    }
}

impl Operation {
    /// Переводит операцию в команду документа, какой её применит редактор.
    pub fn read(self, around: &Around<'_>) -> Result<EditorCommand, Fault> {
        let command = table::command_of(self.completed(around)?, around)?;
        checks::check(&command, around.project)?;
        Ok(match command {
            // Свой ли ответ у каждой копии, решает сама ручка: на провод это не едет.
            EditorCommand::LeadClipKnob {
                clip,
                parameter,
                lead: Some(lead),
            } => EditorCommand::LeadClipKnob {
                clip,
                parameter,
                lead: Some(Box::new(leads::standing(*lead, parameter))),
            },
            command => command,
        })
    }

    /// Записывает команду документа операцией языка.
    pub fn write(command: &EditorCommand) -> Self {
        table::operation_of(command)
    }

    /// Дописывает неназванное, что зависит от соседних полей и документа.
    fn completed(self, around: &Around<'_>) -> Result<Self, Fault> {
        let Self::Key(operation) = self else {
            return Ok(self);
        };
        Ok(Self::Key(Box::new(match *operation {
            KeyOperation::Lead {
                clip,
                knob,
                lead: Some(lead),
            } => {
                let owner = crate::wire::Wire::read(clip.clone(), around);
                let owner = owner.map_err(|fault| fault.inside("clip"))?;
                let lead = lead.completed(owner, &knob, around);
                KeyOperation::Lead {
                    clip,
                    knob,
                    lead: Some(Box::new(lead.map_err(|fault| fault.inside("lead"))?)),
                }
            }
            other => other,
        })))
    }
}
