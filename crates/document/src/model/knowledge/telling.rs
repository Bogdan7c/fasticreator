//! Посчитанное словами. Сам набор сравнить нельзя: прослушанный звук и тела — чужие объекты, и равны там только копии одного. А проверке служб нужно
//! знать, одно и то же ли они принесли.
use super::Knowledge;

impl Knowledge {
    /// Те же ответы, но без памяти о клипах, уже разложенных по другому кадру: по нему видно, не соврала ли она.
    #[must_use]
    pub fn forgetting_layouts(&self) -> Self {
        Self {
            layouts: Default::default(),
            ..self.clone()
        }
    }

    /// По строке на ответ, без порядка и без версий. Одинаковы строки — одинаковы и ответы. Кроме тел: о них сказано лишь, для какого монтажа их посчитали.
    pub fn told_in_words(&self) -> Vec<String> {
        let steady = self.steady.in_words();
        let heard = self.heard.in_words();
        let worlds = self.worlds.known().iter().map(|world| {
            let falls = world.bodies.is_some();
            format!("falls {falls}: {:?}", world.made_of)
        });
        let mut words: Vec<String> = steady.chain(heard).chain(worlds).collect();
        words.sort_unstable();
        words
    }
}
