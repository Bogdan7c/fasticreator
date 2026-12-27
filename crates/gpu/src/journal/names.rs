//! Имена проходов. В записи стоит номер: эффект мог назвать человек, и его словам в журнале не место. Расшифровку
//! номера выдают отдельно, и это содержимое: кому она положена, решают права.
use std::{
    collections::BTreeMap,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicI64, Ordering},
    },
};

/// Больше разных имён не запоминается: их ровно столько, сколько видов проходов. Предел памяти на случай, если
/// кто-то начнёт подписывать каждый проход по-своему; у остальных останется номер без расшифровки.
const MOST_NAMES: usize = 1024;
/// Дальше стольких мест подряд имя не ищут, чтобы переполненный список не стоил времени.
const MOST_STEPS: usize = 16;

const VACANT: i64 = 0;

/// Номера уже записанных имён. Без замка: сюда смотрит каждый проход.
static KNOWN: [AtomicI64; MOST_NAMES] = [const { AtomicI64::new(VACANT) }; MOST_NAMES];
static TEXTS: Mutex<BTreeMap<i64, String>> = Mutex::new(BTreeMap::new());

/// Что значит номер прохода в записях.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassName {
    pub pass: i64,
    /// Содержимое: сюда попадает имя файла эффекта, который сделал человек.
    pub content: String,
}

/// Расшифровка всех номеров, которые успели встретиться. Отдавать её наружу можно только тому, кому положено
/// содержимое проекта.
pub fn pass_names() -> Vec<PassName> {
    let texts = TEXTS.lock().unwrap_or_else(PoisonError::into_inner);
    let names = texts.iter().map(|(pass, content)| PassName {
        pass: *pass,
        content: content.clone(),
    });
    names.collect()
}

/// Номер имени. Один и тот же во всех запусках и на всех машинах, поэтому записи разных дней сравнимы.
pub(crate) fn pass_number(label: &str) -> i64 {
    let number = hashed(label);
    let start = number as usize % MOST_NAMES;
    for step in 0..MOST_STEPS {
        let place = &KNOWN[(start + step) % MOST_NAMES];
        match place.load(Ordering::Relaxed) {
            known if known == number => return number,
            VACANT => {
                let taken =
                    place.compare_exchange(VACANT, number, Ordering::Relaxed, Ordering::Relaxed);
                match taken {
                    Ok(_) => {
                        remember(number, label);
                        return number;
                    }
                    Err(known) if known == number => return number,
                    Err(_) => {}
                }
            }
            _ => {}
        }
    }
    number
}

/// Случается один раз на имя.
#[cold]
fn remember(number: i64, label: &str) {
    let mut texts = TEXTS.lock().unwrap_or_else(PoisonError::into_inner);
    texts.insert(number, label.to_owned());
}

/// FNV-1a. Старшие разряды срезаны: ответы читают и программы, у которых целые точны только до 2⁵³.
const fn hashed(label: &str) -> i64 {
    const PRIME: u64 = 0x100_0000_01b3;
    const KEPT: u64 = (1 << 52) - 1;
    let bytes = label.as_bytes();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut index = 0;
    while index < bytes.len() {
        hash = (hash ^ bytes[index] as u64).wrapping_mul(PRIME);
        index += 1;
    }
    let kept = (hash & KEPT) as i64;
    // Ноль занят: он значит «место свободно».
    if kept == VACANT { 1 } else { kept }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_remembered_once_and_its_number_never_changes() {
        let number = pass_number("Имя из проверки");
        assert_eq!(pass_number("Имя из проверки"), number);
        assert_ne!(pass_number("Другое имя из проверки"), number);
        let known = pass_names();
        let mine = known.iter().filter(|name| name.pass == number);
        let mine: Vec<_> = mine.map(|name| name.content.as_str()).collect();
        assert_eq!(mine, ["Имя из проверки"]);
        // Записи прошлых запусков читают по этим номерам.
        assert_eq!(hashed("Blur"), 0x3_bca7_c169_1718);
    }
}
