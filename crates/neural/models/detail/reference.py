"""Эталон двух сетей, которые увеличивают картинку: те же, что SRVGGNetCompact (Real-ESRGAN) и RealPLKSR, записанные
для процессора.

    python -I reference.py

Собирает крошечные сети со случайными весами и пишет рядом их веса и ответы: по ним проверяются шейдеры. Кадр рисует
формула, такая же есть в `src/detail/tests.rs`. Нужны torch и safetensors.
"""
import pathlib

import torch
import torch.nn.functional as F
from safetensors.torch import save_file
from torch import nn

WIDTH, HEIGHT = 38, 26


class Compact(nn.Module):
    def __init__(self, channels, depth, scale):
        super().__init__()
        self.scale = scale
        layers = [nn.Conv2d(3, channels, 3, 1, 1), nn.PReLU(channels)]
        for _ in range(depth):
            layers += [nn.Conv2d(channels, channels, 3, 1, 1), nn.PReLU(channels)]
        self.body = nn.Sequential(*layers, nn.Conv2d(channels, 3 * scale**2, 3, 1, 1))
        for layer in self.body:
            if isinstance(layer, nn.PReLU):
                nn.init.normal_(layer.weight, 0.2, 0.2)

    def forward(self, x):
        return F.pixel_shuffle(self.body(x), self.scale) + F.interpolate(x, scale_factor=self.scale, mode="nearest")


class Part(nn.Module):
    """Большое окно видит только первые каналы."""

    def __init__(self, seen, side):
        super().__init__()
        self.conv, self.seen = nn.Conv2d(seen, seen, side, 1, side // 2), seen

    def forward(self, x):
        return torch.cat([self.conv(x[:, : self.seen]), x[:, self.seen:]], 1)


class Share(nn.Module):
    def __init__(self, c):
        super().__init__()
        self.f = nn.Sequential(nn.Conv2d(c, c, 3, 1, 1), nn.Sigmoid())

    def forward(self, x):
        return x * self.f(x)


class Block(nn.Module):
    def __init__(self, c, side):
        super().__init__()
        self.channel_mixer = nn.Sequential(nn.Conv2d(c, 2 * c, 3, 1, 1), nn.Mish(), nn.Conv2d(2 * c, c, 3, 1, 1))
        self.lk, self.attn = Part(c // 4, side), Share(c)
        self.refine, self.norm = nn.Conv2d(c, c, 1), nn.GroupNorm(4, c)
        nn.init.normal_(self.norm.weight, 1, 0.3)
        nn.init.normal_(self.norm.bias, 0, 0.3)

    def forward(self, x):
        return self.norm(self.refine(self.attn(self.lk(self.channel_mixer(x))))) + x


class Gather(nn.Module):
    """Каждая новая точка сама решает, откуда взять каждую из четырёх частей каналов."""

    def __init__(self, channels, scale, groups=4):
        super().__init__()
        self.scale, self.groups = scale, groups
        self.offset = nn.Conv2d(channels, 2 * groups * scale**2, 1)
        self.scope = nn.Conv2d(channels, 2 * groups * scale**2, 1, bias=False)
        self.end_conv = nn.Conv2d(channels, 3, 1)
        nn.init.normal_(self.offset.bias, 0, 1.5)

    def forward(self, x):
        _, _, height, width = x.shape
        scale, groups = self.scale, self.groups
        moved = self.offset(x) * self.scope(x).sigmoid() * 0.5
        inside = torch.arange((1 - scale) / 2, (scale - 1) / 2 + 1) / scale
        down, across = torch.meshgrid(inside, inside, indexing="ij")
        moved = moved.view(2, groups, scale, scale, height, width)
        across = moved[0] + across[None, :, :, None, None] + torch.arange(width)[None, None, None, None, :] + 0.5
        down = moved[1] + down[None, :, :, None, None] + torch.arange(height)[None, None, None, :, None] + 0.5
        place = torch.stack([across * 2 / width - 1, down * 2 / height - 1])
        place = F.pixel_shuffle(place.reshape(1, -1, height, width), scale)
        place = place.view(2, groups, height * scale, width * scale).permute(1, 2, 3, 0)
        parts = x.view(groups, -1, height, width)
        found = F.grid_sample(parts, place, mode="bilinear", align_corners=False, padding_mode="border")
        return self.end_conv(found.reshape(1, -1, height * scale, width * scale))


class Plksr(nn.Module):
    def __init__(self, c, depth, side, scale, gathers):
        super().__init__()
        self.scale = scale
        blocks = [Block(c, side) for _ in range(depth)]
        self.feats = nn.Sequential(nn.Conv2d(3, c, 3, 1, 1), *blocks, nn.Identity(), nn.Conv2d(c, 3 * scale**2, 3, 1, 1))
        self.to_img = Gather(3 * scale**2, scale) if gathers else nn.PixelShuffle(scale)

    def forward(self, x):
        return self.to_img(self.feats(x) + x.repeat_interleave(self.scale**2, 1))


def picture():
    x = (torch.arange(WIDTH, dtype=torch.float64) + 0.5) / WIDTH
    y = (torch.arange(HEIGHT, dtype=torch.float64) + 0.5) / HEIGHT
    y, x = torch.meshgrid(y, x, indexing="ij")
    waves = [torch.sin(9 * x + 5 * y), torch.cos(7 * y - 3 * x), torch.sin(11 * x * y + 1)]
    return (torch.stack(waves) * 0.4 + 0.5).float()[None]


if __name__ == "__main__":
    torch.manual_seed(3)
    here = pathlib.Path(__file__).parent
    answers = {}
    models = {
        "compact": Compact(16, 2, 2),
        "plksr": Plksr(16, 2, 7, 1, False),
        "plksr_gather": Plksr(32, 1, 17, 4, True),
    }
    for name, model in models.items():
        with torch.no_grad():
            answer = model.eval()(picture())
        print(name, tuple(answer.shape), answer.min().item(), answer.max().item())
        answers[name] = answer[0].permute(1, 2, 0).reshape(-1).contiguous()
        weights = {key: array.contiguous() for key, array in model.state_dict().items()}
        save_file(weights, str(here / f"tiny_{name}.safetensors"))
    save_file(answers, str(here / "answer.safetensors"))
