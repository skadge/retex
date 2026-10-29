tracingonline:=1;
input plain;
defaultcolormodel := 5;
numberprecision:=12;
input PfCCalculatrice;
LargeurEcran:=120;
boolean Calcul;
Calcul=true;
print:=false;
Math:=true;
beginfig(1);
LCD("2/3+1")(2/3+1)(0);
LCD("sqrt(2)")(sqrt(2))(0);
LCD("3**0.5")(3**0.5)(0);
LCD("tand(30)")(tand(30))(1);
LCD("arcsind(0.5)")(arcsind(0.5))(0);
LCD("arctand(1)")(arctand(1))(0);
show decimal(2/3+1), decimal(3**0.5), decimal(tand(30)), decimal(arcsind(0.5)), decimal(arccosd(0.2)), decimal(arctand(1));
show 2**10, 2**0.5, 10**-3, 1.5**2, (-2)**3;
show llcorner currentpicture, urcorner currentpicture, length currentpicture;

end
