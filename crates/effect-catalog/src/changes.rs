//! Чем одна версия эффекта отличается от другой — с точки зрения того, кто крутит его ручки.
use crate::Effect;
use property::Knob;

#[derive(Debug, Default, PartialEq)]
pub struct Changes<'a> {
    pub added: Vec<&'a Knob>,
    /// Их значения и ключи останутся в проекте, но ни на что влиять не будут.
    pub removed: Vec<&'a Knob>,
    /// Другие пределы, варианты или заводское значение.
    pub retuned: Vec<&'a Knob>,
    /// Рисует эффект иначе: изменились шейдеры или проходы.
    pub draws_differently: bool,
}

impl Effect {
    /// Что изменится, если заменить этот эффект на `next`.
    pub fn changes_to<'a>(&'a self, next: &'a Self) -> Changes<'a> {
        let is_absent = |knob: &&Knob, effect: &Self| effect.knob(knob.id()).is_none();
        let is_retuned = |knob: &&Knob| {
            let before = self.knob(knob.id());
            before.is_some_and(|before| {
                before.kind() != knob.kind() || before.default() != knob.default()
            })
        };
        Changes {
            added: next
                .knobs()
                .iter()
                .filter(|it| is_absent(it, self))
                .collect(),
            removed: self
                .knobs()
                .iter()
                .filter(|it| is_absent(it, next))
                .collect(),
            retuned: next.knobs().iter().filter(is_retuned).collect(),
            draws_differently: self.files().shaders != next.files().shaders
                || self.passes() != next.passes(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EffectFiles, built_in};

    fn changed(change: impl Fn(&str) -> String) -> Effect {
        let files = built_in::gaussian_blur().files();
        let description = change(&files.description);
        Effect::from_files(EffectFiles {
            description,
            shaders: files.shaders.clone(),
        })
        .unwrap()
    }

    #[test]
    fn only_what_matters_to_the_knobs_is_a_change() {
        let blur = built_in::gaussian_blur();
        let ids = |knobs: &[&Knob]| {
            knobs
                .iter()
                .map(|it| it.id().to_string())
                .collect::<Vec<_>>()
        };
        let described = changed(|text| format!("# пояснение\n{text}"));
        assert_eq!(blur.changes_to(&described), Changes::default());

        let more = changed(|text| {
            let knob = "[[knob]]\nid = \"extra\"\nname = \"Extra\"\nabout = \"Extra\"\n\
                        type = \"boolean\"\ndefault = true\n\n";
            text.replacen("[[pass]]", &format!("{knob}[[pass]]"), 1)
        });
        assert_eq!(ids(&blur.changes_to(&more).added), ["extra"]);
        assert_eq!(ids(&more.changes_to(blur).removed), ["extra"]);
        assert!(!blur.changes_to(&more).draws_differently);
    }
}
