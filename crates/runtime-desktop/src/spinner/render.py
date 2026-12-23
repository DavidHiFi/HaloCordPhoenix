"""Draws the startup spinner's pictures from the MochaCord app icon.

python render.py <app icon, .png or .ico> <output folder>

The loading screen can be gone in half a second, so the moving pictures are kept
small enough to decode in a fraction of that, and stills cover the wait.
"""
import math
import sys
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

SIDE = 240
SCALE = 3
FRAMES = 40
FRAME_MS = 36
BLUE, MAUVE = (0x89, 0xB4, 0xFA), (0xCB, 0xA6, 0xF7)


def ring():
    """The arc at rest: a tail that fades in from nothing, blue into mauve."""
    side = SIDE * SCALE
    mid, radius, width = side / 2, side * 0.44, side * 0.026
    arc = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    draw = ImageDraw.Draw(arc)
    steps = 1080
    for step in range(steps):
        t = step / (steps - 1)
        angle = math.radians(270 * t)
        x, y = mid + radius * math.cos(angle), mid + radius * math.sin(angle)
        colour = tuple(round(a + (b - a) * t) for a, b in zip(BLUE, MAUVE))
        half = width / 2
        draw.ellipse((x - half, y - half, x + half, y + half), fill=(*colour, round(255 * t**1.4)))
    return arc


def track():
    side = SIDE * SCALE
    mid, radius, width = side / 2, side * 0.44, side * 0.026
    out = Image.new("RGBA", (side, side), (0x45, 0x47, 0x5A, 0))
    box = (mid - radius - width / 2, mid - radius - width / 2, mid + radius + width / 2, mid + radius + width / 2)
    ImageDraw.Draw(out).ellipse(box, outline=(0x45, 0x47, 0x5A, 110), width=round(width))
    return out.resize((SIDE, SIDE), Image.LANCZOS)


def glow(picture, blur, strength):
    soft = picture.filter(ImageFilter.GaussianBlur(blur))
    soft.putalpha(soft.getchannel("A").point(lambda a: min(255, round(a * strength))))
    return soft


def centred(icon, size):
    out = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
    out.paste(icon.resize((size, size), Image.LANCZOS), ((SIDE - size) // 2,) * 2)
    return out


def spinning(icon):
    arc, base = ring(), Image.alpha_composite(track(), centred(icon, round(SIDE * 0.6)))
    for frame in range(FRAMES):
        turned = arc.rotate(-360 * frame / FRAMES, Image.BICUBIC).resize((SIDE, SIDE), Image.LANCZOS)
        yield Image.alpha_composite(Image.alpha_composite(glow(turned, SIDE * 0.022, 0.75), base), turned)


def pulsing(icon):
    disc = Image.new("L", (SIDE, SIDE), 0)
    inset = SIDE * 0.2
    ImageDraw.Draw(disc).rounded_rectangle((inset, inset, SIDE - inset, SIDE - inset), SIDE * 0.1375, fill=255)
    halo = disc.filter(ImageFilter.GaussianBlur(SIDE / 16))
    ramp = Image.linear_gradient("L").resize((SIDE, SIDE)).rotate(45)
    colour = Image.composite(Image.new("RGB", (SIDE, SIDE), MAUVE), Image.new("RGB", (SIDE, SIDE), BLUE), ramp)
    for frame in range(FRAMES):
        beat = (1 - math.cos(2 * math.pi * frame / FRAMES)) / 2
        light = colour.convert("RGBA")
        light.putalpha(ImageChops.multiply(halo, Image.new("L", halo.size, round(60 + 170 * beat))))
        yield Image.alpha_composite(light, centred(icon, round(SIDE * (0.64 + 0.05 * beat))))


def save(frames, path):
    first, *rest = frames
    first.save(path, save_all=True, append_images=rest, duration=FRAME_MS, loop=0, quality=88, alpha_quality=95, method=4)
    print(path, path.stat().st_size)


icon = Image.open(sys.argv[1]).convert("RGBA")
out = Path(sys.argv[2])
# The ring's still has no arc, or it would show as a second one that never moves.
resting = Image.alpha_composite(track(), centred(icon, round(SIDE * 0.6)))
for name, draw, still in ("ring", spinning, resting), ("pulse", pulsing, None):
    frames = list(draw(icon))
    save(frames, out / f"{name}.webp")
    (still or frames[0]).save(out / f"{name}-still.webp", quality=90, method=6)
