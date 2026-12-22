//! Чтение описания шейдера из него самого: число текстур, поля параметров, их места в памяти.
//! Описывать это второй раз в программе не нужно, а значит, нельзя и ошибиться.
use naga::{AddressSpace, Module, ScalarKind, StorageAccess, TypeInner};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParameterKind {
    /// Число или вектор из стольких чисел с плавающей точкой.
    Float(u32),
    Int(u32),
    Uint(u32),
    /// Матрица или массив.
    Composite,
}

/// Где шейдер берёт параметры.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParameterSource {
    /// Прямо в команде рисования (`var<immediate>`): быстро, но не больше 128 байт.
    #[default]
    Command,
    /// В буфере (`var<storage, read>`): сколько угодно.
    Buffer,
}

/// Поле структуры параметров.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    /// Поле вложенной структуры записано через точку: `step_1.strength`.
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
    /// Размер параметров в байтах; ноль — шейдер обходится без них.
    pub parameter_bytes: u32,
    pub source: ParameterSource,
    pub parameters: Vec<Parameter>,
}

impl Interface {
    /// Читает описание и проверяет договор о номерах; в ошибке — что нарушено.
    pub(crate) fn read(module: &Module) -> Result<Self, String> {
        let mut interface = Self::default();
        let mut textures = Vec::new();
        let mut samplers = Vec::new();
        let mut buffers = Vec::new();
        for (_, variable) in module.global_variables.iter() {
            let name = variable.name.as_deref().unwrap_or("?");
            let kind = &module.types[variable.ty].inner;
            let source = match variable.space {
                AddressSpace::Immediate => Some(ParameterSource::Command),
                AddressSpace::Storage { access } if access == StorageAccess::LOAD => {
                    Some(ParameterSource::Buffer)
                }
                _ => None,
            };
            if let Some(source) = source {
                if interface.parameter_bytes > 0 {
                    return Err(format!("{name}: параметры уже описаны другой переменной"));
                }
                interface.source = source;
                interface.parameter_bytes = kind.size(module.to_ctx());
                list_parameters(module, kind, "", 0, &mut interface.parameters);
            }
            if source == Some(ParameterSource::Command) {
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
                _ if source.is_some() => buffers.push(binding.binding),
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
        if !buffers.is_empty() && buffers != [interface.textures + 1] {
            return Err("буфер параметров должен идти сразу после способа чтения".into());
        }
        Ok(interface)
    }
}

/// Перечисляет поля структуры вместе с полями вложенных.
fn list_parameters(
    module: &Module,
    kind: &TypeInner,
    prefix: &str,
    start: u32,
    found: &mut Vec<Parameter>,
) {
    let TypeInner::Struct { members, .. } = kind else {
        return;
    };
    for member in members {
        let name = format!("{prefix}{}", member.name.as_deref().unwrap_or_default());
        let offset = start + member.offset;
        let kind = &module.types[member.ty].inner;
        if matches!(kind, TypeInner::Struct { .. }) {
            list_parameters(module, kind, &format!("{name}."), offset, found);
        } else {
            let kind = parameter_kind(kind);
            found.push(Parameter { name, offset, kind });
        }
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
