//! Как вырезать предметы: раздел `[object_masks]` файла настроек.
use crate::{
    preferences::described::described, session::services::objects::masks::cutting::Cutting,
};
use media_engine::cutouts::MakingOrder;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

described! {
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct ObjectMaskSettings {
        /// Считать маску на весь клип сразу после щелчка. Без этого ждёт кнопки «Cut out».
        #[setting(choice().on(SettingsPage::ObjectMasks).engineering())]
        pub start_at_once: bool,
        /// Что считать сначала.
        #[setting(choice().on(SettingsPage::ObjectMasks).engineering())]
        pub order: CutoutOrder,
        /// Короткая сторона кадра, в котором смотрят на край: 1080 — это 1080p. Крупнее исходника он не бывает.
        #[setting(choice().within(Self::EDGE_SIZES).on(SettingsPage::ObjectMasks))]
        pub edge_size: u32,
        /// Насколько широкую полосу вдоль обычного края разбирает сеть, в процентах короткой стороны кадра.
        #[setting(choice().within(Self::BANDS))]
        pub soft_band: f32,
        /// То же вдоль волос: шире — больше волосков и дольше счёт.
        #[setting(choice().within(Self::BANDS))]
        pub hair_band: f32,
        /// Чёткость режима Hard в процентах.
        #[setting(choice().within(Self::HARDNESSES))]
        pub hardness: f32,
        /// Ширина кисти, которой поправляют маску, в процентах высоты кадра.
        #[setting(choice().within(Self::BRUSHES))]
        pub brush: f32,
        /// Как далеко утянутый мышью край ищет настоящий край предмета, в процентах высоты кадра. Ноль — не ищет.
        #[setting(choice().within(Self::SNAPPINGS))]
        pub snapping: f32,
        /// Сколько секунд форма перетекает от одной правки к соседней посередине между ними. Ноль — сменяется сразу, длиннее —
        /// добавленное дольше остаётся полупрозрачным.
        #[setting(choice().within(Self::FIX_BLENDS))]
        pub fix_blend: f32,
        /// Имя сети, которая рисует край. Без ключа — первая из каталога.
        #[setting(owner_only(Why::NeedsWarning))]
        pub model: Option<String>,
    }
}

/// Что считать сначала.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CutoutOrder {
    /// Каждый кадр выходит сразу готовым.
    Finished,
    /// Быстрая грубая форма на весь клип, потом край.
    ShapeFirst,
}

impl CutoutOrder {
    pub const fn making(self) -> MakingOrder {
        match self {
            Self::Finished => MakingOrder::Whole,
            Self::ShapeFirst => MakingOrder::RoughFirst,
        }
    }
}

impl ObjectMaskSettings {
    /// Меньше — край рассыпается, больше — не бывает у камер.
    pub const EDGE_SIZES: RangeInclusive<u32> = 360..=4320;
    const BANDS: RangeInclusive<f32> = 0.5..=20.0;
    const HARDNESSES: RangeInclusive<f32> = 0.0..=100.0;
    /// Тоньше — мельче клетки, которыми мыслит трекер, шире — на весь кадр.
    pub const BRUSHES: RangeInclusive<f32> = 1.0..=60.0;
    pub const SNAPPINGS: RangeInclusive<f32> = 0.0..=10.0;
    const FIX_BLENDS: RangeInclusive<f32> = 0.0..=60.0;

    pub fn edge_size(&self) -> u32 {
        self.edge_size
            .clamp(*Self::EDGE_SIZES.start(), *Self::EDGE_SIZES.end())
    }

    /// Ширина полосы у обычного края и у волос, в долях короткой стороны кадра.
    pub fn bands(&self) -> [f32; 2] {
        let usual = Self::default();
        [
            (self.soft_band, usual.soft_band),
            (self.hair_band, usual.hair_band),
        ]
        .map(|(band, usual)| {
            // Нечисло из файла — это опечатка, а не край диапазона.
            let band = if band.is_finite() { band } else { usual };
            band.clamp(*Self::BANDS.start(), *Self::BANDS.end()) / 100.0
        })
    }

    /// Как вырезать предметы: это нужно службам и окну. `holder` — сеть, которая держит предмет: её выбирают вместе со слежением.
    pub(crate) fn cutting(&self, holder: Option<&str>) -> Cutting {
        let [soft_reach, hair_reach] = self.bands();
        Cutting {
            starts_at_once: self.start_at_once,
            order: self.order.making(),
            holder: holder.map(str::to_owned),
            edge: self.model.clone(),
            detail: self.edge_size(),
            soft_reach,
            hair_reach,
            hardness: self.hardness(),
            fix_blend: self.fix_blend(),
        }
    }

    /// Ширина кисти в процентах высоты кадра.
    pub fn brush(&self) -> f32 {
        sane(self.brush, Self::default().brush, &Self::BRUSHES)
    }

    /// Как далеко прилипает край, в процентах высоты кадра.
    pub fn snapping(&self) -> f32 {
        sane(self.snapping, Self::default().snapping, &Self::SNAPPINGS)
    }

    /// Длина перехода между правками в секундах.
    pub fn fix_blend(&self) -> f32 {
        sane(self.fix_blend, Self::default().fix_blend, &Self::FIX_BLENDS)
    }

    /// От нуля до единицы.
    pub fn hardness(&self) -> f32 {
        sane(self.hardness, Self::default().hardness, &Self::HARDNESSES) / 100.0
    }
}

/// Число из файла в разумных пределах. Нечисло — опечатка: вместо него обычное значение.
fn sane(number: f32, usual: f32, limits: &RangeInclusive<f32>) -> f32 {
    let number = if number.is_finite() { number } else { usual };
    number.clamp(*limits.start(), *limits.end())
}

impl Default for ObjectMaskSettings {
    fn default() -> Self {
        Self {
            start_at_once: true,
            order: CutoutOrder::Finished,
            edge_size: 1080,
            soft_band: 3.0,
            hair_band: 6.0,
            hardness: 85.0,
            brush: 6.0,
            snapping: 2.0,
            fix_blend: 0.3,
            model: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_read_and_silly_numbers_are_corrected() {
        let read = |text: &str| toml::from_str::<ObjectMaskSettings>(text).unwrap();
        assert_eq!(read(""), ObjectMaskSettings::default());
        assert_eq!((read("").edge_size(), read("").start_at_once), (1080, true));
        assert_eq!(read("").order.making(), MakingOrder::Whole);
        let odd = read("edge_size = 5\nsoft_band = nan\nhair_band = 900\nhardness = -4");
        assert_eq!(odd.edge_size(), 360);
        assert_eq!(odd.bands(), [0.03, 0.2]);
        assert_eq!(odd.hardness(), 0.0);
        let odd = read("brush = 900\nsnapping = nan");
        assert_eq!((odd.brush(), odd.snapping()), (60.0, 2.0));
        assert_eq!(read("fix_blend = -3").fix_blend(), 0.0);
        assert_eq!(read("fix_blend = nan").fix_blend(), 0.3);
        let own = read("order = \"shape-first\"\nstart_at_once = false\nmodel = \"x\"");
        assert_eq!(own.order.making(), MakingOrder::RoughFirst);
        assert_eq!(read(&toml::to_string(&own).unwrap()), own);
        assert!(toml::from_str::<ObjectMaskSettings>("edge = 3").is_err());
    }
}
