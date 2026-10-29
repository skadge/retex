tracingonline:=1; delimiters ();
pair right, up, down, left, origin; right=(1,0); up=(0,1); down=(0,-1); left=(-1,0); origin=(0,0);
vardef dir primary d = right rotated d enddef;
let abs = length;
def -- = {curl 1}..{curl 1} enddef;
def ... = ..tension atleast 1.. enddef;
vardef direction expr t of p = postcontrol t of p - precontrol t of p enddef;
vardef unitvector primary z = z/abs z enddef;
vardef whatever = save ?; ? enddef;
transform identity; for z=origin,right,up: z transformed identity = z; endfor
for t=0 step 7 until 370: show sind t, cosd t; endfor
show sind 90, cosd 90, sind -90, cosd 180, sind 270, sind -270, cosd -180;
show sind 1e-20, cosd 1e-20, sind 3600.5, sind -45.25;
show angle(1,1), angle(-1,0), angle(0,-1), angle(-3,-4), angle(1e-30,1), angle(1,1e-30), angle(-1,-0);
show angle(0,0);
show dir 30, dir 45, dir 0, dir -120;
path p; p = (0,0)..(10,5)..(20,0)..(30,-10)..cycle;
show p;
show (0,0)..(3,4){dir 60}..tension 2..(10,0);
show (0,0){up}...(5,5)...{down}(10,0);
show (0,0)..controls (1,2) and (3,4)..(5,0)--(6,6)--cycle;
show (0,0){curl 2}..(1,1)..{curl 0}(2,0);
show length p, point 1.5 of p, precontrol 2 of p, postcontrol 0.3 of p, direction 1.2 of p;
show arclength p, arctime 10 of p;
show p intersectiontimes ((0,-20)--(15,20));
show (0,0)--(10,10) intersectiontimes ((0,10)--(10,0));
show subpath (0.5,2.5) of p;
show (1,2) rotated 30, (1,2) slanted 0.5, (1,2) scaled 1/3, (1,2) zscaled (3,4);
transform T; T = identity rotated 17 shifted (3,4) xscaled 2;
show T, inverse T, (1,1) transformed T;
show (3,4)*2/3, abs(3,4), unitvector(3,4), length(1,1);
pair z; z = whatever[(0,0),(10,10)]; z = whatever[(0,10),(10,0)]; show z;
numeric a,b; 3a+2b=7; a-b=1/3; show a,b;
numberprecision:=12;
for t=0 step 13 until 370: show sind t, cosd t; endfor
show angle(1,1), angle(-3,-4), dir 30;
show p;
path q; q = (0,0)..(10,5)..(20,0)..(30,-10)..cycle;
show q;
show arclength q, q intersectiontimes ((0,-20)--(15,20));
numeric c,d; 3c+2d=7; c-d=1/3; show c,d;
show cosd 986.64;
numberprecision:=20; show cosd 4487.5, sind 47790.29563913;
numberprecision:=34; show sind 50039;
end
