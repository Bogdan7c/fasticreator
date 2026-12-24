"""Эталон сети, которая ищет лица: то же устройство, что у YuNet, записанное для процессора.

    python -I reference.py

Собирает маленькую сеть со случайными весами и пишет рядом её веса и ответы: по ним проверяются шейдеры. Кадр рисует
формула, такая же есть в `src/faces/tests.rs`. Нужны torch и safetensors.
"""
import pathlib

import torch
import torch.nn.functional as F
from safetensors.torch import save_file
from torch import nn

WIDTH, HEIGHT = 96, 64
# Кратны восьми, как у настоящей сети: другого слои не принимают.
CHANNELS = [8, 8, 16, 24, 24, 24]
WIDE = 24


class Unit(nn.Module):
    """Точка перемешивает каналы, потом каждый канал смотрит на соседей."""

    def __init__(self, inputs, outputs, last=False):
        super().__init__()
        self.point = nn.Conv2d(inputs, outputs, 1)
        self.near = nn.Conv2d(outputs, outputs, 3, 1, 1, groups=outputs)
        self.last = last

    def forward(self, x):
        x = self.near(self.point(x))
        return x if self.last else F.relu(x)


class Faces(nn.Module):
    def __init__(self):
        super().__init__()
        self.stem = nn.Conv2d(3, CHANNELS[0], 3, 2, 1)
        stages, before = [], CHANNELS[0]
        for number, channels in enumerate(CHANNELS):
            units = [Unit(before, channels)]
            if number > 0:
                units = [Unit(before, before), Unit(before, channels)]
            stages.append(nn.Sequential(*units))
            before = channels
        self.stage = nn.ModuleList(stages)
        self.neck = nn.ModuleList(Unit(WIDE, WIDE) for _ in range(3))
        self.head = nn.ModuleList(Unit(WIDE, 16, last=True) for _ in range(3))

    def forward(self, x):
        x = self.stage[0](F.relu(self.stem(x)))
        x = self.stage[2](self.stage[1](F.max_pool2d(x, 2)))
        fine = self.stage[3](F.max_pool2d(x, 2))
        middle = self.stage[4](F.max_pool2d(fine, 2))
        coarse = self.neck[2](self.stage[5](F.max_pool2d(middle, 2)))
        middle = self.neck[1](middle + F.interpolate(coarse, scale_factor=2, mode="nearest"))
        fine = self.neck[0](fine + F.interpolate(middle, scale_factor=2, mode="nearest"))
        return [head(level) for head, level in zip(self.head, (fine, middle, coarse))]


def waves():
    down, across = torch.meshgrid(torch.arange(HEIGHT), torch.arange(WIDTH), indexing="ij")
    x, y = (across.double() + 0.5) / WIDTH, (down.double() + 0.5) / HEIGHT
    colors = [torch.sin(9 * x + 5 * y), torch.cos(7 * y - 3 * x), torch.sin(11 * x * y + 1)]
    return (torch.stack(colors) * 0.4 + 0.5).float()[None]


def main():
    torch.manual_seed(5)
    net = Faces().eval()
    # Веса в файле половинной точности: ответ считается по ним же.
    halves = {name: numbers.half() for name, numbers in net.state_dict().items()}
    net.load_state_dict({name: numbers.float() for name, numbers in halves.items()})
    with torch.no_grad():
        answers = net(waves())
    folder = pathlib.Path(__file__).parent
    save_file(halves, folder / "tiny.safetensors")
    rows = {f"level.{number}": answer[0].permute(1, 2, 0).contiguous() for number, answer in enumerate(answers)}
    save_file(rows, folder / "answer.safetensors")
    print({name: (tuple(row.shape), float(row.abs().max())) for name, row in rows.items()})


main()
