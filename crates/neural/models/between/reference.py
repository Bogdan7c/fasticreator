"""Эталон сети, которая рисует кадр между двумя: та же сеть, что в Practical-RIFE 4.25, записанная для процессора.

    python -I reference.py

Собирает крошечную сеть со случайными весами и пишет рядом `tiny.safetensors` и `answer.safetensors`: по ним
проверяются шейдеры. Кадры рисует формула, такая же есть в `src/between/tests.rs`. Нужны torch и safetensors.
"""
import pathlib

import torch
import torch.nn.functional as F
from safetensors.torch import save_file
from torch import nn

WIDTH, HEIGHT, MOMENT = 128, 64, 0.3
CHANNELS = (32, 24, 16, 8, 8)


def soft(x):
    return F.leaky_relu(x, 0.2)


def sized(x, scale):
    return F.interpolate(x, scale_factor=scale, mode="bilinear", align_corners=False)


def warp(x, flow):
    _, _, height, width = x.shape
    down, across = torch.meshgrid(torch.linspace(-1, 1, height), torch.linspace(-1, 1, width), indexing="ij")
    across = across + flow[0, 0] * 2 / (width - 1)
    down = down + flow[0, 1] * 2 / (height - 1)
    grid = torch.stack((across, down), -1)[None]
    return F.grid_sample(x, grid, mode="bilinear", padding_mode="border", align_corners=True)


class Head(nn.Module):
    def __init__(self):
        super().__init__()
        self.cnn0 = nn.Conv2d(3, 16, 3, 2, 1)
        self.cnn1 = nn.Conv2d(16, 16, 3, 1, 1)
        self.cnn2 = nn.Conv2d(16, 16, 3, 1, 1)
        self.cnn3 = nn.ConvTranspose2d(16, 4, 4, 2, 1)

    def forward(self, x):
        return self.cnn3(soft(self.cnn2(soft(self.cnn1(soft(self.cnn0(x)))))))


class Residual(nn.Module):
    def __init__(self, channels):
        super().__init__()
        self.conv = nn.Conv2d(channels, channels, 3, 1, 1)
        self.beta = nn.Parameter(torch.rand(1, channels, 1, 1) + 0.5)

    def forward(self, x):
        return soft(self.conv(x) * self.beta + x)


class Block(nn.Module):
    def __init__(self, inputs, channels):
        super().__init__()
        half = channels // 2
        self.conv0 = nn.Sequential(
            nn.Sequential(nn.Conv2d(inputs, half, 3, 2, 1), nn.LeakyReLU(0.2)),
            nn.Sequential(nn.Conv2d(half, channels, 3, 2, 1), nn.LeakyReLU(0.2)))
        self.convblock = nn.Sequential(*[Residual(channels) for _ in range(8)])
        self.lastconv = nn.Sequential(nn.ConvTranspose2d(channels, 52, 4, 2, 1), nn.PixelShuffle(2))

    def forward(self, x, flow, scale):
        x = sized(x, 1 / scale)
        if flow is not None:
            x = torch.cat((x, sized(flow, 1 / scale) / scale), 1)
        answer = sized(self.lastconv(self.convblock(self.conv0(x))), scale)
        return answer[:, :4] * scale, answer[:, 4:5], answer[:, 5:]


class Between(nn.Module):
    def __init__(self, channels):
        super().__init__()
        self.encode = Head()
        for number, count in enumerate(channels):
            setattr(self, f"block{number}", Block(28 if number else 15, count))

    def forward(self, first, second, moment):
        moment = torch.full_like(first[:, :1], moment)
        seen = self.encode(first), self.encode(second)
        flow, mask, feature = self.block0(torch.cat((first, second, *seen, moment), 1), None, 16)
        for number, scale in ((1, 8), (2, 4), (3, 2), (4, 1)):
            to_first, to_second = flow[:, :2], flow[:, 2:]
            given = (warp(first, to_first), warp(second, to_second), warp(seen[0], to_first),
                     warp(seen[1], to_second), moment, mask, feature)
            more, mask, feature = getattr(self, f"block{number}")(torch.cat(given, 1), flow, scale)
            flow = flow + more
        share = torch.sigmoid(mask)
        return flow, share, warp(first, flow[:, :2]) * share + warp(second, flow[:, 2:]) * (1 - share)


def picture(shift):
    x = (torch.arange(WIDTH, dtype=torch.float64) + 0.5 - shift) / WIDTH
    y = (torch.arange(HEIGHT, dtype=torch.float64) + 0.5 + shift / 2) / HEIGHT
    y, x = torch.meshgrid(y, x, indexing="ij")
    waves = [torch.sin(9 * x + 5 * y), torch.cos(7 * y - 3 * x), torch.sin(11 * x * y + 1)]
    return (torch.stack(waves) * 0.4 + 0.5).float()[None]


if __name__ == "__main__":
    torch.manual_seed(7)
    here = pathlib.Path(__file__).parent
    model = Between(CHANNELS).eval()
    with torch.no_grad():
        # Случайная сеть двигает точки едва-едва, а проверить надо и сдвиг за край кадра.
        for number in range(5):
            last = getattr(model, f"block{number}").lastconv[0]
            last.bias[:16] += torch.tensor([0.2, -0.15, -0.25, 0.1]).repeat_interleave(4)
        flow, share, answer = model(picture(0), picture(3), MOMENT)
    print("сдвиг", flow.abs().mean().item(), flow.abs().max().item(), "доля", share.min().item(), share.max().item())
    save_file({name: array.contiguous() for name, array in model.state_dict().items()}, str(here / "tiny.safetensors"))
    flat = {"flow": flow, "share": share, "picture": answer}
    save_file({name: array[0].permute(1, 2, 0).reshape(-1).contiguous() for name, array in flat.items()},
              str(here / "answer.safetensors"))
