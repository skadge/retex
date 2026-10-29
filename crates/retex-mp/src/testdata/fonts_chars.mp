delimiters (); tracingonline:=1;
fontmaking:=1; designsize:=12;
def ch(expr c, w, h, d, i) = charcode:=c; charwd:=w; charht:=h; chardp:=d; charic:=i; shipout nullpicture; enddef;
for k=0 step 1 until 299: ch(k, 3+k/7, 5+k/5, k/9, k/13); endfor
ch(65, 5, 7, 2, 0.5); ch(66, 5, 7, 0, 0);
ch(300, 6, 0, 0, 0);
ch(-3, 4.5, 1, 1, 0);
show charexists 65, charexists 67, charexists 44, charexists 253;
ligtable "A": "B" kern 0.5;
charlist "0": "1": "2";
fontdimen 2: 3.5;
end
