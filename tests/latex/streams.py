#!/usr/bin/env python3
"""Prints the page and form content streams of a PDF, one per paragraph, in a
canonical order, with font resource numbers (which depend on font loading
order) replaced by F, then the font descriptors' metrics and glyph lists.
Only the standard library: streams are found by their 'stream' keyword and
inflated when they are Flate-compressed (object streams included)."""
import re, sys, zlib

def streams(data):
    for m in re.finditer(rb'(?<!end)stream\r?\n', data):
        start = m.end()
        end = data.find(b'endstream', start)
        if end < 0:
            continue
        raw = data[start:end]
        try:
            yield zlib.decompress(raw)
        except zlib.error:
            yield raw

def is_content(s):
    # Text, rules or XObjects, but not CMaps, fonts or object streams.
    return (b' Tf' in s or b' re f' in s or b' Do\n' in s or b' l S' in s) and b'begincmap' not in s and b'/Type' not in s[:200]

def descriptors(data):
    """'name key value ...' for each font descriptor, the subset tag dropped."""
    keys = ['Flags', 'FontBBox', 'Ascent', 'CapHeight', 'Descent', 'ItalicAngle', 'StemV', 'XHeight', 'CharSet']
    for m in re.finditer(rb'/Type\s*/FontDescriptor(.*?)(?=/FontFile|>>)', data, re.S):
        d = m.group(1).decode('latin-1')
        name = re.search(r'/FontName\s*/(?:[A-Z]{6}\+)?(\S+)', d)
        vals = []
        for k in keys:
            v = re.search(r'/' + k + r'\s*(\[[^\]]*\]|\([^)]*\)|\S+)', d)
            vals.append(k + ' ' + (' '.join(v.group(1).split()) if v else '-'))
        yield (name.group(1) if name else '?') + ': ' + ', '.join(vals)

out = []
descs = set()
for s in streams(open(sys.argv[1], 'rb').read()):
    if is_content(s):
        out.append(re.sub(rb'/F\d+', b'/F', s).decode('latin-1').rstrip('\n'))
    descs.update(descriptors(s))
data = open(sys.argv[1], 'rb').read()
descs.update(descriptors(data))
print('\n\n'.join(sorted(out)))
print()
print('\n'.join(sorted(descs)))
