path p, c; picture pic;
p = (0,0)..(10,10)..(20,0); c = fullcircle scaled 10;
def mk = hide(pic := nullpicture; addto pic contour c withcolor (1,0,0); addto pic doublepath p withpen pencircle scaled 2 withcolor (0.1,0.2,0.3,0.4)) pic enddef;
show llcorner mk, urcorner mk, length mk, filled mk, stroked mk, textual mk, redpart mk, colormodel mk, greenpart mk, pathpart mk, penpart mk, textpart mk, prescriptpart mk, xpart mk;
show llcorner (mk shifted (1,2)), urcorner (mk rotated 90), llcorner (mk scaled 2), urcorner (mk slanted 1), length (mk shifted (1,2)), lrcorner (mk xscaled -1), ulcorner (mk yscaled -2 shifted (3,0)), pathpart (mk zscaled (1,1));
show length nullpicture, llcorner nullpicture, pathpart nullpicture, penpart nullpicture;
end
