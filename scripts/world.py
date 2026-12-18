"""Rebuild the embedded equirectangular atlas. Offline build tool, not used by CI.

Pass ne_50m_admin_0_countries.geojson and SR_50M.zip from Natural Earth
(see THIRD_PARTY.md). Requires Pillow, numpy, scipy.
"""
import json
from pathlib import Path
import sys
import zipfile

import numpy as np
from PIL import Image, ImageDraw
from scipy.ndimage import gaussian_filter

out = Path(__file__).resolve().parents[1] / 'assets'
out.mkdir(exist_ok=True)
width, height = 4096, 2048
mask = Image.new("L", (width * 2, height * 2))
edges = Image.new("L", mask.size)
land, lines = ImageDraw.Draw(mask), ImageDraw.Draw(edges)

# Dependencies / small islands missing as separate admin-0 features.
centers = {
    'RE': (55.53, -21.13, 'Реюньон', 'Réunion'),
    'YT': (45.15, -12.8, 'Майотта', 'Mayotte'),
    'CX': (105.63, -10.49, 'Остров Рождества', 'Christmas Island'),
    'SJ': (16, 78, 'Шпицберген и Ян-Майен', 'Svalbard and Jan Mayen'),
    'UM': (-177.37, 28.2, 'Внешние острова США', 'US Outlying Islands'),
    'MQ': (-61, 14.65, 'Мартиника', 'Martinique'),
    'CC': (96.83, -12.15, 'Кокосовые острова', 'Cocos Islands'),
    'BV': (3.4, -54.42, 'Остров Буве', 'Bouvet Island'),
    'GP': (-61.55, 16.23, 'Гваделупа', 'Guadeloupe'),
    'TK': (-171.8, -9.17, 'Токелау', 'Tokelau'),
    'GF': (-53, 4, 'Французская Гвиана', 'French Guiana'),
    'GI': (-5.35, 36.14, 'Гибралтар', 'Gibraltar'),
    'BQ': (-68.28, 12.15, 'Карибские Нидерланды', 'Caribbean Netherlands'),
}
for feature in json.loads(Path(sys.argv[1]).read_bytes())['features']:
    geom, prop = feature['geometry'], feature['properties']
    code = prop['ISO_A2_EH']
    if len(code) == 2:
        centers[code] = (prop['LABEL_X'], prop['LABEL_Y'], prop['NAME_RU'], prop['NAME_EN'])
    polygons = geom['coordinates']
    if geom['type'] == 'Polygon':
        polygons = [polygons]
    for polygon in polygons:
        for i, ring in enumerate(polygon):
            points = [((x + 180) * mask.width / 360, (90 - y) * mask.height / 180) for x, y in ring]
            land.polygon(points, fill=0 if i else 255)
            lines.line(points, fill=255, width=2)

with (out / 'countries.tsv').open('w', encoding='utf8', newline='\n') as f:
    for code, (x, y, ru, en) in sorted(centers.items()):
        print(code, round(x, 3), round(y, 3), ru, en, sep='\t', file=f)

def plane(img):
    return np.asarray(img.resize((width, height), Image.Resampling.LANCZOS), dtype=np.float32) / 255

with zipfile.ZipFile(sys.argv[2]) as archive:
    relief = plane(Image.open(archive.open("SR_50M.tif")).convert("L"))
borders = plane(edges)
surface = plane(mask)
shading = (relief - gaussian_filter(relief, 10)) * 27
index = surface * np.clip(5 + shading, 2, 9) + gaussian_filter(borders, 3) * 7
index += borders * (13 - index)
atlas = Image.fromarray(np.rint(index).clip(0, 15).astype('uint8'))
palette = [(5, 15, 30), (8, 21, 39), (10, 26, 46), (14, 32, 54),
           (18, 39, 64), (22, 46, 73), (27, 55, 86), (33, 65, 99),
           (41, 77, 114), (52, 94, 135), (65, 112, 154), (82, 135, 178),
           (110, 162, 202), (137, 186, 218), (152, 199, 224), (170, 212, 232)]
atlas.putpalette([v for color in palette for v in color])
atlas.save(out / 'world.png', bits=4, optimize=True)
