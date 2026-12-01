#!/usr/bin/env python3
"""Makes Harlo's reading cuts of its fonts: the same letters, with room
between the lines.

Slint's styled text, which draws messages and code blocks, spaces its lines
by the font's own measures and takes no line height or weight of its own.
Inter sets lines 1.21 times its size apart and JetBrains Mono 1.32; reading
wants 1.5 for text and 1.45 for code. So the chat draws from copies whose line
gap makes up the difference, under family names of their own ("Harlo Reading",
"Harlo Code"), and the rest of the window keeps the fonts as released, where a
line gap would stretch every row and menu. "Harlo Heading" is Inter's SemiBold
as a family's only face, for headings in a message: styled text can only ask
for regular or bold.

"Harlo Inline" is JetBrains Mono for code inside a sentence. Styled text
frames such code, and sizes the frame from the font's measures: its capital
height, its ascent and its descent. As released, the frame runs through the
tops of brackets and sits on descenders. The cut states larger measures, so
the frame clears both, and no larger than the text around it has room for,
so the lines stay evenly apart. The frame is also exactly as wide as the
letters, so the cut moves the first letter of a run in from its start and
gives the last one room after it: positioning rules in the font, which leave
the text itself as it is to select, copy and wrap.

    python3 tools/reading-fonts.py

Reads and writes crates/harlo/ui/fonts. Needs fontTools.
"""

import os
import sys

from fontTools.otlLib import builder as otl
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables import otTables as ot

FONTS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "crates", "harlo", "ui", "fonts")

# The faces a message or a code block is drawn in: (file suffix, style name).
FACES = [("Regular", "Regular"), ("Bold", "Bold"), ("Italic", "Italic"), ("BoldItalic", "Bold Italic")]

# (source file, the cut's file, the cut's family, its style, lines apart as a share of the size)
CUTS = (
    [(f"Inter-{suffix}", f"HarloReading-{suffix}", "Harlo Reading", style, 1.5) for suffix, style in FACES]
    + [(f"JetBrainsMono-{suffix}", f"HarloCode-{suffix}", "Harlo Code", style, 1.45) for suffix, style in FACES]
    + [("Inter-SemiBold", "HarloHeading-Regular", "Harlo Heading", "Regular", 1.3)]
)


# The inline cut's measures, in thousandths of the size. The frame reaches
# the capital height plus 0.15 of the ascent above the baseline, and 0.4 of
# the descent plus 0.15 of the ascent below it: 1.05 and 0.35 here, past
# brackets (0.84 and 0.12) and descenders (0.18) with a line's width to spare.
INLINE = {"ascent": 1250, "descent": 400, "capitals": 860}

# The room inside each end of the frame, in thousandths of the size: about
# four pixels at the size code in a sentence is drawn.
INLINE_SIDE = 340


def cut(source, target, family, style, apart):
    font = TTFont(source)
    hhea, os2 = font["hhea"], font["OS/2"]
    natural = hhea.ascent - hhea.descent
    gap = round(apart * font["head"].unitsPerEm) - natural
    if gap < 0:
        sys.exit(f"{source}: its lines are already further apart than {apart}")
    # Both tables: which one a renderer reads depends on the font's flags.
    hhea.lineGap = gap
    os2.sTypoLineGap = gap
    rename(font, family, style)
    font.save(target)
    return gap


def inline(source, target, family, style):
    font = TTFont(source)
    hhea, os2 = font["hhea"], font["OS/2"]
    unit = font["head"].unitsPerEm / 1000
    ascent, descent = round(INLINE["ascent"] * unit), round(INLINE["descent"] * unit)
    hhea.ascent = os2.sTypoAscender = os2.usWinAscent = ascent
    hhea.descent = os2.sTypoDescender = -descent
    os2.usWinDescent = descent
    os2.sCapHeight = round(INLINE["capitals"] * unit)
    pad_runs(font, round(INLINE_SIDE * unit))
    rename(font, family, style)
    font.save(target)


def pad_runs(font, side):
    """Gives a shaped run `side` of room before its first glyph and after its last.

    Positioning rules can't name a run's ends, but they can name every glyph
    that isn't at one: every glyph gets the room on both sides, then a glyph
    with one before it gives the room before back, and a glyph with one after
    it the room after. They go in `kern`, which shapers apply unasked.
    """
    glyphs = font.getGlyphOrder()
    ids = font.getReverseGlyphMap()
    table = font["GPOS"].table
    first = len(table.LookupList.Lookup)

    def single(**value):
        return otl.buildLookup(otl.buildSinglePos({name: otl.buildValue(value) for name in glyphs}, ids))

    def chained(before, after, lookup):
        every = lambda: otl.buildCoverage(glyphs, ids)
        rule = ot.ChainContextPos()
        rule.Format = 3
        rule.BacktrackCoverage = [every()] if before else []
        rule.InputCoverage = [every()]
        rule.LookAheadCoverage = [every()] if after else []
        record = ot.PosLookupRecord()
        record.SequenceIndex = 0
        record.LookupListIndex = lookup
        rule.PosLookupRecord = [record]
        return otl.buildLookup([rule])

    table.LookupList.Lookup += [
        single(XPlacement=side, XAdvance=2 * side),
        single(XPlacement=-side, XAdvance=-side),
        single(XAdvance=-side),
        chained(True, False, first + 1),
        chained(False, True, first + 2),
    ]
    table.LookupList.LookupCount = len(table.LookupList.Lookup)

    record = ot.FeatureRecord()
    record.FeatureTag = "kern"
    record.Feature = ot.Feature()
    record.Feature.FeatureParams = None
    record.Feature.LookupListIndex = [first, first + 3, first + 4]
    record.Feature.LookupCount = 3
    # Features are listed by tag: it takes its place, and those after it move up one.
    records = table.FeatureList.FeatureRecord
    if any(existing.FeatureTag == "kern" for existing in records):
        sys.exit("the font has a kern feature already: add the lookups to it")
    at = sum(1 for existing in records if existing.FeatureTag < "kern")
    records.insert(at, record)
    table.FeatureList.FeatureCount = len(records)
    for script in table.ScriptList.ScriptRecord:
        systems = [script.Script.DefaultLangSys] + [r.LangSys for r in script.Script.LangSysRecord]
        for system in filter(None, systems):
            system.FeatureIndex = [at] + [i + 1 if i >= at else i for i in system.FeatureIndex]
            system.FeatureCount = len(system.FeatureIndex)
            if system.ReqFeatureIndex != 0xFFFF and system.ReqFeatureIndex >= at:
                system.ReqFeatureIndex += 1


def rename(font, family, style):
    names = font["name"]
    version = names.getDebugName(5) or ""
    postscript = (family + "-" + style).replace(" ", "")
    for record in list(names.names):
        if record.nameID in (16, 17):
            names.removeNames(nameID=record.nameID)
    for name_id, text in (
        (1, family),
        (2, style),
        (3, f"{version};{postscript}"),
        (4, f"{family} {style}"),
        (6, postscript),
    ):
        for record in list(names.names):
            if record.nameID == name_id:
                record.string = text


def main():
    for source, target, family, style, apart in CUTS:
        gap = cut(os.path.join(FONTS, source + ".ttf"), os.path.join(FONTS, target + ".ttf"), family, style, apart)
        print(f"{target}.ttf: line gap {gap}")
    for suffix, style in FACES:
        target = f"HarloInline-{suffix}.ttf"
        inline(os.path.join(FONTS, f"JetBrainsMono-{suffix}.ttf"), os.path.join(FONTS, target), "Harlo Inline", style)
        print(f"{target}: frame measures")


if __name__ == "__main__":
    main()
