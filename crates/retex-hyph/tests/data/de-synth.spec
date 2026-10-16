# German-like letters (ä ö ü ß) with synthetic patterns written for this
# test suite (not taken from any pattern package). Two separate
# lang.patterns calls, upper-case umlauts mapped by hj codes.
hj abcdefghijklmnopqrstuvwxyzäöüß
hjmap ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÜ abcdefghijklmnopqrstuvwxyzäöü
patterns .ab1 .an1 .auf1 .aus1 .be1 .ver1 .vor1 .zer1 .über1 .ge1 1ba 1be 1bi 1bo 1bu 1da 1de 1di 1do 1du 1ga 1ge 1gi 1go 1gu 1ka 1ke 1ki 1ko 1ku 1la 1le 1li 1lo 1lu 1ma 1me 1mi 1mo 1mu 1na 1ne 1ni 1no 1nu 1ra 1re 1ri 1ro 1ru 1sa 1se 1si 1so 1su 1ta 1te 1ti 1to 1tu 1fä 1hä 1lä 1mä 1nä 1rä 1sä 1tä 1bö 1gö 1hö 1kö 1lö 1mö 1rö 1sö 1bü 1fü 1gü 1hü 1kü 1lü 1mü 1rü 1sü 1tü 1ße 1ßi 2ch 2ck 2sch 2st 1sche 1ste ch1t ck1t n1g n1k r1k r1t l1t s1t 2ä 2ö 2ü ä2u e2i e2u i2e
patterns 1chen .ein1 1ung 1keit 1heit 1lich 2ß. ß3t 4ße. 1ßa 1ßb ö3ß ü3ß
exceptions schi{f-}{f}{ff}ahrt zu{k-}{k}{ck}er wei-ßes ü-ber-all
test 2 2 straße straßen größe größer mädchen fußball können häuser schön schöner übergang übergänge bäckerei brötchen müller grün grüße äpfel öffnung überall ärger ökonomie universität mannschaft entschuldigung zusammenhang freundlichkeit möglichkeit gemütlichkeit schmetterling kindergarten wissenschaft gesellschaft geschwindigkeit rechtsanwalt verkehrsunfall donaudampfschifffahrt fußgängerübergang lebensversicherung häuserblock süßigkeiten weißbier maßstab schiffahrt zucker weißes
test 1 1 straße größe fußball übergänge süßigkeiten maßstab ökonomie schiffahrt zucker
test 3 3 universität gemütlichkeit verkehrsunfall fußgängerübergang
test 2 2 Straße Übergang Äpfel Öffnung Größe Überall Zucker
