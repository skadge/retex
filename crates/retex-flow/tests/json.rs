//! The JSON form of the Flow model against its schema.

mod schema;

use retex_flow::math::{Atom, Class, Math, Node, Variant};
use retex_flow::*;

/// A document with every kind of element of the model.
fn everything() -> Flow {
    let text = |t: &str| Inline::Text(t.to_owned(), 0);
    let para = |role: Role, content: Vec<Inline>| {
        Block::Para(Para {
            role,
            content,
            ..Para::default()
        })
    };
    let group = |kind, blocks| Block::Group(Group { kind, blocks });
    let body = |t: &str| para(Role::Body, vec![text(t)]);
    let sequence = |format| {
        let name = "Figure".to_owned();
        Inline::Field(Field::Sequence { name, format }, vec![text("1")])
    };
    let picture = |kind, alt: Option<&str>| {
        Inline::Picture(Picture {
            resource: "a.png".to_owned(),
            width: 10.0,
            height: 5.0,
            above: -1.5,
            kind,
            alt: alt.map(str::to_owned),
        })
    };
    let classes = [
        Class::Identifier,
        Class::Number,
        Class::Symbol,
        Class::Binary,
        Class::Relation,
        Class::Operator,
        Class::Opening,
        Class::Closing,
        Class::Punctuation,
    ];
    let variants = [
        Variant::Upright,
        Variant::Bold,
        Variant::Italic,
        Variant::BoldItalic,
        Variant::Script,
        Variant::BoldScript,
        Variant::Fraktur,
        Variant::BoldFraktur,
        Variant::Blackboard,
        Variant::SansSerif,
        Variant::BoldSansSerif,
        Variant::SansSerifItalic,
        Variant::SansSerifBoldItalic,
        Variant::Monospace,
    ];
    let atoms = variants.iter().zip(classes.iter().cycle());
    let atoms: Vec<Node> = atoms
        .map(|(&variant, &class)| {
            Node::Atom(Atom {
                class,
                text: "x".to_owned(),
                variant,
            })
        })
        .collect();
    let x = || Box::new(atoms[0].clone());
    let math = Math {
        display: true,
        root: Node::Row(vec![
            Node::Row(atoms.clone()),
            Node::Script {
                base: x(),
                sub: Some(x()),
                sup: None,
                limits: true,
            },
            Node::Fraction {
                num: x(),
                denom: x(),
                rule: true,
            },
            Node::Root {
                radicand: x(),
                degree: Some(x()),
            },
            Node::Accent {
                base: x(),
                mark: '^',
                below: false,
            },
            Node::Fence {
                open: "(".to_owned(),
                close: String::new(),
                content: x(),
            },
            Node::Text("if".to_owned()),
            Node::Space(-0.1667),
        ]),
    };
    let formula = Inline::Formula(Box::new(Formula {
        number: 0,
        math,
        block: true,
        size: 10.0,
        color: Some("#ff0000".to_owned()),
        shown: vec![text("x")],
    }));
    let note = Inline::Note(Note {
        number: 0,
        label: "1".to_owned(),
        automatic: true,
        endnote: false,
        name: Some("ftn0".to_owned()),
        blocks: vec![para(Role::Note, vec![text("A note")])],
    });
    let reference = |to: &str, what| {
        let to = to.to_owned();
        let field = Inline::Field(Field::Reference { to, what }, vec![text("1")]);
        Inline::Link(Target::new("#here"), vec![field])
    };
    let line = vec![
        Inline::Page("iv".to_owned()),
        Inline::Anchor("here".to_owned()),
        text("\"Quoted\" \\ and\ttabbed é"),
        Inline::Tab,
        Inline::Break,
        Inline::Link(Target::new("#here"), vec![text("a link")]),
        reference("here", Referred::Page),
        reference("here:number", Referred::Number),
        reference("ftn0", Referred::Note),
        reference("ftn0", Referred::NotePage),
        reference("here", Referred::Item),
        Inline::Field(
            Field::Number {
                name: "here:number".to_owned(),
            },
            vec![text("1")],
        ),
        Inline::Link(Target::new("https://example.org"), vec![]),
        picture(PictureKind::Image, Some("A picture")),
        picture(PictureKind::Drawing, None),
        picture(PictureKind::Formula { display: false }, Some("x")),
        picture(PictureKind::Rule, Some("")),
        formula,
        note,
        sequence(NumberFormat::Arabic),
        sequence(NumberFormat::LowerRoman),
        sequence(NumberFormat::UpperRoman),
        sequence(NumberFormat::LowerAlpha),
        sequence(NumberFormat::UpperAlpha),
    ];
    let roles = [
        Role::Title,
        Role::Subtitle,
        Role::Author,
        Role::Date,
        Role::AbstractHeading,
        Role::Abstract,
        Role::Quotation,
        Role::Equation,
        Role::Caption(Some("Figure".to_owned())),
        Role::Caption(None),
        Role::Code,
        Role::ContentsEntry(1),
    ];
    let mut blocks: Vec<Block> = roles.into_iter().map(|r| para(r, vec![])).collect();
    blocks.push(para(Role::Body, line));
    blocks.push(Block::Heading(Heading {
        level: 1,
        label: Some(HeadingLabel {
            words: "Chapter".to_owned(),
            number: "1".to_owned(),
            content: vec![text("Chapter 1"), Inline::Break],
        }),
        start: Some(PageStart {
            right: true,
            master: Some("Standard".to_owned()),
            number: Some(1),
        }),
        content: vec![text("One")],
        ..Heading::default()
    }));
    blocks.push(Block::List(List {
        style: 0,
        depth: 1,
        items: vec![Item {
            value: Some(7),
            blocks: vec![body("Seven")],
        }],
    }));
    let cell = Cell {
        rules: [Rule::None, Rule::Single(0.4), Rule::Double, Rule::None],
        background: Some("#eeeeee".to_owned()),
        align: VerticalAlign::Middle,
        blocks: vec![body("A cell")],
        ..Cell::default()
    };
    for (purpose, position) in [
        (Purpose::Data, Position::Centred),
        (Purpose::Layout, Position::Left(-3.0)),
    ] {
        blocks.push(Block::Table(Table {
            purpose,
            columns: vec![50.0, 50.0],
            position,
            header_rows: 1,
            rows: vec![Row {
                height: Some(12.0),
                cells: vec![cell.clone(), Cell::default()],
            }],
            ..Table::default()
        }));
    }
    let title = group(GroupKind::BoxTitle, vec![body("A box")]);
    let frame = Frame {
        rule_color: Some("#000000".to_owned()),
        ..Frame::default()
    };
    blocks.push(group(GroupKind::Box(frame), vec![title, body("Boxed")]));
    for kind in [
        GroupKind::Columns {
            count: 2,
            gap: 10.0,
            balanced: true,
        },
        GroupKind::Float("figure".to_owned()),
        GroupKind::Abstract,
        GroupKind::Quotation,
        GroupKind::Code,
        GroupKind::Contents(ContentsKind::Headings),
        GroupKind::Contents(ContentsKind::Figures),
        GroupKind::Contents(ContentsKind::Tables),
        GroupKind::Contents(ContentsKind::Other),
    ] {
        blocks.push(group(kind, vec![body("In a group")]));
    }
    let parts = [HeadingPart::Label, HeadingPart::Number, HeadingPart::Title];
    let head = parts.map(|part| Inline::Field(Field::Chapter { level: 1, part }, vec![]));
    let foot = vec![Inline::Field(Field::PageNumber, vec![text("1")])];
    let part = |role, line| HeadFoot {
        blocks: vec![para(role, line)],
        left: Some(vec![]),
        height: 20.0,
        gap: 8.0,
    };
    let level = |label, family: Option<&str>| ListLevel {
        label,
        before: 0.0,
        width: 20.0,
        text: family.map(|f| LabelText {
            family: f.to_owned(),
            color: "#000000".to_owned(),
            scale: 0.9,
        }),
    };
    let number = Label::Number {
        format: NumberFormat::Arabic,
        prefix: "(".to_owned(),
        suffix: ")".to_owned(),
        start: 1,
    };
    let kinds = [TabKind::Left, TabKind::Center, TabKind::Right];
    let leaders = [Leader::None, Leader::Dots, Leader::Line];
    let para_style = |align, line| ParaStyle {
        align,
        line,
        tabs: kinds
            .iter()
            .zip(leaders)
            .map(|(&kind, leader)| TabStop {
                kind,
                leader,
                position: 10.0,
            })
            .collect(),
        drop: Some(Drop {
            lines: 2,
            characters: 1,
            distance: 3.0,
        }),
        rtl: true,
        ..ParaStyle::default()
    };
    let text_style = |case| TextStyle {
        family: Some("A Font".to_owned()),
        size: Some(10.0),
        color: Some("#123abc".to_owned()),
        case: Some(case),
        rtl: true,
        border: Some(Border {
            width: 0.4,
            color: "#000000".to_owned(),
            padding: 3.0,
            background: Some("#ffffff".to_owned()),
        }),
        ..TextStyle::default()
    };
    let font = |generic, resource: Option<&str>| Font {
        family: "A Font".to_owned(),
        generic,
        resource: resource.map(str::to_owned),
        bold: false,
        italic: true,
        fixed: false,
    };
    let resource = |media_type| Resource {
        media_type,
        data: b"data".to_vec(),
    };
    Flow {
        metadata: Metadata {
            title: Some("A title".to_owned()),
            authors: vec!["Ada B.".to_owned()],
            date: Some("2026-12".to_owned()),
            language: Some("en-US".to_owned()),
            subject: Some("A subject".to_owned()),
            keywords: vec!["one".to_owned()],
            identifier: Some("doi:10.1000/1".to_owned()),
        },
        page: Page {
            width: 612.0,
            height: 792.0,
            ..Page::default()
        },
        blocks,
        masters: vec![Master {
            name: "Standard".to_owned(),
            next: Some("Standard".to_owned()),
            header: Some(part(Role::Head, head.to_vec())),
            footer: Some(part(Role::Foot, foot)),
            ..Master::default()
        }],
        text_styles: vec![text_style(Case::Upper), text_style(Case::Lower)],
        para_styles: vec![
            para_style(Align::Start, None),
            para_style(Align::Center, Some(Line::Exactly(12.0))),
            para_style(Align::End, Some(Line::AtLeast(12.0))),
            para_style(Align::Justify, None),
        ],
        list_styles: vec![ListStyle {
            levels: vec![
                level(number, None),
                level(Label::Bullet("•".to_owned()), Some("A Font")),
                level(Label::Image("a.png".to_owned(), (5.0, 5.0)), None),
            ],
        }],
        fonts: vec![
            font(Generic::Serif, Some("Fonts/a.otf")),
            font(Generic::SansSerif, None),
        ],
        notes: NoteNumbers {
            style: Some(1),
            suffix: Some(". ".to_owned()),
        },
        resources: [
            ("a.png".to_owned(), resource("image/png")),
            ("Fonts/a.otf".to_owned(), resource("font/otf")),
        ]
        .into(),
        warnings: vec!["a warning".to_owned()],
    }
}

#[test]
fn every_element_conforms_to_the_schema() {
    let flow = everything();
    assert_eq!(flow.check(), [""; 0]);
    let json = flow.json();
    assert_eq!(schema::errors(&json), [""; 0], "{json}");
    // The digest is SHA-256's, of the data.
    assert!(json.contains(
        "\"sha256\":\"3a6eb0790f39ac87c94f3856b2dd2c5d110e6811602261a9a923d3bb23adc8b7\""
    ));
}

#[test]
fn the_example_conforms_to_the_schema() {
    let example = include_str!("../schema/flow-0.3.example.json");
    assert_eq!(schema::errors(example), [""; 0]);
}

#[test]
fn the_schema_refuses_what_it_does_not_define() {
    let json = everything().json();
    for (from, to, message) in [
        ("\"flow\":\"0.3\"", "\"flow\":\"0.1\"", "is not \"0.3\""),
        (
            "\"mirrored\":false",
            "\"mirror\":false",
            "mirror is not defined",
        ),
        (
            "\"mirrored\":false",
            "\"mirrored\":null",
            "is no \"boolean\"",
        ),
        ("\"align\":\"end\"", "\"align\":\"right\"", "is not one of"),
        ("#123abc", "#123ABC", "does not match"),
        ("Fonts/a.otf", "../a.otf", "does not match"),
        (
            "\"type\":\"tab\"",
            "\"type\":\"stop\"",
            "0 of the forms fit",
        ),
    ] {
        assert!(json.contains(from), "{from}");
        let errors = schema::errors(&json.replacen(from, to, 1));
        assert!(
            errors.iter().any(|e| e.contains(message)),
            "{to}: {errors:?}"
        );
    }
}
