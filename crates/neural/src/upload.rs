//! Отправка весов в видеопамять. Большая модель уходит частями: копия для пересылки занимает
//! обычную память, и держать в ней сразу гигабайты незачем.
use crate::error::Result;
use gpu::{Buffer, Gpu, Purpose, Slice};
use std::time::Duration;

/// Дольше исправная видеокарта одну часть не принимает.
const PATIENCE: Duration = Duration::from_secs(20);
/// Столько байт уходит за раз; один массив крупнее этого идёт отдельно.
const PART: u64 = 256 << 20;

/// Кладёт каждый массив в свой буфер, в том же порядке.
pub(crate) fn upload(gpu: &Gpu, arrays: &[&[u8]]) -> Result<Vec<Buffer>> {
    let size = |bytes: &[u8]| bytes.len() as u64;
    gpu.make_room(arrays.iter().map(|bytes| size(bytes)).sum())?;
    let mut buffers = Vec::with_capacity(arrays.len());
    let mut left = arrays;
    while !left.is_empty() {
        let mut taken = 0;
        let mut count = 0;
        while count < left.len() && (count == 0 || taken + size(left[count]) <= PART) {
            taken += size(left[count]);
            count += 1;
        }
        let (part, later) = left.split_at(count);
        left = later;
        let mut computation = gpu.computation()?;
        for bytes in part {
            let buffer = gpu.create_storage(Purpose::Model, size(bytes))?;
            let to = Slice {
                buffer: &buffer,
                offset: 0,
            };
            computation.write(to, bytes)?;
            buffers.push(buffer);
        }
        let submission = computation.submit()?;
        gpu.wait(submission, PATIENCE)?;
    }
    Ok(buffers)
}
