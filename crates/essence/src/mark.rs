//! Короткое число, по которому одно содержимое отличают от другого.
use crate::{Essence, Words};

/// Считает число по байтам (SipHash-1-3). Стандартная библиотека умеет то же, но обещает ответ только до следующей своей версии, а это число лежит в файлах у людей и должно значить одно и то же
/// всегда.
pub struct Mark {
    state: [u64; 4],
    /// Байты, которых пока не хватило на целое слово.
    rest: u64,
    written: u64,
}

impl Default for Mark {
    fn default() -> Self {
        Self {
            state: [
                0x736f_6d65_7073_6575,
                0x646f_7261_6e64_6f6d,
                0x6c79_6765_6e65_7261,
                0x7465_6462_7974_6573,
            ],
            rest: 0,
            written: 0,
        }
    }
}

impl Mark {
    pub fn write(&mut self, bytes: &[u8]) {
        // Записи шагов длинные, поэтому байты берут по восемь, а по одному — только до целого слова и после последнего.
        let (start, rest) = bytes.split_at(bytes.len().min(self.to_whole_word()));
        start.iter().for_each(|byte| self.push(*byte));
        let (words, end) = rest.as_chunks();
        for word in words {
            self.take(u64::from_le_bytes(*word));
            self.written += 8;
        }
        end.iter().for_each(|byte| self.push(*byte));
    }

    const fn to_whole_word(&self) -> usize {
        ((8 - self.written % 8) % 8) as usize
    }

    fn push(&mut self, byte: u8) {
        self.rest |= u64::from(byte) << (self.written % 8 * 8);
        self.written += 1;
        if self.written.is_multiple_of(8) {
            let word = std::mem::take(&mut self.rest);
            self.take(word);
        }
    }

    /// Дописывает слова этого предмета.
    pub fn tell(&mut self, told: &(impl Essence + ?Sized)) {
        let mut sink = |word: &str| self.write(word.as_bytes());
        told.tell(&mut Words::new(&mut sink));
        // Граница: иначе «1» и «23» подряд читались бы как «12» и «3».
        self.write(b";");
    }

    pub fn number(mut self) -> u64 {
        let length = self.written << 56;
        self.take(length | self.rest);
        self.state[2] ^= 0xff;
        for _ in 0..3 {
            self.round();
        }
        self.state.into_iter().fold(0, |all, part| all ^ part)
    }

    fn take(&mut self, word: u64) {
        self.state[3] ^= word;
        self.round();
        self.state[0] ^= word;
    }

    const fn round(&mut self) {
        let [mut a, mut b, mut c, mut d] = self.state;
        a = a.wrapping_add(b);
        b = b.rotate_left(13) ^ a;
        a = a.rotate_left(32);
        c = c.wrapping_add(d);
        d = d.rotate_left(16) ^ c;
        a = a.wrapping_add(d);
        d = d.rotate_left(21) ^ a;
        c = c.wrapping_add(b);
        b = b.rotate_left(17) ^ c;
        c = c.rotate_left(32);
        self.state = [a, b, c, d];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number_of(bytes: &[u8]) -> u64 {
        let mut mark = Mark::default();
        mark.write(bytes);
        mark.number()
    }

    /// Эти числа менять нельзя: по ним находят файлы, которые уже лежат у людей.
    #[test]
    fn the_numbers_never_change() {
        assert_eq!(number_of(b""), 0xd1fb_a762_150c_532c);
        assert_eq!(number_of(b"fall"), 0x853f_581f_4694_8cad);
        assert_eq!(number_of(&[7; 100]), 0xbe35_0e81_1e51_a0c2);
    }

    /// Порциями или разом — число одно.
    #[test]
    fn portions_do_not_matter() {
        let bytes: Vec<u8> = (0..=255).collect();
        for portion in [1, 3, 8, 13, 200] {
            let mut mark = Mark::default();
            bytes.chunks(portion).for_each(|part| mark.write(part));
            assert_eq!(mark.number(), number_of(&bytes), "{portion}");
        }
    }

    #[test]
    fn neighbours_do_not_run_together() {
        let mark_of = |numbers: [u32; 2]| {
            let mut mark = Mark::default();
            numbers.iter().for_each(|number| mark.tell(number));
            mark.number()
        };
        assert_ne!(mark_of([1, 23]), mark_of([12, 3]));
    }
}
