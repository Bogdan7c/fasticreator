//! Подписи булавок, зон и сил в файле: число, которое видит человек, рядом с номером.

/// Пары «номер, подпись». Записаны только разошедшиеся: до версии 51 подписью был сам номер. Не словарь: в содержимом клипа
/// serde не прочёл бы ключи-числа.
pub type LabelsFile = Vec<(u64, u64)>;

pub(super) fn labels_file(labelled: impl Iterator<Item = (u64, u64)>) -> LabelsFile {
    labelled.filter(|(number, label)| number != label).collect()
}

pub(super) fn label_of(number: u64, labels: &LabelsFile) -> u64 {
    let known = labels.iter().find(|(known, _)| *known == number);
    known.map_or(number, |(_, label)| *label)
}
