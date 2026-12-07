"""spotify-rs logosu: yeşil daire içinde üç siyah ekolayzer çubuğu (bu proje için çizildi;
Spotify'ın kendi logosu tescilli marka olduğu için kullanılmaz).

Her boyut ayrı çizilir: çubuklar piksel ızgarasına oturur (küçük boyutlarda bulanmasın),
daire kenarı 8 kat örneklemeyle yumuşatılır. Çıktı: icon.ico (çok boyutlu; build.rs exe'ye
gömer, src/winicon.rs pencereye verir), icon.png (256) ve istenirse önizleme (koyu ve açık
zeminde küçük boyutlar 4 kat büyütülmüş).
Kullanım: python assets/make_icon.py [çıktı klasörü, varsayılan bu klasör] [önizleme.png]
Gerekli: Pillow.
"""
import sys
from pathlib import Path

from PIL import Image, ImageDraw

GREEN = (30, 215, 96, 255)  # #1ED760, uygulamanın tema yeşili
BAR = (0, 0, 0, 255)
SS = 8  # örnekleme katı
BAR_W = 0.125  # çubuk genişliği / boyut
GAP = 0.08  # çubuk arası / boyut
HEIGHTS = (0.27, 0.48, 0.36)  # çubuk boyları / boyut (sol, orta, sağ)
SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)


def draw(s: int) -> Image.Image:
    w = max(2, round(BAR_W * s))
    g = max(1, round(GAP * s))
    total = 3 * w + 2 * g
    x0 = (s - total) // 2
    big = Image.new("RGBA", (s * SS, s * SS), (0, 0, 0, 0))
    d = ImageDraw.Draw(big)
    d.ellipse((0, 0, s * SS - 1, s * SS - 1), fill=GREEN)
    for i, hr in enumerate(HEIGHTS):
        h = max(w, round(hr * s))
        y0 = (s - h) // 2
        x = x0 + i * (w + g)
        d.rounded_rectangle(
            (x * SS, y0 * SS, (x + w) * SS - 1, (y0 + h) * SS - 1),
            radius=w * SS // 2,
            fill=BAR,
        )
    # Pillow RGBA'yı önceden çarpılmış alfayla küçültür: kenar pikselleri yeşil kalır.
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
        print("ico boyutları:", sorted(ico.info.get("sizes", [])))


if __name__ == "__main__":
    main()
