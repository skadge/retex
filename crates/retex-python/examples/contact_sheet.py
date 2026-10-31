"""Every page of a document as thumbnails, in one image."""

import sys

from PIL import Image

import retex

doc = retex.Retex().compile_file(sys.argv[1])
pages = doc.to_pil(page=None, dpi=24)
columns = min(8, len(pages))
w, h = pages[0].size
sheet = Image.new("RGB", (columns * (w + 8) + 8, -(-len(pages) // columns) * (h + 8) + 8), "#bbb")
for i, page in enumerate(pages):
    sheet.paste(page, (8 + (i % columns) * (w + 8), 8 + (i // columns) * (h + 8)))
sheet.save("contact_sheet.png")
print(f"{doc.pages} pages, built in {doc.seconds:.1f} s ({doc.passes} passes)")
