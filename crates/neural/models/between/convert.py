"""Готовит веса сети, которая рисует кадр между двумя соседними.

Источник: Practical-RIFE 4.25 (hzwer, MIT; про веса автор пишет: «under the same MIT license as this project»),
https://github.com/hzwer/Practical-RIFE, архив 4.25 от 19.09.2024, файл train_log/flownet.pkl,
sha256 6615790efd627772917205db291f51cd392528a157ecbb2ecaeec3bff8eb6de2

    python -I convert.py <flownet.pkl>

Нужны torch и safetensors. Файл читается без исполнения того, что в нём лежит (`weights_only`). Части, которые
нужны только при обучении (учитель и оценка времени), не берём.
"""
import hashlib
import pathlib
import sys

import torch
from safetensors.torch import save_file

SHA256 = "6615790efd627772917205db291f51cd392528a157ecbb2ecaeec3bff8eb6de2"
PARTS = ("encode.", "block0.", "block1.", "block2.", "block3.", "block4.")

source = pathlib.Path(sys.argv[1])
found = hashlib.sha256(source.read_bytes()).hexdigest()
if found != SHA256:
    sys.exit(f"это другой файл: {found}")
known = torch.load(source, map_location="cpu", weights_only=True)
known = {name.removeprefix("module."): array for name, array in known.items()}
taken = {name: array.half().contiguous() for name, array in known.items() if name.startswith(PARTS)}
save_file(taken, str(pathlib.Path(__file__).parent / "weights.safetensors"))
print(len(taken), "массивов,", sum(a.numel() for a in taken.values()), "чисел; не взяты:",
      sorted({name.split(".")[0] for name in known.keys() - taken.keys()}))
