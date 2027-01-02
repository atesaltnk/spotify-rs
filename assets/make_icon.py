"""The spotify-rs icon: a red disc that fills the canvas to its edges, with three white arcs in it.

The design comes from a given 32x32 .ico (it existed only in that size) and is drawn anew as shapes:
the arcs are circle arcs through the ends and the peaks seen in that picture. Every size is drawn
separately and smoothed with 8x oversampling, so it stays sharp up to 256 pixels.

Output: icon.ico (16 to 256; build.rs embeds it in the exe and in the setup wizard, src/winicon.rs
gives it to the window), icon.png (256, for the screens of the setup wizard) and, if asked for, a
preview (small sizes enlarged 4x on dark and light backgrounds).
Usage: python assets/make_icon.py [output folder, by default this one] [preview.png]
Needs Pillow.
"""
import math
import sys
from pathlib import Path

from PIL import Image, ImageDraw

RED = (247, 0, 40, 255)  # #F70028, the colour of the given icon
INK = (255, 255, 255, 255)
SS = 8  # supersampling factor
UNIT = 32.0  # the points below are on a 32-unit grid (the size of the given icon)
# Each arc: left end, peak, right end and stroke width (on the 32-unit grid). Ends are round.
ARCS = (
    ((4.6, 11.4), (12.5, 10.0), (26.3, 13.9), 2.5),
    ((7.7, 15.9), (13.5, 15.0), (23.0, 17.8), 2.25),
    ((8.8, 20.0), (13.8, 19.0), (21.3, 21.8), 2.0),
)
SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)


def circle_through(a, b, c):
    """Center and radius of the circle through three points."""
    (ax, ay), (bx, by), (cx, cy) = a, b, c
    d = 2 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by))
    ux = ((ax * ax + ay * ay) * (by - cy) + (bx * bx + by * by) * (cy - ay) + (cx * cx + cy * cy) * (ay - by)) / d
    uy = ((ax * ax + ay * ay) * (cx - bx) + (bx * bx + by * by) * (ax - cx) + (cx * cx + cy * cy) * (bx - ax)) / d
    return (ux, uy), math.hypot(ax - ux, ay - uy)


def arc_points(a, b, c, steps):
    """Evenly spaced points on the circle arc from a over b to c."""
    (ux, uy), r = circle_through(a, b, c)
    t0 = math.atan2(a[1] - uy, a[0] - ux)
    t1 = math.atan2(b[1] - uy, b[0] - ux)
    t2 = math.atan2(c[1] - uy, c[0] - ux)

    def norm(t):  # angle difference in the increasing direction, starting from t0
        return (t - t0) % (2 * math.pi)

    span = norm(t2)
    if norm(t1) > span:  # b is not in the increasing direction: go the other way
        span -= 2 * math.pi
    return [(ux + r * math.cos(t0 + span * i / steps), uy + r * math.sin(t0 + span * i / steps)) for i in range(steps + 1)]


def draw(s: int) -> Image.Image:
    n = s * SS
    k = n / UNIT
    big = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(big)
    d.ellipse((0, 0, n - 1, n - 1), fill=RED)
    for a, b, c, w in ARCS:
        # At small sizes the stroke must not get thinner than one pixel.
        half = max(w * k, 1.25 * SS) / 2
        pts = arc_points(a, b, c, 160)
        # The arc is drawn as densely packed discs so its ends come out round.
        for x, y in pts:
            x, y = x * k, y * k
            d.ellipse((x - half, y - half, x + half, y + half), fill=INK)
    # Pillow downscales RGBA with premultiplied alpha: edge pixels stay red.
    return big.resize((s, s), Image.Resampling.BOX)


def save_preview(imgs: dict[int, Image.Image], path: Path) -> None:
    pad = 16
    small = [16, 24, 32, 48]
    sheet_w = pad + sum(s * 4 + pad for s in small) + 256 + pad
    sheet_h = 2 * (256 + 2 * pad)
    sheet = Image.new("RGBA", (sheet_w, sheet_h), (0, 0, 0, 255))
    for row, bg in enumerate([(18, 18, 18, 255), (243, 243, 243, 255)]):
        y = row * (256 + 2 * pad)
        sheet.paste(Image.new("RGBA", (sheet_w, 256 + 2 * pad), bg), (0, y))
        x = pad
        for s in small:
            z = imgs[s].resize((s * 4, s * 4), Image.Resampling.NEAREST)
            sheet.alpha_composite(z, (x, y + pad + (256 - s * 4) // 2))
            x += s * 4 + pad
        sheet.alpha_composite(imgs[256], (x, y + pad))
    sheet.save(path)


def main() -> None:
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent
    out.mkdir(parents=True, exist_ok=True)
    imgs = {s: draw(s) for s in SIZES}
    imgs[256].save(out / "icon.ico", format="ICO", sizes=[(s, s) for s in SIZES],
                   append_images=[imgs[s] for s in SIZES if s != 256])
    imgs[256].save(out / "icon.png")
    if len(sys.argv) > 2:
        save_preview(imgs, Path(sys.argv[2]))
    with Image.open(out / "icon.ico") as ico:
        print("sizes in the ico:", sorted(ico.info.get("sizes", [])))


if __name__ == "__main__":
    main()
