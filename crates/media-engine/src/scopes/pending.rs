//! Числа, которые видеокарта ещё считает.
use crate::error::Result;
use gpu::{Download, Gpu, Submission};

/// Спрашивает видеокарту и читает ответ, если он готов.
type Question<T> = Box<dyn Fn() -> Result<Option<T>> + Send>;

/// Ответ придёт через кадр-другой. Поток окна спрашивает и никогда не ждёт.
pub struct Pending<T>(Question<T>);

impl<T> Pending<T> {
    pub(super) fn new(
        gpu: Gpu,
        numbers: Download,
        submission: Submission,
        read: impl Fn(&[u8]) -> T + Send + 'static,
    ) -> Self {
        Self(Box::new(move || {
            let bytes = numbers.read_if_ready(&gpu, submission)?;
            Ok(bytes.map(&read))
        }))
    }

    /// `None` — видеокарта ещё не дошла.
    pub fn poll(&self) -> Result<Option<T>> {
        (self.0)()
    }
}

/// Число номер `place`; за концом данных — ноль.
pub(super) fn number<T>(bytes: &[u8], place: usize, read: impl Fn([u8; 4]) -> T) -> T {
    let (numbers, _) = bytes.as_chunks::<4>();
    read(numbers.get(place).copied().unwrap_or_default())
}
