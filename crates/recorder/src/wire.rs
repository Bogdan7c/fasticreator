//! Числа и строки журнала байтами. Маленькие числа занимают один байт: соседние записи отличаются мало, и
//! хранятся разности.
use std::fmt;

const MORE: u8 = 0x80;

pub(crate) fn put_number(to: &mut Vec<u8>, mut number: u64) {
    while number >= u64::from(MORE) {
        to.push(number as u8 | MORE);
        number >>= 7;
    }
    to.push(number as u8);
}

/// Число со знаком: у близких к нулю в обе стороны запись короткая.
pub(crate) fn put_signed(to: &mut Vec<u8>, number: i64) {
    put_number(to, ((number << 1) ^ (number >> 63)) as u64);
}

pub(crate) fn put_length(to: &mut Vec<u8>, length: usize) {
    put_number(to, length as u64);
}

pub(crate) fn put_text(to: &mut Vec<u8>, text: &str) {
    put_length(to, text.len());
    to.extend_from_slice(text.as_bytes());
}

/// Байты не складываются в то, что здесь должно быть. Контрольная сумма при этом сошлась, поэтому такое
/// значит чужую версию или ошибку в программе, а не порчу файла.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Malformed(pub &'static str);

impl fmt::Display for Malformed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "непонятное содержимое блока: {}", self.0)
    }
}

/// Читает байты по порядку. Доверия к ним нет: длины сверяются с остатком до выделения памяти.
pub(crate) struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn byte(&mut self) -> Result<u8, Malformed> {
        let (first, rest) = self
            .0
            .split_first()
            .ok_or(Malformed("конец раньше времени"))?;
        self.0 = rest;
        Ok(*first)
    }

    pub fn number(&mut self) -> Result<u64, Malformed> {
        let mut number = 0;
        for shift in (0..u64::BITS).step_by(7) {
            let byte = self.byte()?;
            let bits = u64::from(byte & !MORE);
            if bits << shift >> shift != bits {
                break;
            }
            number |= bits << shift;
            if byte & MORE == 0 {
                return Ok(number);
            }
        }
        Err(Malformed("число длиннее 64 бит"))
    }

    pub fn signed(&mut self) -> Result<i64, Malformed> {
        let folded = self.number()?;
        Ok((folded >> 1) as i64 ^ -((folded & 1) as i64))
    }

    pub fn small<Small: TryFrom<u64>>(&mut self) -> Result<Small, Malformed> {
        Small::try_from(self.number()?).map_err(|_| Malformed("число больше положенного"))
    }

    /// Сколько дальше одинаковых частей. Каждая занимает хотя бы байт, поэтому больше остатка их не бывает.
    pub fn length(&mut self) -> Result<usize, Malformed> {
        let length = self.small::<usize>()?;
        if length > self.0.len() {
            return Err(Malformed("частей больше, чем байт"));
        }
        Ok(length)
    }

    pub fn text(&mut self) -> Result<&'a str, Malformed> {
        let length = self.length()?;
        let (text, rest) = self.0.split_at(length);
        self.0 = rest;
        std::str::from_utf8(text).map_err(|_| Malformed("строка не в UTF-8"))
    }

    /// Столько частей подряд, сколько сказано перед ними.
    pub fn list<Part>(
        &mut self,
        mut part: impl FnMut(&mut Self) -> Result<Part, Malformed>,
    ) -> Result<Vec<Part>, Malformed> {
        let length = self.length()?;
        (0..length).map(|_| part(self)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_comes_back_and_garbage_never_panics() {
        let edges = [0, 1, 127, 128, 300, i64::MAX as u64, u64::MAX - 1, u64::MAX];
        for number in edges {
            let mut bytes = Vec::new();
            put_number(&mut bytes, number);
            put_signed(&mut bytes, number as i64);
            let mut input = Input::new(&bytes);
            assert_eq!(input.number(), Ok(number));
            assert_eq!(input.signed(), Ok(number as i64));
            assert!(input.is_empty());
        }
        assert!(Input::new(&[0xff; 12]).number().is_err());
        assert!(Input::new(&[0x80]).number().is_err());
        assert!(
            Input::new(&[200, 1, b'a']).text().is_err(),
            "обещано 200 байт"
        );
    }
}
