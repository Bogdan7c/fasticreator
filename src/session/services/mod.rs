//! Службы программы: что она считает и готовит в стороне. Всё, что у них общее, — [`works`](super::works), образец.
//!
//! Живут они рядом с образцом, а не внутри него, и это нарочно. Что в нём помечено `pub(super)`, службе не видно: поставить файл мимо разрешения ядра, назвать
//! своё непринятое принятым или самой согласиться на замену чужого ей нечем — такое не соберётся.
//!
//! | Модуль | Служба |
//! | --- | --- |
//! | [`ahead`] | `effect.check` и всё, что готовят заранее |
//! | [`balance`] | `sound.balance`: громкости дорожек и всего ролика |
//! | [`media`] | Файлы, звук и речь |
//! | [`models`] | `models.fetch` и чтение `models.list` |
//! | [`objects`] | Предметы на картинке: где они на каждом кадре |
//! | [`relink`] | `media.source.relink`: другой файл на место потерянного |
pub mod ahead;
pub mod balance;
pub mod media;
pub mod models;
pub mod objects;
pub mod relink;

use super::works::Served;

/// Все службы. Новая — модуль рядом и строка здесь.
pub(super) fn all() -> Vec<Served> {
    let mut all = vec![
        Served::by(balance::Balance),
        Served::by(models::Fetch::default()),
        Served::by(relink::Relink),
    ];
    all.extend(ahead::all());
    all.extend(media::all());
    all.extend(objects::all());
    all
}
