//! Чтение описания шейдера из него самого: число текстур, поля параметров, их места в памяти.
//! Описывать это второй раз в программе не нужно, а значит, нельзя и ошибиться.
use naga::{AddressSpace, Module, ScalarKind, TypeInner};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParameterKind {
    /// Число или вектор из стольких чисел с плавающей точкой.
    Float(u32),
    Int(u32),
    Uint(u32),
    /// Матрица, массив или вложенная структура.
    Composite,
}

/// Поле структуры параметров.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    /// Место от начала параметров, в байтах.
    pub offset: u32,
    pub kind: ParameterKind,
}

/// Всё, что шейдер ждёт от программы.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Interface {
    /// Текстуры занимают номера `0..textures`, способ чтения — следующий.
    pub textures: u32,
    /// Размер параметров в байтах.
    pub constants: u32,
    pub parameters: Vec<Parameter>,
}

impl Interface {
    /// Читает описание и проверяет договор о номерах; в ошибке — что нарушено.
    pub(crate) fn read(module: &Module) -> Result<Self, String> {
        let mut interface = Self::default();
        let mut textures = Vec::new();
        let mut samplers = Vec::new();
        for (_, variable) in module.global_variables.iter() {
            let name = variable.name.as_deref().unwrap_or("?");
            let kind = &module.types[variable.ty].inner;
            if variable.space == AddressSpace::Immediate {
                interface.constants = kind.size(module.to_ctx());
                if let TypeInner::Struct { members, .. } = kind {
                    interface.parameters = members
                        .iter()
                        .map(|member| Parameter {
                            name: member.name.clone().unwrap_or_default(),
                            offset: member.offset,
                            kind: parameter_kind(&module.types[member.ty].inner),
                        })
                        .collect();
                }
                continue;
            }
            let Some(binding) = &variable.binding else {
                continue;
            };
            if binding.group != 0 {
                return Err(format!("{name}: используется только группа 0"));
            }
            match kind {
                TypeInner::Image { .. } => textures.push(binding.binding),
                TypeInner::Sampler { .. } => samplers.push(binding.binding),
                _ => return Err(format!("{name}: такой вход не поддерживается")),
            }
        }
        textures.sort_unstable();
        interface.textures = textures.len() as u32;
        if !textures.iter().copied().eq(0..interface.textures) {
            return Err("текстуры должны идти номерами подряд с нуля".into());
        }
        if samplers != [interface.textures] {
            return Err("нужен один способ чтения с номером сразу после текстур".into());
        }
        Ok(interface)
    }
}

fn parameter_kind(kind: &TypeInner) -> ParameterKind {
    let (scalar, count) = match kind {
        TypeInner::Scalar(scalar) => (scalar, 1),
        TypeInner::Vector { size, scalar } => (scalar, *size as u32),
        _ => return ParameterKind::Composite,
    };
    match scalar.kind {
        ScalarKind::Float => ParameterKind::Float(count),
        ScalarKind::Sint => ParameterKind::Int(count),
        ScalarKind::Uint => ParameterKind::Uint(count),
        _ => ParameterKind::Composite,
    }
}
