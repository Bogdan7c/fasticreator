//! Числа, которые видеокарта ещё считает.
use crate::error::Result;
use gpu::{Download, Gpu, Submission};

/// Как прочесть ответ из байтов.
type Reader<T> = Box<dyn Fn(&[u8]) -> T + Send>;

/// Ответ придёт через кадр-другой. Поток окна спрашивает и никогда не ждёт.
pub struct Pending<T> {
    gpu: Gpu,
    numbers: Download,
    submission: Submission,
    read: Reader<T>,
}

impl<T> Pending<T> {
    pub(super) fn new(
        gpu: Gpu,
        numbers: Download,
        submission: Submission,
        read: impl Fn(&[u8]) -> T + Send + 'static,
    ) -> Self {
        Self {
            gpu,
            numbers,
            submission,
            read: Box::new(read),
        }
    }

    /// `None` — видеокарта ещё не дошла.
    pub fn poll(&self) -> Result<Option<T>> {
        let bytes = self.numbers.read_if_ready(&self.gpu, self.submission)?;
        Ok(bytes.map(|bytes| (self.read)(bytes)))
    }
}

/// Число номер `place`; за концом данных — ноль.
pub(super) fn number<T>(bytes: &[u8], place: usize, read: impl Fn([u8; 4]) -> T) -> T {
    let (numbers, _) = bytes.as_chunks::<4>();
    read(numbers.get(place).copied().unwrap_or_default())
}
