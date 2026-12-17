import math
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
SOURCE = Path(r"D:\Gemini-work\usage-ball-brand\logo-only-chosen.webp")
ICONS_DIR = ROOT / "src-tauri" / "icons"
MARKS_DIR = ROOT / "src" / "marks"
WORK_DIR = ROOT / ".work" / "icons"

CENTER_X = 802.5
CENTER_Y = 804.5
CROP_HALF = 636  # 1272x1272 -> outer ring ~88% of canvas
SPHERE_R = 422.0
RING_R = 545.0


def crop_master(src: Image.Image) -> Image.Image:
    left = int(round(CENTER_X - CROP_HALF))
    top = int(round(CENTER_Y - CROP_HALF))
    size = CROP_HALF * 2
    return src.crop((left, top, left + size, top + size)).convert("RGBA")


def rounded_rect_mask(size: int, radius: float, scale: int = 4) -> Image.Image:
    big = size * scale
    mask = Image.new("L", (big, big), 0)
    draw = ImageDraw.Draw(mask)
    draw.rounded_rectangle((0, 0, big - 1, big - 1), radius=radius * scale, fill=255)
    return mask.resize((size, size), Image.Resampling.LANCZOS)


def apply_squircle_badge(master: Image.Image, size: int) -> Image.Image:
    base = master.resize((size, size), Image.Resampling.LANCZOS)
    radius = size * 0.22
    mask = rounded_rect_mask(size, radius)
    base.putalpha(mask)

    # Subtle 1px inner border so dark badge doesn't melt into dark taskbar
    border_scale = 4
    bs = size * border_scale
    border = Image.new("RGBA", (bs, bs), (0, 0, 0, 0))
    bd = ImageDraw.Draw(border)
    bd.rounded_rectangle(
        (border_scale * 0.5, border_scale * 0.5, bs - border_scale * 0.5 - 1, bs - border_scale * 0.5 - 1),
        radius=radius * border_scale,
        outline=(196, 184, 255, 34),
        width=max(2, border_scale),
    )
    border_small = border.resize((size, size), Image.Resampling.LANCZOS)
    return Image.alpha_composite(base, border_small)


def draw_disconnected_arc(size: int, stroke_px: float, ring_ratio: float = RING_R / (CROP_HALF * 2)) -> Image.Image:
    """Draw anti-aliased disconnected outer arc matching logo-only-chosen.webp."""
    ss = 4
    s = size * ss
    cx = cy = (s - 1) / 2.0
    r = ring_ratio * s
    w = stroke_px * ss

    yy, xx = np.mgrid[:s, :s].astype(np.float32)
    dx = xx - cx
    dy = yy - cy
    dist = np.hypot(dx, dy)

    # Angle in degrees clockwise from 6 o'clock (bottom = 0 deg, 9 o'clock = 90, 12 = 180, 3 = 270, 6 = 360)
    # Wait: atan2(-dx, dy) gives 0 at bottom (0, +1), 90 at left (-1, 0), 180 at top (0, -1), 270 at right (+1, 0)
    ang = (np.degrees(np.arctan2(-dx, dy)) + 360.0) % 360.0

    # Arc runs clockwise from ~55 deg (about 7:30) through 180 (top) and 270 (right) to 356 deg (near 6:00)
    start_deg = 52.0
    end_deg = 355.0
    in_arc = (ang >= start_deg) & (ang <= end_deg)
    t = np.clip((ang - start_deg) / (end_deg - start_deg), 0.0, 1.0)

    # Radial alpha (anti-aliased stroke)
    half_w = w / 2.0
    radial_alpha = np.clip((half_w + 0.8 - np.abs(dist - r)) / 1.6, 0.0, 1.0)

    # Fade in at tail (t: 0..0.28), solid bright through top/right/bottom
    tail_alpha = np.clip(t / 0.28, 0.0, 1.0) ** 1.3
    alpha = np.where(in_arc, radial_alpha * tail_alpha, 0.0)

    # Rounded cap at 6 o'clock end_deg
    end_rad = math.radians(end_deg)
    cap_x = cx - r * math.sin(end_rad)
    cap_y = cy + r * math.cos(end_rad)
    cap_dist = np.hypot(xx - cap_x, yy - cap_y)
    cap_alpha = np.clip((half_w + 0.8 - cap_dist) / 1.6, 0.0, 1.0)
    alpha = np.maximum(alpha, cap_alpha)

    # Color gradient along arc: deep indigo-violet -> bright lavender-blue -> vivid violet at 6 o'clock cap
    c_r = np.interp(t, [0.0, 0.35, 0.65, 1.0], [92, 130, 152, 118])
    c_g = np.interp(t, [0.0, 0.35, 0.65, 1.0], [72, 114, 136, 90])
    c_b = np.interp(t, [0.0, 0.35, 0.65, 1.0], [215, 255, 255, 248])

    rgba = np.zeros((s, s, 4), dtype=np.uint8)
    rgba[..., 0] = np.clip(c_r, 0, 255).astype(np.uint8)
    rgba[..., 1] = np.clip(c_g, 0, 255).astype(np.uint8)
    rgba[..., 2] = np.clip(c_b, 0, 255).astype(np.uint8)
    rgba[..., 3] = np.clip(alpha * 255.0, 0, 255).astype(np.uint8)

    img = Image.fromarray(rgba, mode="RGBA")
    return img.resize((size, size), Image.Resampling.LANCZOS)


def build_transparent_icon(master: Image.Image, size: int, stroke_px: float | None = None) -> Image.Image:
    """Extract transparent-background glass sphere + crisp disconnected outer arc."""
    w, h = master.size
    arr = np.asarray(master, dtype=np.float32)
    yy, xx = np.mgrid[:h, :w].astype(np.float32)
    cx = (w - 1) / 2.0
    cy = (h - 1) / 2.0
    r = np.hypot(xx - cx, yy - cy)

    # Smooth sphere mask (keep glass sphere, remove dark square background)
    sphere_alpha = np.clip((SPHERE_R + 1.5 - r) / 4.0, 0.0, 1.0)
    sphere_arr = arr.copy()
    sphere_arr[..., 3] = sphere_alpha * 255.0
    sphere_img = Image.fromarray(sphere_arr.astype(np.uint8), mode="RGBA").resize(
        (size, size), Image.Resampling.LANCZOS
    )
    if size >= 64:
        sphere_img = sphere_img.filter(ImageFilter.UnsharpMask(radius=0.8, percent=55, threshold=2))

    if stroke_px is None:
        stroke_px = size * (7.2 / 128.0)

    arc = draw_disconnected_arc(size, stroke_px=stroke_px)
    return Image.alpha_composite(sphere_img, arc)


def build_transparent_mark(master: Image.Image, size: int = 128) -> Image.Image:
    """Extract transparent-background glass sphere + crisp outer arc for in-app header."""
    return build_transparent_icon(master, size, stroke_px=7.2)


def build_preview_sheet(ico_frames: list[Image.Image], mark: Image.Image) -> None:
    WORK_DIR.mkdir(parents=True, exist_ok=True)
    sheet = Image.new("RGBA", (860, 420), (24, 26, 36, 255))
    draw = ImageDraw.Draw(sheet)

    # Three background bands: dark, light, gradient-like blue-orange
    draw.rectangle((0, 0, 860, 140), fill=(18, 20, 30, 255))
    draw.rectangle((0, 140, 860, 280), fill=(238, 241, 248, 255))
    draw.rectangle((0, 280, 860, 420), fill=(44, 118, 178, 255))

    x_positions = [30, 130, 220, 300, 370, 430]
    # ico_frames order: 256, 128, 64, 48, 32, 24, 16 -> pick 64, 48, 32, 24, 16 + mark
    picks = [f for f in ico_frames if f.width in (64, 48, 32, 24, 16)]
    for band_y in (36, 176, 316):
        for idx, frame in enumerate(picks):
            x = x_positions[idx]
            y = band_y + (64 - frame.height) // 2
            sheet.alpha_composite(frame, (x, y))
        mark_24 = mark.resize((24, 24), Image.Resampling.LANCZOS)
        mark_48 = mark.resize((48, 48), Image.Resampling.LANCZOS)
        sheet.alpha_composite(mark_48, (540, band_y + 8))
        sheet.alpha_composite(mark_24, (620, band_y + 20))

    sheet.save(WORK_DIR / "ico-preview-sheet.png")


def main() -> None:
    if not SOURCE.exists():
        raise FileNotFoundError(f"Missing source logo: {SOURCE}")

    ICONS_DIR.mkdir(parents=True, exist_ok=True)
    MARKS_DIR.mkdir(parents=True, exist_ok=True)

    src = Image.open(SOURCE)
    master = crop_master(src)

    # 512x512 icon.png (transparent background, glass sphere + disconnected outer arc)
    icon_512 = build_transparent_icon(master, 512)
    icon_512.save(ICONS_DIR / "icon.png")

    # Multi-resolution ICO frames (transparent background, enhanced outer ring at small sizes)
    custom_strokes = {
        64: 4.0,
        48: 3.2,
        32: 2.4,
        24: 2.0,
        16: 1.6,
    }
    sizes = [256, 128, 64, 48, 32, 24, 16]
    frames: list[Image.Image] = [
        build_transparent_icon(master, sz, stroke_px=custom_strokes.get(sz))
        for sz in sizes
    ]

    # Save icon.ico with all 7 RGBA frames
    frames[0].save(
        ICONS_DIR / "icon.ico",
        format="ICO",
        append_images=frames[1:],
    )

    # Save transparent in-app brand-logo.png
    brand_mark = build_transparent_mark(master, 128)
    brand_mark.save(MARKS_DIR / "brand-logo.png")

    build_preview_sheet(frames, brand_mark)
    print("Generated:", ICONS_DIR / "icon.ico", ICONS_DIR / "icon.png", MARKS_DIR / "brand-logo.png")


if __name__ == "__main__":
    main()
