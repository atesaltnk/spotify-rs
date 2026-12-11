"""spotify-rs logosu: kırmızı daire içinde bir nokta ve ondan sağa yayılan üç siyah ses dalgası
(bu proje için çizildi; Spotify'ın kendi logosu tescilli marka olduğu için kullanılmaz).

Her boyut ayrı çizilir; çizgiler 8 kat örneklemeyle yumuşatılır. Çıktı: icon.ico (çok boyutlu;
build.rs exe'ye gömer, src/winicon.rs pencereye verir), icon.png (256) ve istenirse önizleme
(koyu ve açık zeminde küçük boyutlar 4 kat büyütülmüş).
Kullanım: python assets/make_icon.py [çıktı klasörü, varsayılan bu klasör] [önizleme.png]
Gerekli: Pillow.
"""
import math
import sys
from pathlib import Path

from PIL import Image, ImageDraw

RED = (233, 20, 41, 255)  # #E91429
INK = (0, 0, 0, 255)
SS = 8  # örnekleme katı
DOT = (0.30, 0.50)  # dalgaların çıktığı noktanın merkezi / boyut
DOT_R = 0.075  # nokta yarıçapı / boyut
WAVES = (0.19, 0.31, 0.43)  # dalga yarıçapları / boyut
WAVES_SMALL = (0.22, 0.40)  # 24 piksel ve altı: üç dalga birbirine karışır, iki dalga çizilir
SPAN = 52  # dalganın yataydan her iki yana açısı (derece)
STROKE = 0.082  # dalga kalınlığı / boyut
SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)


def draw(s: int) -> Image.Image:
    n = s * SS
    big = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(big)
    d.ellipse((0, 0, n - 1, n - 1), fill=RED)
    cx, cy = DOT[0] * n, DOT[1] * n
    r = DOT_R * n
    d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=INK)
    half = max(STROKE * s, 1.6 if s <= 24 else 1.15) * SS / 2  # küçük boyutlarda çizgi 1 pikselden incelmesin
    for wr in (WAVES_SMALL if s <= 24 else WAVES):
        rad = wr * n
        # Yay, uçları yuvarlak olsun diye sık dizilmiş disklerle çizilir.
        steps = max(24, int(rad * math.radians(2 * SPAN) / (half / 3)))
        for i in range(steps + 1):
            a = math.radians(-SPAN + 2 * SPAN * i / steps)
            x, y = cx + rad * math.cos(a), cy - rad * math.sin(a)
            d.ellipse((x - half, y - half, x + half, y + half), fill=INK)
    # Pillow RGBA'yı önceden çarpılmış alfayla küçültür: kenar pikselleri kırmızı kalır.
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
