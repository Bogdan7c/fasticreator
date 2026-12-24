//! Кто смотрит на кадр. Обход файла знает только эти две роли, поэтому проверяется и без сетей.
use super::film::Cover;
use crate::{
    error::{EngineError, Result},
    timeline::{Cutout, EdgeCare, PixelSize},
};
use gpu::{Gpu, Size, Texture};
use neural::{
    Neural, NeuralError, Ticket, Urgency,
    follow::{Hint, Look, Lookout, Prompt},
    matte::{Band, Retoucher},
};
use std::time::{Duration, Instant};

/// Как часто между ответами сети спрашиваем, нужна ли ещё работа.
const GLANCE: Duration = Duration::from_millis(50);
/// Дольше исправная видеокарта один кадр не считает, даже когда ей мешают.
const PATIENCE: Duration = Duration::from_secs(120);

/// Нужна ли ещё работа. Пока она отложена, вызов не возвращается.
pub(super) type IsWanted<'a> = &'a dyn Fn() -> bool;

/// Держит предмет от кадра к кадру. Кадры ему показывают подряд.
pub(super) trait Holder {
    /// Первый кадр: предмет показывает человек.
    fn show(&mut self, picture: &Texture, hint: Hint, is_wanted: IsWanted<'_>) -> Result<Cover>;
    /// Следующий кадр. Предмет, которого не видно, не занимает ни одной точки.
    fn find(&mut self, picture: &Texture, is_wanted: IsWanted<'_>) -> Result<Cover>;
}

/// Рисует мягкий край по грубой форме.
pub(super) trait Edger {
    fn draw(&mut self, picture: &Texture, rough: &Cover, is_wanted: IsWanted<'_>) -> Result<Cover>;
}

/// Заводит обе роли: у каждого направления свой трекер, а рисовальщик края один.
pub(super) trait Crew {
    fn holder(&self) -> Result<Box<dyn Holder>>;
    /// `size` — размер кадров, `side` — клеток в стороне грубой формы.
    fn edger(&self, care: &EdgeCare, size: PixelSize, side: u32) -> Result<Box<dyn Edger>>;
}

/// Настоящие сети.
pub(super) struct Networks<'a> {
    pub(super) gpu: &'a Gpu,
    pub(super) neural: &'a Neural,
    pub(super) cutout: &'a Cutout,
    pub(super) urgency: Urgency,
}

impl Crew for Networks<'_> {
    fn holder(&self) -> Result<Box<dyn Holder>> {
        let folder = self.cutout.follower.clone();
        let lookout = Lookout::open(self.gpu.clone(), self.neural.clone(), folder)?;
        Ok(Box::new(NetworkHolder {
            lookout,
            urgency: self.urgency,
            last: None,
        }))
    }

    fn edger(&self, care: &EdgeCare, size: PixelSize, side: u32) -> Result<Box<dyn Edger>> {
        let retoucher = Retoucher::open(
            self.gpu.clone(),
            self.neural.clone(),
            care.model.clone(),
            Size {
                width: size.width,
                height: size.height,
            },
            side,
        )?;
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
}

impl NetworkHolder {
    fn look(&self, picture: &Texture, prompt: Prompt, is_wanted: IsWanted<'_>) -> Result<Look> {
        let ticket = self.lookout.look(self.urgency, picture, prompt)?;
        awaited(&ticket, is_wanted)
    }

    fn cover(&mut self, look: &Look) -> Result<Cover> {
        let side = self.lookout.shape_side();
        let points = if look.verdict.is_seen {
            self.last = look.silhouette.bounds().or(self.last);
            self.lookout.shape()?
        } else {
            vec![0; (side * side) as usize]
        };
        Ok(Cover {
            width: side,
            height: side,
            points,
        })
    }
}

impl Holder for NetworkHolder {
    fn show(&mut self, picture: &Texture, hint: Hint, is_wanted: IsWanted<'_>) -> Result<Cover> {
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
    fn draw(&mut self, picture: &Texture, rough: &Cover, is_wanted: IsWanted<'_>) -> Result<Cover> {
        let retoucher = &self.retoucher;
        let ticket = retoucher.retouch(self.urgency, picture, &rough.points, self.band)?;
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
