"""The two small fonts the note editor swaps in for Markdown's marks (inline-ui/assets/fonts):
Inline Hidden has no width and draws nothing; Inline Marks draws a list mark as a dot and a quote mark as a bar."""
import sys
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
def build(family, path, draw):
    chars=[c for c in list(range(0x20,0x7f))+list(range(0xa0,0x180))]
    pens={".notdef":(0,None),"none":(0,None),**draw}
    fb=FontBuilder(1000,isTTF=True); fb.setupGlyphOrder(list(pens))
    cmap={c:"none" for c in chars}
    if draw: cmap={ord(c):("dot" if c in "-*+" else "bar") for c in "-*+>"}
    fb.setupCharacterMap(cmap); g={}
    for n,(w,f) in pens.items():
        p=TTGlyphPen(None)
        if f: f(p)
        g[n]=p.glyph()
    fb.setupGlyf(g); fb.setupHorizontalMetrics({n:(w,0) for n,(w,_) in pens.items()})
    fb.setupHorizontalHeader(ascent=1005,descent=-295); ps=family.replace(" ","")+"-Regular"; fb.setupNameTable({"familyName":family,"styleName":"Regular","uniqueFontIdentifier":ps,"fullName":family,"version":"Version 1.000","psName":ps})
    fb.setupOS2(sTypoAscender=1005,sTypoDescender=-295,usWinAscent=1005,usWinDescent=295); fb.setupPost(); fb.save(path)
def dot(p):
    x,y,r,k=290,340,118,65
    p.moveTo((x+r,y))
    for a in ((x+r,y-k,x+k,y-r,x,y-r),(x-k,y-r,x-r,y-k,x-r,y),(x-r,y+k,x-k,y+r,x,y+r),(x+k,y+r,x+r,y+k,x+r,y)):
        # quadratic through one corner point is near enough at this size
        ex,ey=a[4],a[5]; p.qCurveTo((a[0] if a[0] in(x+r,x-r) else a[2], a[1] if a[1] in (y-r,y+r) else a[3]),(ex,ey))
    p.closePath()
def bar(p):
    p.moveTo((60,-230)); p.lineTo((60,950)); p.lineTo((150,950)); p.lineTo((150,-230)); p.closePath()
o=sys.argv[1]
build("Inline Hidden",o+"/InlineHidden.ttf",{})
build("Inline Marks",o+"/InlineMarks.ttf",{"dot":(600,dot),"bar":(330,bar)})
