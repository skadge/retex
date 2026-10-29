tracingonline:=1;
pen q[];
q1=makepen((0,0)--(1,0)--(2,0)--(2,0)--(2,2)--(1,1)--(0,2)--(0,0)--cycle); show q1;
q2=makepen((5,5)--(1,2)--(3,-1)--(6,0)--(4,3)--(2,2)--(0,0)--cycle); show q2;
q3=makepen((1,1)--(1,1)--cycle); show q3;
q4=makepen((0,0)--(4,0)--(2,0)--cycle); show q4;
q5=makepen((0,0)--(0,3)--(0,1)--(0,3)--cycle); show q5;
q6=makepen((1.3,0.7)--(-2.25,3)--(0.1,-4)--(3.33,1.5)--(-1,-1)--cycle); show q6;
show makepath q2;
show llcorner q2, urcorner q2, llcorner q6, urcorner q6;
show penoffset (-1,2) of q6; show penoffset (0,-1) of q6; show penoffset (1,0) of q6;
show penoffset (-1,0) of q1;  show penoffset (1,0) of q1;
show llcorner (pencircle scaled 3), urcorner (pencircle scaled 3);
show penoffset (0.001,0.0002) of (pencircle scaled 3);
show penoffset (400,-3000) of (pencircle scaled 3);
end
