from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter

root = Path(__file__).resolve().parents[1] / "src-tauri" / "icons"
root.mkdir(parents=True, exist_ok=True)
size = 256
base = Image.new("RGBA", (size, size))
d = ImageDraw.Draw(base)
d.ellipse((7, 7, 249, 249), fill=(16, 29, 63, 255), outline=(168, 190, 255, 255), width=5)
d.ellipse((24, 23, 232, 231), outline=(93, 244, 205, 75), width=11)
d.arc((25, 24, 231, 230), -88, 246, fill=(104, 249, 214, 255), width=10)
d.arc((14, 14, 242, 242), 200, 300, fill=(235, 247, 255, 255), width=5)
glow = Image.new("RGBA", base.size)
g = ImageDraw.Draw(glow)
g.ellipse((28, 31, 117, 87), fill=(197, 235, 255, 110))
g.ellipse((77, 173, 207, 231), fill=(44, 182, 233, 92))
base.alpha_composite(glow.filter(ImageFilter.GaussianBlur(19)))
base.save(root / "icon.png")
base.save(root / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
