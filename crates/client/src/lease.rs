//! Кадр, звук или буфер на время.
use crate::{Client, Error};
use protocol::{Delivery, Lease, Place, Request, ResourceId, ResourceShape, ServerMessage, Value};
use std::ops::Deref;

/// Пиксель картинки, который понимает эта библиотека: красный, зелёный, синий и непрозрачность по байту.
pub(crate) const RGBA8: &str = "rgba8";

/// Взятое на время. Отпущенное значение возвращает его ядру; срок, отзыв права и обрыв связи делают это и без него.
#[must_use = "аренда кончается вместе с этим значением"]
pub struct Leased {
    client: Client,
    lease: Lease,
}

impl Client {
    pub fn lease(&self, resource: &str, input: Value, place: Place) -> Result<Leased, Error> {
        let acquire = Request::Acquire {
            resource: resource.to_owned(),
            input,
            place,
        };
        match self.ask(acquire)? {
            ServerMessage::Lease { lease, .. } => Ok(Leased {
                client: self.clone(),
                lease,
            }),
            _ => Err(Error::Unexpected),
        }
    }
}

impl Leased {
    /// Все байты ресурса, отданного как `raw` или `encoded`. Приходят они кусками, какие разрешило ядро. Срок вышел или право
    /// отозвали на полпути — отказ `lease.over`; куски не сложились в обещанное — [`Error::Mismatched`].
    pub fn bytes(&self) -> Result<Vec<u8>, Error> {
        let resource = self.lease.id;
        let mut assembly = Assembly::of(&self.lease);
        loop {
            let offset = assembly.next_offset();
            match self.client.ask(Request::Fetch { resource, offset })? {
                ServerMessage::Piece {
                    resource,
                    offset,
                    total,
                    bytes,
                    ..
                } => {
                    if assembly.add(resource, (offset, total), &bytes)? {
                        return Ok(assembly.whole);
                    }
                }
                _ => return Err(Error::Unexpected),
            }
        }
    }
}

/// Складывает куски в целое. Ни одному числу из ответа на слово не верит: каждое сверяет с арендой и с прежними кусками.
struct Assembly {
    resource: ResourceId,
    /// Больше этого ресурс не занимает: так сказано в аренде.
    most: u64,
    /// Точная длина, если она следует из описания ресурса.
    expected: Option<u64>,
    total: Option<u64>,
    whole: Vec<u8>,
}

impl Assembly {
    fn of(lease: &Lease) -> Self {
        Self {
            resource: lease.id,
            most: lease.cost.bytes,
            expected: raw_length(lease),
            total: None,
            whole: Vec::new(),
        }
    }

    fn next_offset(&self) -> u64 {
        self.whole.len() as u64
    }

    /// Прибавляет кусок. `true` — это всё.
    fn add(
        &mut self,
        resource: ResourceId,
        (offset, total): (u64, u64),
        bytes: &[u8],
    ) -> Result<bool, Error> {
        let is_known = resource == self.resource && offset == self.next_offset();
        let is_same_whole = self.total.is_none_or(|former| former == total);
        let is_promised =
            total <= self.most && self.expected.is_none_or(|expected| expected == total);
        if !(is_known && is_same_whole && is_promised) {
            return Err(Error::Mismatched);
        }
        if self.total.replace(total).is_none() {
            self.whole
                .reserve_exact(usize::try_from(total).map_err(|_| Error::Mismatched)?);
        }
        let end = offset + bytes.len() as u64;
        // Пустой кусок посередине значил бы, что остального не будет.
        if end > total || (bytes.is_empty() && end < total) {
            return Err(Error::Mismatched);
        }
        self.whole.extend_from_slice(bytes);
        Ok(end == total)
    }
}

/// Сколько байт у несжатого ресурса с таким описанием. `None` — по описанию не узнать.
fn raw_length(lease: &Lease) -> Option<u64> {
    if lease.delivery != Delivery::Raw {
        return None;
    }
    let of = |sides: [u32; 2], each: u64| {
        let count = u64::from(sides[0]).checked_mul(sides[1].into())?;
        count.checked_mul(each)
    };
    match &lease.shape {
        ResourceShape::Picture {
            width,
            height,
            pixel,
            ..
        } => (pixel == RGBA8).then(|| of([*width, *height], 4))?,
        ResourceShape::Sound {
            frames, channels, ..
        } => of([*frames, (*channels).into()], size_of::<f32>() as u64),
        ResourceShape::Buffer { bytes, .. } => Some(*bytes),
    }
}

impl Deref for Leased {
    type Target = Lease;

    fn deref(&self) -> &Lease {
        &self.lease
    }
}

impl Drop for Leased {
    fn drop(&mut self) {
        let resource = self.lease.id;
        self.client.link.tell(Request::Release { resource });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{CopyCost, Revision, VariantId};

    /// Звук в три отсчёта стерео: 24 байта.
    fn sound() -> Lease {
        Lease {
            id: ResourceId(7),
            variant: VariantId(1),
            revision: Revision(1),
            shape: ResourceShape::Sound {
                first_frame: 0,
                frames: 3,
                rate: 48_000,
                channels: 2,
            },
            delivery: Delivery::Raw,
            cost: CopyCost {
                bytes: 24,
                ..CopyCost::default()
            },
            is_draft: false,
            inputs: String::new(),
            lacking: Vec::new(),
            expires_in_ms: 1_000,
        }
    }

    const OWN: ResourceId = ResourceId(7);

    #[test]
    fn pieces_make_the_whole() {
        let mut assembly = Assembly::of(&sound());
        assert!(!assembly.add(OWN, (0, 24), &[1; 10]).unwrap());
        assert_eq!(assembly.next_offset(), 10);
        assert!(assembly.add(OWN, (10, 24), &[2; 14]).unwrap());
        assert_eq!(assembly.whole, [[1; 10].as_slice(), &[2; 14]].concat());
    }

    /// Каждое число, которое не сошлось, — ошибка, а не картинка или звук покороче.
    #[test]
    fn a_piece_that_does_not_fit_is_an_error() {
        type Piece = (ResourceId, (u64, u64), usize);
        let wrong: [(&str, &[Piece]); 8] = [
            ("чужой ресурс", &[(ResourceId(8), (0, 24), 24)]),
            ("не то место", &[(OWN, (4, 24), 20)]),
            ("короче обещанного", &[(OWN, (0, 20), 20)]),
            ("оборванный отсчёт", &[(OWN, (0, 23), 23)]),
            ("длиннее обещанного", &[(OWN, (0, 28), 28)]),
            ("размер сменился", &[(OWN, (0, 24), 8), (OWN, (8, 16), 8)]),
            ("кусок за краем", &[(OWN, (0, 24), 8), (OWN, (8, 24), 17)]),
            ("пустой посередине", &[(OWN, (0, 24), 8), (OWN, (8, 24), 0)]),
        ];
        for (what, pieces) in wrong {
            let mut assembly = Assembly::of(&sound());
            let added = pieces.iter().try_for_each(|(resource, place, length)| {
                assembly.add(*resource, *place, &vec![0; *length]).map(drop)
            });
            assert!(matches!(added, Err(Error::Mismatched)), "{what}");
        }
    }
}
