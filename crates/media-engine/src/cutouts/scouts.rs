//! Кто смотрит на кадр. Обход файла знает только эти две роли, поэтому проверяется и без сетей.
use super::film::Cover;
use crate::{
    error::{EngineError, Result},
    timeline::{Cutout, EdgeCare, PixelSize},
};
use gpu::{Gpu, Size, Texture};
use neural::{
    Neural, NeuralError, Ticket, Urgency,
    follow::{GivenShape, Hint, Look, Lookout, Prompt, Silhouette},
    matte::{Band, Order, Retoucher},
};
use std::time::{Duration, Instant};

/// Как часто между ответами сети спрашиваем, нужна ли ещё работа.
const GLANCE: Duration = Duration::from_millis(50);
/// Дольше исправная видеокарта один кадр не считает, даже когда ей мешают.
const PATIENCE: Duration = Duration::from_secs(120);

/// Нужна ли ещё работа. Пока она отложена, вызов не возвращается.
pub(super) type IsWanted<'a> = &'a dyn Fn() -> bool;

/// Каким предмет показали.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum First {
    Hint(Hint),
    /// Готовой формой: её человек уже поправил.
    Shape(Cover),
}

/// Держит предмет от кадра к кадру. Кадры ему показывают подряд.
pub(super) trait Holder {
    /// Клеток в стороне формы, которую он отдаёт.
    fn side(&self) -> u32;
    /// Первый кадр: предмет показывает человек.
    fn show(&mut self, picture: &Texture, first: First, is_wanted: IsWanted<'_>) -> Result<Cover>;
    /// Следующий кадр. Предмет, которого не видно, не занимает ни одной точки.
    fn find(&mut self, picture: &Texture, is_wanted: IsWanted<'_>) -> Result<Cover>;
}

/// Рисует мягкий край по грубой форме.
pub(super) trait Edger {
    /// `orders` — что о каждой клетке формы велел человек. Пусто — ничего.
    fn draw(
        &mut self,
        picture: &Texture,
        rough: &Cover,
        orders: &[Order],
        is_wanted: IsWanted<'_>,
    ) -> Result<Cover>;
}

/// Заводит обе роли: у каждого направления свой трекер, а рисовальщик края один. Модель с диска загружают долго, поэтому и здесь спрашивают, нужна ли работа ещё.
pub(super) trait Crew {
    fn holder(&self, is_wanted: IsWanted<'_>) -> Result<Box<dyn Holder>>;
    /// `size` — размер кадров, `side` — клеток в стороне грубой формы.
    fn edger(
        &self,
        care: &EdgeCare,
        size: PixelSize,
        side: u32,
        is_wanted: IsWanted<'_>,
    ) -> Result<Box<dyn Edger>>;
}

/// Настоящие сети.
pub(super) struct Networks<'a> {
    pub(super) gpu: &'a Gpu,
    pub(super) neural: &'a Neural,
    pub(super) cutout: &'a Cutout,
    pub(super) urgency: Urgency,
}

impl Crew for Networks<'_> {
    fn holder(&self, is_wanted: IsWanted<'_>) -> Result<Box<dyn Holder>> {
        let folder = self.cutout.follower.clone();
        let (gpu, neural) = (self.gpu.clone(), self.neural.clone());
        let lookout = Lookout::open_while_wanted(gpu, neural, folder, is_wanted)?;
        let lookout = lookout.ok_or(EngineError::Cancelled)?;
        Ok(Box::new(NetworkHolder {
            lookout,
            urgency: self.urgency,
            last: None,
            is_absent: false,
        }))
    }

    fn edger(
        &self,
        care: &EdgeCare,
        PixelSize { width, height }: PixelSize,
        side: u32,
        is_wanted: IsWanted<'_>,
    ) -> Result<Box<dyn Edger>> {
        let retoucher = Retoucher::open_while_wanted(
            (self.gpu.clone(), self.neural.clone()),
            care.model.clone(),
            (Size { width, height }, side),
            is_wanted,
        )?;
        let retoucher = retoucher.ok_or(EngineError::Cancelled)?;
        Ok(Box::new(NetworkEdger {
            retoucher,
            band: care.band,
            urgency: self.urgency,
        }))
    }
}

struct NetworkHolder {
    lookout: Lookout,
    urgency: Urgency,
    /// Рамка вокруг предмета, каким его видели в последний раз.
    last: Option<[f32; 4]>,
    /// Человек стёр предмет целиком: искать в этой стороне нечего.
    is_absent: bool,
}

impl NetworkHolder {
    fn look(&self, picture: &Texture, prompt: Prompt, is_wanted: IsWanted<'_>) -> Result<Look> {
        let ticket = self.lookout.look(self.urgency, picture, prompt)?;
        awaited(&ticket, is_wanted)
    }

    /// Запоминает предмет таким, каким его поправил человек.
    fn take(&mut self, picture: &Texture, shape: Cover, is_wanted: IsWanted<'_>) -> Result<Cover> {
        let shape = shape.resized(self.lookout.shape_side());
        let shares = shape.points.iter().map(|share| f32::from(*share) / 255.0);
        let given = GivenShape::new(shares.collect());
        self.is_absent = given.is_empty();
        if !self.is_absent {
            let cells = Silhouette::from_cells(shape.width, |column, row| {
                shape.points[(row * shape.width + column) as usize] >= 128
            });
            self.last = cells.bounds();
            self.look(picture, Prompt::Shape(given), is_wanted)?;
        }
        Ok(shape)
    }

    fn cover(&mut self, look: &Look) -> Result<Cover> {
        let side = self.lookout.shape_side();
        let points = if look.verdict.is_seen {
            self.last = look.silhouette.bounds().or(self.last);
            self.lookout.shape()?
        } else {
            Cover::empty(side).points
        };
        Ok(Cover {
            width: side,
            height: side,
            points,
        })
    }
}

impl Holder for NetworkHolder {
    fn side(&self) -> u32 {
        self.lookout.shape_side()
    }

    fn show(&mut self, picture: &Texture, first: First, is_wanted: IsWanted<'_>) -> Result<Cover> {
        let hint = match first {
            First::Hint(hint) => hint,
            First::Shape(shape) => return self.take(picture, shape, is_wanted),
        };
        let look = self.look(picture, Prompt::Hint(hint), is_wanted)?;
        if !look.silhouette.is_sound() {
            return Err(spoiled());
        }
        if look.silhouette.bounds().is_none() {
            return Err(EngineError::NothingToTrack);
        }
        self.cover(&look)
    }

    fn find(&mut self, picture: &Texture, is_wanted: IsWanted<'_>) -> Result<Cover> {
        if self.is_absent {
            let side = self.lookout.shape_side();
            return Ok(Cover::empty(side));
        }
        let mut look = self.look(picture, Prompt::Same, is_wanted)?;
        if !look.silhouette.is_sound() {
            // Одно испорченное число портит всю память сети. Сама она не поправится, поэтому показываем ей
            // предмет там, где он только что был.
            eprintln!("Маска: память сети испорчена, показываем предмет заново");
            let last = self.last.ok_or_else(spoiled)?;
            look = self.look(picture, Prompt::Box(last), is_wanted)?;
            if !look.silhouette.is_sound() {
                return Err(spoiled());
            }
        }
        self.cover(&look)
    }
}

fn spoiled() -> EngineError {
    EngineError::Neural("в ответе трекера не числа".into())
}

struct NetworkEdger {
    retoucher: Retoucher,
    band: Band,
    urgency: Urgency,
}

impl Edger for NetworkEdger {
    fn draw(
        &mut self,
        picture: &Texture,
        rough: &Cover,
        orders: &[Order],
        is_wanted: IsWanted<'_>,
    ) -> Result<Cover> {
        let retoucher = &self.retoucher;
        let ticket = retoucher.retouch(self.urgency, picture, &rough.points, orders, self.band)?;
        let matte = awaited(&ticket, is_wanted)?;
        Ok(Cover {
            width: matte.size.width,
            height: matte.size.height,
            points: matte.points,
        })
    }
}

/// Ждёт ответа сети, пока он нужен.
fn awaited<T>(ticket: &Ticket<T>, is_wanted: IsWanted<'_>) -> Result<T> {
    let mut deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(outcome) = ticket.wait(GLANCE) {
            return Ok(outcome?);
        }
        let asked = Instant::now();
        if !is_wanted() {
            return Err(EngineError::Cancelled);
        }
        // Время, на которое работу отложили, видеокарте не в вину.
        deadline += asked.elapsed();
        if Instant::now() > deadline {
            return Err(NeuralError::Stopped.into());
        }
    }
}
