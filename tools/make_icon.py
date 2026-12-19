#!/usr/bin/env python3
"""Render the app icon from assets/logo/mark.svg: icon.png (256 px) and icon.ico
(16/32/48/256, each size rendered from the SVG rather than scaled down).

Usage: python3 tools/make_icon.py [out_dir]   (default: assets)
Needs Pillow and google-chrome (headless).
"""
import pathlib
import subprocess
import sys
import tempfile

from PIL import Image

MARK = pathlib.Path(__file__).resolve().parent.parent / "assets/logo/mark.svg"
SIZES = (16, 32, 48, 256)


def render(px, tmp):
    page, shot = tmp / f"{px}.html", tmp / f"{px}.png"
    page.write_text(f'<body style="margin:0"><img src="{MARK.as_uri()}" width="{px}" height="{px}" style="display:block">')
    # Chrome keeps a minimum window size, so shoot a larger canvas and crop.
    subprocess.run(
        ["google-chrome", "--headless=new", "--no-sandbox", "--hide-scrollbars",
         "--force-device-scale-factor=1", "--default-background-color=00000000",
         "--allow-file-access-from-files", "--window-size=600,600", f"--screenshot={shot}", page.as_uri()],
        check=True, capture_output=True, timeout=120)
    return Image.open(shot).convert("RGBA").crop((0, 0, px, px))


def main():
    out = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "assets")
    with tempfile.TemporaryDirectory() as t:
        imgs = {px: render(px, pathlib.Path(t)) for px in SIZES}
    imgs[256].save(out / "icon.png")
    imgs[256].save(out / "icon.ico", sizes=[(px, px) for px in SIZES], append_images=[imgs[px] for px in SIZES[:-1]])


if __name__ == "__main__":
    main()
