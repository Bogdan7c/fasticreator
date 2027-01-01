//! Запись слов. Она однозначна: разные монтажи одинаковой строкой не запишешь, потому что у каждого значения есть имя, у списка — границы, а кавычка внутри строки помечена.
use crate::Essence;
use std::fmt::{self, Display, Write as _};

/// Принимает слова одно за другим и отдаёт их дальше, не собирая в строку: монтаж бывает большим, а нужен от него один отпечаток.
pub struct Words<'a> {
    sink: &'a mut dyn FnMut(&str),
    /// Перед следующим словом нужна запятая.
    is_next: bool,
}

/// Числа пишет стандартная библиотека, а ей нужно, куда писать.
struct Pen<'a>(&'a mut dyn FnMut(&str));

impl fmt::Write for Pen<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        (self.0)(text);
        Ok(())
    }
}

impl<'a> Words<'a> {
    pub fn new(sink: &'a mut dyn FnMut(&str)) -> Self {
        Self {
            sink,
            is_next: false,
        }
    }

    /// Слово как есть: имя варианта или уже готовый отпечаток.
    pub fn word(&mut self, word: &str) {
        (self.sink)(word);
    }

    /// Число или то, что пишут без кавычек. Дробное — самой короткой записью, по которой его восстановят до последнего знака.
    pub fn plain(&mut self, value: impl Display) {
        // Записать в `Pen` можно всегда: он ни на что не жалуется.
        let _ = write!(Pen(self.sink), "{value}");
    }

    /// Чужой текст. Что в нём ни написано, за слова самого отпечатка он не сойдёт.
    pub fn text(&mut self, text: &str) {
        self.word("\"");
        for part in text.split_inclusive(['"', '\\']) {
            let plain = part.trim_end_matches(['"', '\\']);
            self.word(plain);
            if let Some(mark) = part[plain.len()..].chars().next() {
                self.word("\\");
                self.word(mark.encode_utf8(&mut [0; 4]));
            }
        }
        self.word("\"");
    }

    /// Много чисел подряд: таблица цвета, клетки маски.
    pub fn bytes(&mut self, bytes: impl IntoIterator<Item = u8>) {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        self.word("#");
        for byte in bytes {
            let pair = [byte >> 4, byte & 15].map(|digit| DIGITS[usize::from(digit)]);
            self.word(str::from_utf8(&pair).unwrap_or_default());
        }
    }

    /// Начало предмета с именованными полями.
    pub fn open(&mut self) {
        self.word("{");
        self.is_next = false;
    }

    pub fn close(&mut self) {
        self.word("}");
        self.is_next = true;
    }

    pub fn field(&mut self, name: &str, value: &(impl Essence + ?Sized)) {
        if value.is_absent() {
            return;
        }
        self.comma();
        self.word(name);
        self.word(":");
        value.tell(self);
        self.is_next = true;
    }

    /// Начало безымянных значений варианта.
    pub fn start_parts(&mut self) {
        self.word("(");
        self.is_next = false;
    }

    pub fn end_parts(&mut self) {
        self.word(")");
        self.is_next = true;
    }

    /// Ещё одно значение подряд. Место в списке само что-то значит, поэтому здесь пишут и о пустом.
    pub fn part(&mut self, value: &(impl Essence + ?Sized)) {
        self.comma();
        value.tell(self);
        self.is_next = true;
    }

    pub fn list<'v, V: Essence + ?Sized + 'v>(&mut self, values: impl IntoIterator<Item = &'v V>) {
        self.word("[");
        self.is_next = false;
        for value in values {
            self.part(value);
        }
        self.word("]");
        self.is_next = true;
    }

    pub fn map<'v, K: Essence + 'v, V: Essence + 'v>(
        &mut self,
        entries: impl IntoIterator<Item = (&'v K, &'v V)>,
    ) {
        self.word("[");
        self.is_next = false;
        for (key, value) in entries {
            self.part(key);
            self.word("=");
            value.tell(self);
            self.is_next = true;
        }
        self.word("]");
        self.is_next = true;
    }

    fn comma(&mut self) {
        if std::mem::take(&mut self.is_next) {
            self.word(",");
        }
    }
}
