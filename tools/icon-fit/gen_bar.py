import os
import sys, pickle
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit
g=pickle.load(open(OUT+'/g7.pkl','rb'))
E=[
 ('SEARCH','Поиск: кольцо лупы с коротким хвостиком.',g['lib_search'],'Search'),
 ('SORT','Сортировка: три полосы и стрелка вниз.',g['lib_sort'],'Sort'),
 ('FILTER','Фильтр: воронка и три линии разной длины.',g['lib_filter'],'Filter'),
]
head='''//! Значки панели библиотеки (поиск, сортировка, фильтр), измеренные по эталону 9.5.0.4050
//! (см. `docs/ui-parity-measurements.md`).
//!
//! Получены подгонкой штрихов под пиксели настоящего окна (`tools/icon-fit`); ошибка каждого
//! значка записана в `docs/icon-parity.md`. Координаты — в точках внутри рамки значка.

use crate::glyph::{Glyph, Part};
use crate::icons::IconKind;

'''
body=''.join(fit.rust(c,doc,e['parts'],e['stroke'],e['bbox'])+'\n' for c,doc,e,k in E)
match='''/// Значок для вида кнопки панели библиотеки, если он уже описан таблицей.
pub fn for_kind(kind: IconKind) -> Option<&'static Glyph> {
    match kind {
'''+''.join(f'        IconKind::{k} => Some(&{c}),\n' for c,doc,e,k in E)+'''        _ => None,
    }
}

/// Все значки этого модуля по именам: по ним строится лист сверки с эталоном.
pub const ALL: &[(&str, &Glyph)] = &[
'''+''.join(f'    ("{c.lower()}", &{c}),\n' for c,doc,e,k in E)+'];\n'
open(REPO+'/crates/fasticut-ui/src/glyphs/library_bar.rs','w').write(head+body+match)
