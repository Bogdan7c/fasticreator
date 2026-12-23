//! Файл весов в том виде, в каком их сохраняет PyTorch: архив, где числа лежат как есть, а какие
//! из них чьи, рассказывает запись «pickle».
//!
//! Обычно такую запись исполняют, и чужой файл может запустить что угодно. Здесь её только
//! читают: известны лишь команды, из которых складываются словари, списки и числа, а любое
//! незнакомое имя или команда — отказ.
use crate::error::{NeuralError, Result};
use safetensors::Dtype;
use std::{collections::HashMap, ops::Range};

/// Числа одного массива внутри файла.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stored {
    pub(crate) shape: Vec<usize>,
    pub(crate) dtype: Dtype,
    pub(crate) bytes: Range<usize>,
}

/// Имя раздела файла, где лежат сами веса. Рядом бывают настройки сети.
const WEIGHTS: &str = "model";

/// Похож ли файл на такой архив.
pub(crate) fn is_checkpoint(file: &[u8]) -> bool {
    file.starts_with(b"PK\x03\x04")
}

/// Находит в файле все массивы весов.
pub(crate) fn read(file: &[u8]) -> Result<HashMap<String, Stored>> {
    let entries = entries(file)?;
    let (record, range) = entries
        .iter()
        .find(|(name, _)| name.ends_with("/data.pkl"))
        .ok_or_else(|| fault("в архиве нет описания"))?;
    // Все записи лежат в одной папке, имя у неё любое.
    let folder = record.trim_end_matches("data.pkl");
    let Value::Dictionary(whole) = Reader::new(&file[range.clone()]).read()? else {
        return Err(fault("описание — не словарь"));
    };
    let section = whole.iter().find_map(|(key, value)| match (key, value) {
        (Value::Text(key), Value::Dictionary(section)) if key == WEIGHTS => Some(section),
        _ => None,
    });
    let mut arrays = HashMap::new();
    for (name, value) in section.unwrap_or(&whole) {
        if let (Value::Text(name), Value::Array(array)) = (name, value) {
            arrays.insert(name.clone(), place(&entries, folder, name, array)?);
        }
    }
    Ok(arrays)
}

fn place(
    entries: &HashMap<String, Range<usize>>,
    folder: &str,
    name: &str,
    array: &Array,
) -> Result<Stored> {
    let part = format!("{folder}data/{}", array.part);
    let whole = entries
        .get(&part)
        .ok_or_else(|| fault(&format!("{name}: нет записи {part}")))?;
    let size = array.dtype.bitsize() / 8;
    let place = array
        .shape
        .iter()
        .try_fold(size, |all, side| all.checked_mul(*side));
    let first = array.first.checked_mul(size);
    let bytes = first.zip(place).and_then(|(first, length)| {
        let start = whole.start.checked_add(first)?;
        let end = start.checked_add(length)?;
        (end <= whole.end).then_some(start..end)
    });
    Ok(Stored {
        shape: array.shape.clone(),
        dtype: array.dtype,
        bytes: bytes.ok_or_else(|| fault(&format!("{name}: числа выходят за край записи")))?,
    })
}

/// Записи архива и где лежат их байты. Сжатых здесь не бывает: числа читают прямо с диска.
fn entries(file: &[u8]) -> Result<HashMap<String, Range<usize>>> {
    /// Конец архива: подпись и короткий хвост с необязательной заметкой.
    const END: &[u8] = b"PK\x05\x06";
    const END_SIZE: usize = 22;
    const ENTRY: &[u8] = b"PK\x01\x02";
    const ENTRY_SIZE: usize = 46;
    const LOCAL_SIZE: usize = 30;
    let broken = || fault("архив испорчен");
    let tail = file.len().saturating_sub(END_SIZE + usize::from(u16::MAX));
    let end = file[tail..]
        .windows(END.len())
        .rposition(|bytes| bytes == END)
        .ok_or_else(broken)?
        + tail;
    let count = number(file, end + 10, 2)?;
    let mut at = number(file, end + 16, 4)?;
    let mut entries = HashMap::with_capacity(count);
    for _ in 0..count {
        if file.get(at..at + ENTRY.len()) != Some(ENTRY) {
            return Err(broken());
        }
        let field = |offset, size| number(file, at + offset, size);
        let (method, packed, size) = (field(10, 2)?, field(20, 4)?, field(24, 4)?);
        let (name, extra, note) = (field(28, 2)?, field(30, 2)?, field(32, 2)?);
        let local = field(42, 4)?;
        // Больше четырёх гигабайт размеры лежат иначе; столько ни одна наша модель не весит.
        if method != 0 || packed != size || local == u32::MAX as usize {
            return Err(fault("записи архива сжаты или слишком велики"));
        }
        let title = file.get(at + ENTRY_SIZE..at + ENTRY_SIZE + name);
        let title = title.and_then(|title| std::str::from_utf8(title).ok());
        // Перед самими байтами запись повторяет имя, а её добавка бывает другой длины.
        let start =
            local + LOCAL_SIZE + number(file, local + 26, 2)? + number(file, local + 28, 2)?;
        if start + size > file.len() {
            return Err(broken());
        }
        entries.insert(title.ok_or_else(broken)?.to_owned(), start..start + size);
        at += ENTRY_SIZE + name + extra + note;
    }
    Ok(entries)
}

/// Число из `size` байт, младшие вперёд.
fn number(file: &[u8], at: usize, size: usize) -> Result<usize> {
    let bytes = at.checked_add(size).and_then(|end| file.get(at..end));
    let bytes = bytes.ok_or_else(|| fault("файл обрывается"))?;
    let join = |number: usize, byte: &u8| number << 8 | usize::from(*byte);
    Ok(bytes.iter().rev().fold(0, join))
}

/// То, что складывают команды записи.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Text(String),
    Whole(i64),
    /// Кортеж или список: различать их незачем.
    Several(Vec<Value>),
    Dictionary(Vec<(Value, Value)>),
    /// Знакомое имя из PyTorch.
    Known(Known),
    /// Числа одной записи архива.
    Part(Dtype, String),
    Array(Array),
    /// Дробь, да, нет или ничего: весам они не нужны.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Known {
    /// Пустой словарь, который помнит порядок.
    Ordered,
    /// Собрать массив из записи архива.
    Rebuild,
    /// Вид чисел.
    Numbers(Dtype),
}

#[derive(Clone, Debug, PartialEq)]
struct Array {
    dtype: Dtype,
    part: String,
    /// С какого числа записи начинается.
    first: usize,
    shape: Vec<usize>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    stack: Vec<Value>,
    /// Где начинаются ещё не собранные кортежи, списки и словари.
    marks: Vec<usize>,
    memory: HashMap<usize, Value>,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            at: 0,
            stack: Vec::new(),
            marks: Vec::new(),
            memory: HashMap::new(),
        }
    }

    fn read(mut self) -> Result<Value> {
        while self.step()? {}
        self.pop()
    }

    /// Исполняет одну команду. `false` — запись закончилась.
    fn step(&mut self) -> Result<bool> {
        match self.number(1)? as u8 {
            b'.' => return Ok(false),
            // Номер версии записи.
            0x80 => {
                self.number(1)?;
            }
            b'(' => self.marks.push(self.stack.len()),
            b'}' => self.stack.push(Value::Dictionary(Vec::new())),
            b']' | b')' => self.stack.push(Value::Several(Vec::new())),
            b'X' => {
                let size = self.number(4)?;
                let text = std::str::from_utf8(self.take(size)?);
                let text = text.map_err(|_| fault("в описании не текст"))?.to_owned();
                self.stack.push(Value::Text(text));
            }
            b'J' => {
                let whole = self.number(4)? as u32;
                self.stack
                    .push(Value::Whole(i64::from(whole.cast_signed())));
            }
            b'K' => self.whole(1)?,
            b'M' => self.whole(2)?,
            b'G' => {
                self.take(8)?;
                self.stack.push(Value::Other);
            }
            b'N' | 0x88 | 0x89 => self.stack.push(Value::Other),
            b'q' => self.remember(1)?,
            b'r' => self.remember(4)?,
            b'h' => self.recall(1)?,
            b'j' => self.recall(4)?,
            0x85 => self.gather(1)?,
            0x86 => self.gather(2)?,
            0x87 => self.gather(3)?,
            b't' => {
                let several = self.since_mark()?;
                self.stack.push(Value::Several(several));
            }
            b'e' => {
                let more = self.since_mark()?;
                match self.stack.last_mut() {
                    Some(Value::Several(list)) => list.extend(more),
                    _ => return Err(fault("пополняется не список")),
                }
            }
            b's' => {
                let value = self.pop()?;
                let key = self.pop()?;
                self.insert(vec![key, value])?;
            }
            b'u' => {
                let pairs = self.since_mark()?;
                self.insert(pairs)?;
            }
            b'c' => {
                let (module, name) = (self.line()?, self.line()?);
                self.stack.push(Value::Known(known(module, name)?));
            }
            b'Q' => {
                let part = self.pop()?;
                self.stack.push(part_of_archive(part)?);
            }
            b'R' => {
                let given = self.pop()?;
                let rule = self.pop()?;
                self.stack.push(build(&rule, given)?);
            }
            // Добавка к только что собранному: у словаря весов это номера версий слоёв.
            b'b' => {
                self.pop()?;
            }
            other => return Err(fault(&format!("незнакомая команда {other:#04x}"))),
        }
        Ok(true)
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(size);
        let bytes = end.and_then(|end| self.bytes.get(self.at..end));
        let bytes = bytes.ok_or_else(|| fault("описание обрывается"))?;
        self.at += size;
        Ok(bytes)
    }

    fn number(&mut self, size: usize) -> Result<usize> {
        self.take(size).and_then(|bytes| number(bytes, 0, size))
    }

    fn line(&mut self) -> Result<&'a str> {
        let rest = &self.bytes[self.at..];
        let size = rest.iter().position(|byte| *byte == b'\n');
        let line = self.take(size.ok_or_else(|| fault("имя обрывается"))?)?;
        self.take(1)?;
        std::str::from_utf8(line).map_err(|_| fault("имя — не текст"))
    }

    fn whole(&mut self, size: usize) -> Result<()> {
        let whole = self.number(size)? as i64;
        self.stack.push(Value::Whole(whole));
        Ok(())
    }

    fn pop(&mut self) -> Result<Value> {
        self.stack.pop().ok_or_else(|| fault("не хватает значений"))
    }

    fn since_mark(&mut self) -> Result<Vec<Value>> {
        let mark = self.marks.pop().filter(|mark| *mark <= self.stack.len());
        let mark = mark.ok_or_else(|| fault("нет начала списка"))?;
        Ok(self.stack.split_off(mark))
    }

    fn gather(&mut self, count: usize) -> Result<()> {
        let first = self.stack.len().checked_sub(count);
        let first = first.ok_or_else(|| fault("не хватает значений"))?;
        let several = self.stack.split_off(first);
        self.stack.push(Value::Several(several));
        Ok(())
    }

    fn insert(&mut self, pairs: Vec<Value>) -> Result<()> {
        let Some(Value::Dictionary(dictionary)) = self.stack.last_mut() else {
            return Err(fault("пополняется не словарь"));
        };
        let mut pairs = pairs.into_iter();
        while let Some(key) = pairs.next() {
            let value = pairs.next().ok_or_else(|| fault("ключ без значения"))?;
            dictionary.push((key, value));
        }
        Ok(())
    }

    /// Запоминают то, на что запись потом сошлётся. Словари и списки к этому времени ещё пусты,
    /// и ссылка увидела бы их пустыми, но на них в файлах весов не ссылаются.
    fn remember(&mut self, size: usize) -> Result<()> {
        let key = self.number(size)?;
        let value = self.stack.last().cloned();
        let value = value.ok_or_else(|| fault("нечего запоминать"))?;
        self.memory.insert(key, value);
        Ok(())
    }

    fn recall(&mut self, size: usize) -> Result<()> {
        let key = self.number(size)?;
        let value = self.memory.get(&key).cloned();
        self.stack
            .push(value.ok_or_else(|| fault("ссылка в никуда"))?);
        Ok(())
    }
}

fn known(module: &str, name: &str) -> Result<Known> {
    match (module, name) {
        ("collections", "OrderedDict") => Ok(Known::Ordered),
        ("torch._utils", "_rebuild_tensor_v2") => Ok(Known::Rebuild),
        ("torch", "FloatStorage") => Ok(Known::Numbers(Dtype::F32)),
        ("torch", "HalfStorage") => Ok(Known::Numbers(Dtype::F16)),
        ("torch", "LongStorage") => Ok(Known::Numbers(Dtype::I64)),
        _ => Err(fault(&format!("незнакомое имя {module}.{name}"))),
    }
}

/// Ссылка на запись архива: слово «storage», вид чисел, имя записи, устройство и сколько чисел.
fn part_of_archive(value: Value) -> Result<Value> {
    if let Value::Several(parts) = &value
        && let [
            _,
            Value::Known(Known::Numbers(dtype)),
            Value::Text(part),
            ..,
        ] = &parts[..]
    {
        return Ok(Value::Part(*dtype, part.clone()));
    }
    Err(fault("ссылка на числа непонятна"))
}

fn build(rule: &Value, given: Value) -> Result<Value> {
    let Value::Several(given) = given else {
        return Err(fault("сборка без значений"));
    };
    match (rule, &given[..]) {
        (Value::Known(Known::Ordered), []) => Ok(Value::Dictionary(Vec::new())),
        (
            Value::Known(Known::Rebuild),
            [
                Value::Part(dtype, part),
                first,
                Value::Several(shape),
                Value::Several(strides),
                ..,
            ],
        ) => {
            let (shape, strides) = (sizes(shape)?, sizes(strides)?);
            if !is_solid(&shape, &strides) {
                return Err(fault("числа массива лежат не подряд"));
            }
            Ok(Value::Array(Array {
                dtype: *dtype,
                part: part.clone(),
                first: size(first)?,
                shape,
            }))
        }
        _ => Err(fault("собирается что-то незнакомое")),
    }
}

fn size(value: &Value) -> Result<usize> {
    match value {
        Value::Whole(whole) => usize::try_from(*whole).ok(),
        _ => None,
    }
    .ok_or_else(|| fault("размер — не число"))
}

fn sizes(values: &[Value]) -> Result<Vec<usize>> {
    values.iter().map(size).collect()
}

/// Числа идут подряд, последняя ось самая быстрая. Шаг оси в одно место ни на что не влияет.
fn is_solid(shape: &[usize], strides: &[usize]) -> bool {
    let mut expected = 1;
    shape.len() == strides.len()
        && shape.iter().zip(strides).rev().all(|(side, stride)| {
            let fits = *side == 1 || *stride == expected;
            expected *= side;
            fits
        })
}

fn fault(reason: &str) -> NeuralError {
    NeuralError::Weights(format!("файл PyTorch: {reason}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn describe(record: &[u8]) -> Result<Value> {
        Reader::new(record).read()
    }

    #[test]
    fn dictionaries_of_numbers_are_read() {
        let value =
            describe(b"\x80\x02}q\x00(X\x01\x00\x00\x00aK\x05X\x01\x00\x00\x00bM\x01\x02u.");
        let text = |text: &str| Value::Text(text.into());
        let expected = vec![(text("a"), Value::Whole(5)), (text("b"), Value::Whole(513))];
        assert_eq!(value.unwrap(), Value::Dictionary(expected));
    }

    #[test]
    fn a_record_that_wants_to_run_something_is_refused() {
        // Обычная ловушка: «позови os.system с этой строкой».
        let trap = b"\x80\x02cos\nsystem\nX\x04\x00\x00\x00echo\x85R.";
        assert!(
            describe(trap)
                .unwrap_err()
                .to_string()
                .contains("os.system")
        );
        assert!(describe(b"\x80\x02\x93.").is_err());
    }

    #[test]
    fn a_broken_record_is_an_error_and_not_a_crash() {
        for record in [
            &b""[..],
            b".",
            b"\x80",
            b"X\xff\xff\xff\xff",
            b"u.",
            b"\x86.",
            b"h\x07.",
        ] {
            assert!(describe(record).is_err(), "{record:?}");
        }
        assert!(read(b"PK\x03\x04").is_err());
        assert!(read(&[b"PK\x05\x06".as_slice(), &[0xff; 18]].concat()).is_err());
    }

    #[test]
    fn numbers_out_of_order_are_noticed() {
        assert!(is_solid(&[2, 3], &[3, 1]) && is_solid(&[1, 3], &[77, 1]) && is_solid(&[], &[]));
        assert!(!is_solid(&[2, 3], &[1, 2]) && !is_solid(&[2, 3], &[3]));
    }
}
