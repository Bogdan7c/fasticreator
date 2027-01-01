//! Заголовок WAV с одним каналом. По нему файл открывает любая программа, и он же говорит, сколько в файле звука.
pub(super) const SAMPLE_BYTES: u32 = size_of::<f32>() as u32;
/// Код «числа с плавающей точкой»: слишком громкий голос не обрезается.
const FLOAT_FORMAT: u16 = 3;
pub(super) const HEADER_BYTES: u32 = 56;
const RATE_AT: usize = 24;
/// Размеры в заголовке 32-битные; у одного канала 48 кГц это больше шести часов.
pub(super) const LARGEST_SAMPLES: u64 = ((u32::MAX - HEADER_BYTES) / SAMPLE_BYTES) as u64;

pub(super) fn header(sample_rate: u32, samples: u64) -> Vec<u8> {
    let samples = samples.min(LARGEST_SAMPLES) as u32;
    let sound_bytes = samples * SAMPLE_BYTES;
    let mut header = Vec::with_capacity(HEADER_BYTES as usize);
    header.extend(b"RIFF");
    // Размер всего после этого поля.
    header.extend((HEADER_BYTES - 8 + sound_bytes).to_le_bytes());
    header.extend(b"WAVEfmt ");
    header.extend(16u32.to_le_bytes()); // размер описания звука
    header.extend(FLOAT_FORMAT.to_le_bytes());
    header.extend(1u16.to_le_bytes()); // каналов
    header.extend(sample_rate.to_le_bytes());
    header.extend((sample_rate * SAMPLE_BYTES).to_le_bytes()); // байт в секунде
    header.extend((SAMPLE_BYTES as u16).to_le_bytes()); // байт в отсчёте всех каналов
    header.extend((SAMPLE_BYTES as u16 * 8).to_le_bytes()); // бит в отсчёте
    // Для звука с плавающей точкой число отсчётов пишется отдельно.
    header.extend(b"fact");
    header.extend(4u32.to_le_bytes());
    header.extend(samples.to_le_bytes());
    header.extend(b"data");
    header.extend(sound_bytes.to_le_bytes());
    header
}

/// Начало каждого нашего файла, пока частота звука ещё неизвестна. По нему пустую запись отличают от чужого файла с похожим именем.
pub(super) fn mark() -> Vec<u8> {
    let mut mark = header(0, 0);
    mark.truncate(RATE_AT);
    mark
}

/// Остальной заголовок пустого файла: он идёт сразу за приметой.
pub(super) fn after_mark(sample_rate: u32) -> Vec<u8> {
    header(sample_rate, 0).split_off(RATE_AT)
}

/// Наш ли это файл, даже если дальше приметы в нём ничего нет.
pub(super) fn is_marked(found: &[u8]) -> bool {
    found.len() >= RATE_AT && begins_as_ours(found)
}

/// Нет ли в этом начале чужого. От обрезанного файла остаётся и неполная примета, и совсем ничего.
pub(super) fn begins_as_ours(found: &[u8]) -> bool {
    let is_size = |at: usize| (4..8).contains(&at);
    let mark = mark();
    let mut pairs = mark.iter().zip(found).enumerate();
    pairs.all(|(at, (own, found))| is_size(at) || own == found)
}

/// Частота звука, если заголовок писали мы. Размерам в нём не верят: запись могла оборваться, пока их меняли.
pub(super) fn rate_in(found: &[u8]) -> Option<u32> {
    let rate = found.get(RATE_AT..RATE_AT + 4)?;
    let rate = u32::from_le_bytes(rate.try_into().ok()?);
    if rate == 0 || rate > u32::MAX / SAMPLE_BYTES {
        return None;
    }
    let own = header(rate, 0);
    // Размер всего файла, число отсчётов и размер звука.
    let is_size = |at: usize| (4..8).contains(&at) || (44..48).contains(&at) || at >= 52;
    let mut pairs = own.iter().zip(found).enumerate();
    let is_own =
        found.len() >= own.len() && pairs.all(|(at, (own, found))| is_size(at) || own == found);
    is_own.then_some(rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_ours_from_its_first_bytes() {
        let whole = [mark(), after_mark(48_000)].concat();
        assert_eq!(whole, header(48_000, 0));
        assert!(is_marked(&whole) && is_marked(&mark()));
        assert!(!is_marked(&whole[..RATE_AT - 1]) && !is_marked(&[]));
        // Чужой WAV: звук целыми числами.
        let mut other = mark();
        other[20] = 1;
        assert!(!is_marked(&other));
    }

    #[test]
    fn a_header_is_recognised_whatever_sizes_it_promises() {
        let mut known = header(44_100, 7);
        assert_eq!(known.len(), HEADER_BYTES as usize);
        assert_eq!(rate_in(&known), Some(44_100));
        for at in [4, 5, 44, 47, 52, 55] {
            known[at] = 0xee;
        }
        assert_eq!(rate_in(&known), Some(44_100));
        assert_eq!(rate_in(&known[..40]), None);
        known[20] = 1;
        assert_eq!(rate_in(&known), None, "другой вид звука");
        assert_eq!(rate_in(&[0; 56]), None);
    }
}
