//! Правка готового кода SPIR-V. Переводчик naga помечает шагом каждый массив, а в общей памяти
//! группы Vulkan такие пометки запрещает: раскладку там выбирает драйвер.
use std::collections::{HashMap, HashSet};

/// Слов в заголовке, до первой команды.
const HEADER: usize = 5;

// Номера из спецификации SPIR-V.
const TYPE_ARRAY: u32 = 28;
const TYPE_RUNTIME_ARRAY: u32 = 29;
const TYPE_STRUCT: u32 = 30;
const TYPE_POINTER: u32 = 32;
const DECORATE: u32 = 71;
const MEMBER_DECORATE: u32 = 72;
const ARRAY_STRIDE: u32 = 6;
const OFFSET: u32 = 35;
const WORKGROUP: u32 = 4;
const UNIFORM_CONSTANT: u32 = 0;
const UNIFORM: u32 = 2;
const PUSH_CONSTANT: u32 = 9;
const STORAGE_BUFFER: u32 = 12;

/// Команды кода: номер и слова после него.
fn instructions(code: &[u32]) -> impl Iterator<Item = (u32, &[u32], &[u32])> {
    let mut rest = code.get(HEADER..).unwrap_or_default();
    std::iter::from_fn(move || {
        let first = *rest.first()?;
        // Нулевая длина — испорченный код: дальше читать нечего.
        let length = ((first >> 16) as usize).max(1).min(rest.len());
        let (whole, next) = rest.split_at(length);
        rest = next;
        Some((first & 0xffff, &whole[1..], whole))
    })
}

/// Убирает пометки раскладки с типов, которые живут только в общей памяти группы.
pub(crate) fn drop_workgroup_layout(code: &[u32]) -> Vec<u32> {
    let mut parts: HashMap<u32, Vec<u32>> = HashMap::new();
    let (mut shared, mut described) = (Vec::new(), Vec::new());
    for (kind, words, _) in instructions(code) {
        match (kind, words) {
            (TYPE_ARRAY | TYPE_RUNTIME_ARRAY, [id, element, ..]) => {
                parts.insert(*id, vec![*element]);
            }
            (TYPE_STRUCT, [id, members @ ..]) => {
                parts.insert(*id, members.to_vec());
            }
            (TYPE_POINTER, [_, WORKGROUP, target]) => shared.push(*target),
            // Здесь раскладку, наоборот, обязан описать шейдер.
            (
                TYPE_POINTER,
                [
                    _,
                    UNIFORM_CONSTANT | UNIFORM | PUSH_CONSTANT | STORAGE_BUFFER,
                    target,
                ],
            ) => described.push(*target),
            _ => {}
        }
    }
    let described = with_parts(described, &parts);
    let free: HashSet<u32> = with_parts(shared, &parts)
        .difference(&described)
        .copied()
        .collect();
    let mut result = code.get(..HEADER).unwrap_or(code).to_vec();
    for (kind, words, whole) in instructions(code) {
        let is_layout = match (kind, words) {
            (DECORATE, [target, ARRAY_STRIDE, ..]) | (MEMBER_DECORATE, [target, _, OFFSET, ..]) => {
                free.contains(target)
            }
            _ => false,
        };
        if !is_layout {
            result.extend_from_slice(whole);
        }
    }
    result
}

/// Сами типы и всё, из чего они сложены.
fn with_parts(mut types: Vec<u32>, parts: &HashMap<u32, Vec<u32>>) -> HashSet<u32> {
    let mut found = HashSet::new();
    while let Some(id) = types.pop() {
        if found.insert(id) {
            types.extend(parts.get(&id).into_iter().flatten());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(kind: u32, words: &[u32]) -> Vec<u32> {
        let mut whole = vec![(words.len() as u32 + 1) << 16 | kind];
        whole.extend_from_slice(words);
        whole
    }

    #[test]
    fn only_group_memory_loses_its_layout() {
        let header = vec![0; HEADER];
        let stride_in_group = command(DECORATE, &[10, ARRAY_STRIDE, 4]);
        let stride_in_buffer = command(DECORATE, &[20, ARRAY_STRIDE, 4]);
        let types = [
            command(TYPE_ARRAY, &[10, 1, 2]),
            command(TYPE_ARRAY, &[20, 1, 2]),
            command(TYPE_POINTER, &[30, WORKGROUP, 10]),
            command(TYPE_POINTER, &[31, STORAGE_BUFFER, 20]),
        ]
        .concat();
        let code = [
            header.clone(),
            stride_in_group,
            stride_in_buffer.clone(),
            types.clone(),
        ]
        .concat();
        assert_eq!(
            drop_workgroup_layout(&code),
            [header, stride_in_buffer, types].concat()
        );
    }

    /// Тип, который есть и в буфере, и в памяти группы, пометки сохраняет: буферу они нужны.
    #[test]
    fn shared_type_keeps_the_layout_the_buffer_needs() {
        let code = [
            vec![0; HEADER],
            command(DECORATE, &[10, ARRAY_STRIDE, 4]),
            command(TYPE_ARRAY, &[10, 1, 2]),
            command(TYPE_RUNTIME_ARRAY, &[20, 10]),
            command(TYPE_POINTER, &[30, WORKGROUP, 10]),
            command(TYPE_POINTER, &[31, STORAGE_BUFFER, 20]),
        ]
        .concat();
        assert_eq!(drop_workgroup_layout(&code), code);
    }

    #[test]
    fn broken_code_does_not_hang() {
        assert_eq!(drop_workgroup_layout(&[1, 2]), [1, 2]);
        let code = [vec![0; HEADER], vec![0, 0]].concat();
        assert_eq!(drop_workgroup_layout(&code), code);
    }
}
