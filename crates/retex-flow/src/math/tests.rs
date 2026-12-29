use super::encodings::{TABLES, styled, unicode};
use super::transcript::Glyph;
use super::*;

/// The MathML of a transcription, without the element `math`.
fn ml(s: &str) -> String {
    let m = Math::read(s).unwrap_or_else(|| panic!("{s}"));
    let x = m.mathml(false);
    let start = x.find('>').unwrap() + 1;
    x[start..].trim_end_matches("</math>").to_owned()
}

#[test]
fn fractions_scripts_and_signs() {
    assert_eq!(
        ml(
            "Tn0{ccmmi10:120}{}{ccmr10:50}n4{ccmsy10:0}{}{}n0{f1{n0{ccmmi10:97}{}{}}{n0{ccmr10:50}{}{}}{}{}}{}{}"
        ),
        "<msup><mi>x</mi><mn>2</mn></msup><mo>−</mo><mfrac><mi>a</mi><mn>2</mn></mfrac>"
    );
    assert_eq!(
        ml("Tn5{ccmr10:61}{}{}n4{ccmsy10:0}{}{}n0{ccmr10:49}{}{}"),
        "<mo>=</mo><mo form=\"prefix\">−</mo><mn>1</mn>"
    );
}

#[test]
fn numbers_and_names_are_joined() {
    assert_eq!(
        ml("Tn0{ccmr10:49}{}{}n0{ccmmi10:58}{}{}n0{ccmr10:50}{}{ccmr10:51}"),
        "<msup><mn>1.2</mn><mn>3</mn></msup>"
    );
    let sin = "n3{n0{ccmr10:115}{}{}n0{ccmr10:105}{}{}n0{ccmr10:110}{}{}}{}{}";
    assert_eq!(
        ml(&format!("T{sin}n0{{ccmmi10:120}}{{}}{{}}")),
        "<mi>sin</mi><mo>\u{2061}</mo><mspace width=\"0.167em\"/><mi>x</mi>"
    );
}

#[test]
fn composed_symbols() {
    assert_eq!(ml("Tn5{ccmsy10:54}{}{}n5{ccmr10:61}{}{}"), "<mo>≠</mo>");
    assert_eq!(ml("Tn5{ccmsy10:55}{}{}n5{ccmsy10:33}{}{}"), "<mo>↦</mo>");
    assert_eq!(
        ml("Tn5{ccmsy10:0}{}{}s-167n5{ccmsy10:33}{}{}"),
        "<mo>⟶</mo>"
    );
    // A piece without the other.
    assert_eq!(Math::read("Tn5{ccmsy10:55}{}{}"), None);
}

/// As the support code writes `\bigl(`, `\longrightarrow` and `\binom`.
#[test]
fn symbols_in_groups_and_boxes() {
    let big = |c: u8| format!("b{{mT{{n9{{d1{{ccmr10:{c}}}n12{{}}{{}}{{}}d3{{}}}}{{}}{{}}}}}}");
    assert_eq!(
        ml(&format!(
            "Tn6{{{}}}{{}}{{}}n0{{ccmmi10:97}}{{}}{{}}",
            big(40)
        )),
        "<mo form=\"prefix\" stretchy=\"false\">(</mo><mi>a</mi>"
    );
    assert_eq!(
        ml(
            "Tn5{n0{}{}{}n0{b{mT{n0{n4{ccmsy10:0}{}{}}{}{}}}}{}{}}{}{}n5{s-167}{}{}n5{ccmsy10:33}{}{}"
        ),
        "<mo>⟶</mo>"
    );
    let binom = format!(
        "Tn0{{n0{{{}}}{{}}{{}}s-120n0{{f0{{ccmmi7:110}}{{ccmmi7:107}}{{}}{{}}}}{{}}{{}}s-120n0{{{}}}{{}}{{}}}}{{}}{{}}",
        big(40),
        big(41)
    );
    let m = Math::read(&binom).unwrap();
    assert!(
        matches!(&m.root, Node::Fence { open, close, .. } if open == "(" && close == ")"),
        "{m:?}"
    );
}

/// amsmath's `\xrightarrow`, `\underset` and accents on accents.
#[test]
fn constructions_of_amsmath() {
    assert_eq!(
        ml(
            "Tn5{n2{n5{n0{}{}{}n0{b{mD{n0{n4{ccmsy10:0}{}{}}{}{}}}}{}{}}{}{}s-389s0s-389n5{ccmsy10:33}{}{}}{}{ccmmi7:97}}{}{}"
        ),
        "<mover><mo movablelimits=\"false\">⟶</mo><mi>a</mi></mover>"
    );
    assert_eq!(
        ml("Tn0{n2{s0n0{ccmmi10:99}{}{}}{ccmmi7:98}{}}{}{}"),
        "<munder><mi>c</mi><mi>b</mi></munder>"
    );
    assert_eq!(
        Math::read("Ta{s56}{}{}{ccmmi10:126}{}{}n0{ccmmi10:120}{}{}"),
        None
    );
}

/// As the support code writes `pmatrix`, `cases` and `aligned`.
#[test]
fn matrices_and_alignments() {
    let cell = |side: &str, s: &str| format!("k{side}{{_mT{{{s}}}_}}");
    let x = "n0{ccmmi10:120}{}{}";
    let end = "n0{}{}{}";
    let matrix = format!(
        "Tn9{{d1{{ccmr10:40}}s-500n12{{t{{o{{{}{}}}o{{{}}}o{{}}}}}}{{}}{{}}s-500d3{{ccmr10:41}}}}{{}}{{}}",
        cell("c", x),
        cell("r", &format!("{x}{end}")),
        cell("c", x),
    );
    assert_eq!(
        ml(&matrix),
        "<mrow><mo form=\"prefix\" stretchy=\"true\" fence=\"true\">(</mo><mrow><mtable>\
         <mtr><mtd><mi>x</mi></mtd><mtd style=\"text-align:right\"><mi>x</mi></mtd></mtr>\
         <mtr><mtd><mi>x</mi></mtd><mtd style=\"text-align:right\"></mtd></mtr></mtable></mrow>\
         <mo form=\"postfix\" stretchy=\"true\" fence=\"true\">)</mo></mrow>"
    );
    // The columns of aligned equations touch.
    let aligned = format!(
        "Dn12{{t{{o{{kr{{mD{{{x}}}}}kl{{mD{{n0{{{end}n5{{ccmr10:61}}{{}}{{}}{x}}}{{}}{{}}}}}}kr{{mD{{n0{{s-1000}}{{}}{{}}}}}}}}}}}}{{}}{{}}"
    );
    assert_eq!(
        ml(&aligned),
        "<mtable displaystyle=\"true\"><mtr>\
         <mtd style=\"text-align:right;padding-right:0\"><mi>x</mi></mtd>\
         <mtd style=\"text-align:left;padding-left:0\"><mo>=</mo><mi>x</mi></mtd></mtr></mtable>"
    );
    // Symbols on each other.
    let over = |a: &str, b: &str| {
        format!(
            "Tn5{{b{{y{{o{{kl{{mT{{n0{{{a}}}{{}}{{}}}}}}}}o{{kl{{mT{{n5{{{b}}}{{}}{{}}}}}}}}}}}}}}{{}}{{}}"
        )
    };
    assert_eq!(ml(&over("ccmmi10:61", "ccmsy10:50")), "<mo>∉</mo>");
    assert_eq!(ml(&over("ccmsy10:24", "ccmr10:61")), "<mo>≅</mo>");
    assert_eq!(Math::read(&over("ccmmi10:97", "ccmmi10:98")), None);
    // Cells without rows, rows without cells, nothing in them.
    for s in [
        "Tkc{}",
        "To{kc{}}",
        "Tt{kc{}}",
        "Tt{o{b{}}}",
        "Tt{o{kx{}}}",
        "Tt{o{kc{}}}",
        "Tt{}",
    ] {
        assert_eq!(Math::read(s), None, "{s}");
    }
}

#[test]
fn dots_in_pieces() {
    let three = |c: &str| format!("Tn9{{{}}}{{}}{{}}", format!("n8{{{c}}}{{}}{{}}").repeat(3));
    let dots = |c| format!("<mo lspace=\"0\" rspace=\"0\" stretchy=\"false\">{c}</mo>");
    assert_eq!(ml(&three("ccmmi10:58")), dots('…'));
    assert_eq!(ml(&three("ccmsy10:1")), dots('⋯'));
    assert_eq!(
        ml("Tn9{s56n0{b{u46}h700}{}{}s111n0{b{u46}h400}{}{}s111n0{b{u46}h100}{}{}s56}{}{}"),
        dots('⋱')
    );
}

#[test]
fn roots_and_text() {
    assert_eq!(
        ml(
            "Ts278n0{b{mT{n0{ccmr10:51}{}{}}}}{}{}s-556n0{b{mT{r0{ccmmi10:98}{}{}{ccmsy10:112}{}}}}{}{}"
        ),
        "<mroot><mi>b</mi><mn>3</mn></mroot>"
    );
    assert_eq!(
        ml("Tn0{ccmmi10:120}{}{}n0{b{_ccmr10:105ccmr10:102_}}{}{}"),
        "<mi>x</mi><mtext>\u{a0}if\u{a0}</mtext>"
    );
}

#[test]
fn what_is_not_a_formula_or_not_known() {
    // `m$^2$`, `\textsuperscript`: a script without a base.
    assert_eq!(Math::read("Tn0{}{}{ccmr10:50}"), None);
    assert_eq!(Math::read("Tn0{b{ccmr10:97}}{}{}"), None);
    // An unknown font, an unknown element, a character no table has.
    assert_eq!(Math::read("Tn0{cwasy10:97}{}{}"), None);
    assert_eq!(Math::read("Tn0{ccmmi10:97}{}{}?"), None);
    assert_eq!(Math::read("Tn0{ccmmi10:300}{}{}"), None);
}

#[test]
fn damaged_transcriptions() {
    for s in [
        "",
        "T",
        "X",
        "Tn",
        "Tn0{",
        "Tn0{}",
        "Tn999{}{}{}",
        "Tc:",
        "Té",
        "Tn0{é}{}{}",
        "T}",
    ] {
        assert_eq!(Math::read(s), None, "{s}");
    }
    assert_eq!(Math::read(&format!("T{}", "b{".repeat(100_000))), None);
}

#[test]
fn tables_are_complete() {
    for (name, t) in TABLES {
        assert_eq!(t.chars().count(), 128, "{name}");
    }
}

#[test]
fn styled_letters_and_back() {
    use Variant::*;
    for (c, v, s) in [
        ('R', Blackboard, 'ℝ'),
        ('h', Italic, 'ℎ'),
        ('L', Script, 'ℒ'),
        ('g', Fraktur, '𝔤'),
        ('x', BoldItalic, '𝒙'),
        ('α', Italic, '𝛼'),
        ('1', Blackboard, '𝟙'),
        ('A', Monospace, '𝙰'),
        ('z', Monospace, '𝚣'),
    ] {
        assert_eq!(styled(c, v), s);
        assert_eq!(unstyled(s), (c, v));
    }
    let tfm = |n: &str, c| unicode(&Glyph::Tfm(n.into(), c));
    assert_eq!(tfm("msbm7", 82), Some(('R', Blackboard)));
    assert_eq!(tfm("cmsy10", 76), Some(('L', Script)));
    // Characters beyond the classic layouts, and other than there.
    assert_eq!(tfm("ntxsy", 207), Some(('+', Upright)));
    assert_eq!(tfm("ntxmi7", 97), Some(('a', Italic)));
    assert_eq!(tfm("ntxmia", 97), Some(('a', Fraktur)));
    assert_eq!(tfm("ntxsym", 170), Some(('∵', Upright)));
    assert_eq!(tfm("ntxsym", 118), Some(('⪷', Upright)));
    assert_eq!(tfm("futr8t", 9), Some(('\u{304}', Upright)));
    assert_eq!(tfm("futr8t", 200), None);
    // The letters of a bold text font, but not those of a math font.
    let open = |c, v| unicode(&Glyph::Unicode(c, v));
    assert_eq!(open('v' as u32, Bold), Some(('v', Bold)));
    assert_eq!(open('𝒙' as u32, Bold), Some(('x', BoldItalic)));
    assert_eq!(open('+' as u32, Bold), Some(('+', Upright)));
}

#[test]
fn letters_of_a_formula() {
    let m = Math::read("Tn0{u119909}{}{}n0{b{ccmr10:12_}}{}{}n0{ccmr10:50}{}{}").unwrap();
    let mut drawn: Vec<char> = letters("𝟐𝒙\u{fb01}").collect();
    drawn.sort_unstable();
    assert_eq!(m.letters(), drawn);
    assert!(is_symbol("CMSY10", 54) && !is_symbol("CMSY10", 76));
    assert!(is_symbol("LMMathSymbols10-Regular", 54));
    assert!(!is_symbol("CMR10", 12) && !is_symbol("Other", 54));
    assert!(is_symbol("txsys", 104) && !is_symbol("txsys", 76));
    assert!(is_symbol("MathDesign-CH-Regular-Symbol-10", 104) && is_symbol("StandardSymL", 106));
}

fn at(class: Class, text: &str) -> Node {
    let variant = match class {
        Class::Identifier => Variant::Italic,
        _ => Variant::Upright,
    };
    Node::Atom(Atom {
        class,
        text: text.into(),
        variant,
    })
}

fn x() -> Node {
    at(Class::Identifier, "x")
}

fn script(base: Node, sub: Option<Node>, sup: Option<Node>, limits: bool) -> Node {
    Node::Script {
        base: Box::new(base),
        sub: sub.map(Box::new),
        sup: sup.map(Box::new),
        limits,
    }
}

fn half() -> Node {
    Node::Fraction {
        num: Box::new(at(Class::Number, "1")),
        denom: Box::new(at(Class::Number, "2")),
        rule: true,
    }
}

fn math(l: Vec<Node>) -> Math {
    Math {
        display: true,
        root: Node::Row(l),
    }
}

/// The Office Math of a row, without the styles of its text.
fn office(l: Vec<Node>) -> String {
    math(l)
        .omml("")
        .replace("<m:rPr><m:sty m:val=\"p\"/></m:rPr>", "")
        .replace(" xml:space=\"preserve\"", "")
}

fn star(l: Vec<Node>) -> String {
    math(l).starmath()
}

/// An operator has its operand, up to a relation; one without is a symbol.
#[test]
fn operators_and_their_operands() {
    let sum = || script(at(Class::Operator, "∑"), Some(x()), None, true);
    let equal = || at(Class::Relation, "=");
    let o = office(vec![sum(), x(), equal(), x()]);
    assert_eq!(
        o,
        "<m:nary><m:naryPr><m:chr m:val=\"∑\"/><m:limLoc m:val=\"undOvr\"/><m:supHide m:val=\"1\"/></m:naryPr><m:sub><m:r><m:t>x</m:t></m:r></m:sub><m:sup/><m:e><m:r><m:t>x</m:t></m:r></m:e></m:nary><m:r><m:t>=x</m:t></m:r>"
    );
    let alone = office(vec![sum(), equal(), x()]);
    assert!(!alone.contains("<m:nary>"), "{alone}");
    assert!(alone.contains("<m:limLow>"), "{alone}");
    // The operand ends at a wide space.
    let apart = office(vec![sum(), x(), Node::Space(1.0), half()]);
    assert!(apart.find("</m:nary>") < apart.find("<m:f>"), "{apart}");
    assert_eq!(star(vec![sum(), x(), equal(), x()]), "sum from {x} x = x");
    assert_eq!(star(vec![sum()]), "sum from {x} {}");
}

/// A function's argument ends with its parentheses.
#[test]
fn functions_and_their_arguments() {
    let l = vec![
        at(Class::Operator, "sin"),
        at(Class::Opening, "("),
        x(),
        at(Class::Closing, ")"),
        x(),
    ];
    let o = office(l.clone());
    assert!(
        o.ends_with("</m:d></m:e></m:func><m:r><m:t>x</m:t></m:r>"),
        "{o}"
    );
    assert_eq!(star(l), "\"sin\" ( x ) x");
}

/// Scripts belong to the whole of what is in parentheses, and
/// delimiters need no counterpart.
#[test]
fn delimiters() {
    let (open, close) = (at(Class::Opening, "("), at(Class::Closing, ")"));
    let squared = script(close.clone(), None, Some(at(Class::Number, "2")), false);
    let l = vec![open.clone(), half(), squared];
    assert!(office(l.clone()).starts_with("<m:sSup><m:e><m:d>"));
    assert_eq!(star(l), "{left ( {{{1} over {2}}} right )}^{2}");
    let o = office(vec![close, x(), open]);
    assert!(!o.contains("<m:d>"), "{o}");
    let l = vec![at(Class::Opening, "["), x(), at(Class::Closing, ")")];
    assert_eq!(star(l), "\\[ x \\)");
}

/// No argument is empty, and no operation is without its operands.
#[test]
fn missing_parts() {
    let o = office(vec![script(Node::Row(Vec::new()), None, Some(x()), false)]);
    assert!(
        o.contains("<m:e><m:r><m:t>\u{200b}</m:t></m:r></m:e>"),
        "{o}"
    );
    let relation = |t| at(Class::Relation, t);
    assert_eq!(star(vec![relation("="), x()]), "{} = x");
    assert_eq!(star(vec![x(), relation("≤")]), "x <= {}");
    assert_eq!(star(vec![at(Class::Binary, "−"), x()]), "- x");
}

/// Text cannot end the string or the element it is in.
#[test]
fn text_is_escaped() {
    let l = vec![Node::Text("a\"<&".into())];
    assert!(office(l.clone()).contains("a\"&lt;&amp;"));
    assert_eq!(star(l.clone()), "\"a\u{201d}<&\"");
    let object = math(l).formula_object();
    assert!(
        object.contains(">\"a\u{201d}&lt;&amp;\"</annotation>"),
        "{object}"
    );
}

/// Aligned equations are an array of equations, a matrix is a matrix.
#[test]
fn tables() {
    let table = |display| Node::Table {
        columns: vec![Side::Right, Side::Left],
        rows: vec![vec![x(), x()]],
        display,
    };
    assert_eq!(
        office(vec![table(true)]),
        "<m:eqArr><m:e><m:r><m:t>x&amp;x</m:t></m:r></m:e></m:eqArr>"
    );
    assert!(office(vec![table(false)]).contains("<m:mcJc m:val=\"left\"/>"));
    assert_eq!(star(vec![table(false)]), "matrix{alignr {x} # alignl {x}}");
}
