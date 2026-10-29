path p, q, c; pen tri;
p = (0,0)..(10,10)..(20,0); q = (0,10)..(10,0)..(20,10); c = fullcircle scaled 10;
tri = makepen ((0,0)..(1,0)..(0,1)..cycle);
show length p, length c, point 1.5 of p, precontrol 1 of p, postcontrol 0.5 of p, point -1 of c, point 9.3 of c, point 5 of p, point -2.5 of c;
show subpath (0.5,1.7) of p, subpath (1.5,0.2) of p, subpath (-1,2.5) of c, subpath (1,1) of p, subpath (0.5,0.5) of p;
show reverse p, arclength p, arctime 10 of p, directiontime (1,0) of p, directiontime (0,-1) of c, p intersectiontimes q;
show turningnumber c, turningnumber reverse c, turningnumber ((0,0)..(10,0)..(10,10)..(5,-5)..cycle), cycle p, cycle c, llcorner p, urcorner c, lrcorner pencircle, ulcorner tri;
show penoffset (1,1) of tri, penoffset (1,0) of (pencircle scaled 3), tri, makepath tri, makepath (pencircle xscaled 2);
show p scaled 2 rotated 10, pencircle xscaled 3 rotated 20, tri slanted 1, envelope tri of p, boundingpath pencircle of p, boundingpath tri of q;
show (3,4) intersectiontimes p, arclength (3,4), reverse (3,4), length (subpath (2,1) of c);
end
