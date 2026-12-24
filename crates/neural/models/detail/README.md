# Веса сетей, которые добавляют детали

| Файл | Сеть | Автор | Лицензия |
| --- | --- | --- | --- |
| `small.safetensors` | [2xNomosUni_compact_otf_medium](https://openmodeldb.info/models/2x-NomosUni-compact-otf-medium) | Philip Hofmann (helaman) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| `fast.safetensors` | [realesr-general-x4v3](https://github.com/xinntao/Real-ESRGAN), пополам с `realesr-general-wdn-x4v3` | Xintao Wang и соавторы | BSD-3-Clause, `LICENSE-BSD-3` |
| `best.safetensors` | [4xNomos2_realplksr_dysample](https://openmodeldb.info/models/4x-Nomos2-realplksr-dysample) | Philip Hofmann (helaman) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |

Что изменено: веса переведены в числа половинной точности, у `fast` две версии сети смешаны поровну. Результат работы
сетей можно использовать в коммерческих роликах.

`tiny_*.safetensors` и `answer.safetensors` — крошечные сети со случайными весами для проверки, их пишет `reference.py`.
