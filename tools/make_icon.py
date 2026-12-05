"""Create the PodPeek icon from an AirPods case image with a transparent background.

  python make_icon.py preview <src> <out.png>          # compare 2 variants at several sizes, on light / dark backgrounds
  python make_icon.py build <src> <variant> <assets_dir>  # write PodPeek.ico + PodPeek.png (+ icon-source.png)
"""
import io
import struct
import sys

from PIL import Image, ImageDraw, ImageFilter

SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]


def load_subject(path):
    im = Image.open(path).convert("RGBA")
    # Ignore the nearly transparent halo when computing the bounding box
    alpha = im.getchannel("A").point(lambda a: 255 if a > 24 else 0)
    return im.crop(alpha.getbbox())


def squircle_mask(size, n=5.0, scale=4):
    big = size * scale
    mask = Image.new("L", (big, big), 0)
    px = mask.load()
    r = big / 2
    for y in range(big):
        dy = abs((y + 0.5 - r) / r) ** n
        if dy >= 1:
            continue
        half = (1 - dy) ** (1 / n) * r
        x0, x1 = int(round(r - half)), int(round(r + half))
        for x in range(x0, x1):
            px[x, y] = 255
    return mask.resize((size, size), Image.LANCZOS)


def gradient(size, c0=(10, 132, 255), c1=(94, 92, 230)):
    g = Image.new("RGB", (size, size))
    px = g.load()
    for y in range(size):
        for x in range(size):
            t = (x + y) / (2 * (size - 1))
            px[x, y] = tuple(int(c0[i] + (c1[i] - c0[i]) * t) for i in range(3))
    return g


def fit(subject, box):
    w, h = subject.size
    k = box / max(w, h)
    return subject.resize((max(1, round(w * k)), max(1, round(h * k))), Image.LANCZOS)


def render(subject, variant, size=1024):
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    if variant == "plate":
        plate = gradient(size).convert("RGBA")
        # subtle highlight on top, like iOS icons
        glow = Image.new("L", (size, size), 0)
        ImageDraw.Draw(glow).ellipse((-size * 0.2, -size * 0.75, size * 1.2, size * 0.45), fill=70)
        glow = glow.filter(ImageFilter.GaussianBlur(size * 0.08))
        plate = Image.composite(Image.new("RGBA", (size, size), (255, 255, 255, 255)), plate, glow)
        canvas.paste(plate, (0, 0), squircle_mask(size))
        body = fit(subject, size * 0.74)
        ox, oy = (size - body.width) // 2, int((size - body.height) / 2 - size * 0.01)
        shadow = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        sh_alpha = body.getchannel("A").point(lambda a: int(a * 0.38))
        shadow.paste((10, 20, 70, 255), (ox, oy + int(size * 0.035)), sh_alpha)
        shadow = shadow.filter(ImageFilter.GaussianBlur(size * 0.025))
        clip = squircle_mask(size)
        shadow.putalpha(Image.composite(shadow.getchannel("A"), Image.new("L", (size, size), 0), clip))
        canvas = Image.alpha_composite(canvas, shadow)
        canvas.alpha_composite(body, (ox, oy))
    else:  # freeform: case only, transparent background
        body = fit(subject, size * 0.94)
        canvas.alpha_composite(body, ((size - body.width) // 2, (size - body.height) // 2))
    return canvas


def downscale(img, s):
    out = img.resize((s, s), Image.LANCZOS)
    if s <= 32:
        out = out.filter(ImageFilter.UnsharpMask(radius=0.6, percent=60, threshold=1))
    return out


def preview(src, out):
    subject = load_subject(src)
    variants = ["plate", "freeform"]
    show = [256, 64, 48, 32, 24, 16]
    bgs = [(243, 243, 243), (32, 32, 32)]
    pad = 24
    col_w = sum(show) + pad * (len(show) + 1)
    sheet = Image.new("RGB", (col_w, (256 + pad * 2) * len(variants) * len(bgs)), (255, 255, 255))
    y = 0
    for v in variants:
        master = render(subject, v)
        for bg in bgs:
            band = Image.new("RGBA", (col_w, 256 + pad * 2), bg + (255,))
            x = pad
            for s in show:
                ic = downscale(master, s)
                band.alpha_composite(ic, (x, pad + (256 - s) // 2))
                x += s + pad
            sheet.paste(band.convert("RGB"), (0, y))
            y += 256 + pad * 2
    sheet.save(out)


def write_ico(master, path):
    frames = []
    for s in SIZES:
        buf = io.BytesIO()
        downscale(master, s).save(buf, "PNG", optimize=True)
        frames.append((s, buf.getvalue()))
    header = struct.pack("<HHH", 0, 1, len(frames))
    offset = 6 + 16 * len(frames)
    entries, blobs = b"", b""
    for s, data in frames:
        d = 0 if s >= 256 else s
        entries += struct.pack("<BBBBHHII", d, d, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
        blobs += data
    with open(path, "wb") as f:
        f.write(header + entries + blobs)


def build(src, variant, assets):
    subject = load_subject(src)
    master = render(subject, variant)
    write_ico(master, f"{assets}/PodPeek.ico")
    downscale(master, 256).save(f"{assets}/PodPeek.png", optimize=True)
    subject.save(f"{assets}/icon-source.png", optimize=True)


if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "preview":
        preview(sys.argv[2], sys.argv[3])
    else:
        build(sys.argv[2], sys.argv[3], sys.argv[4])
    print("ok")
