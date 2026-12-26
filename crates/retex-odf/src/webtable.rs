//! The tables of the web formats.

use std::fmt::Write as _;

use retex_flow::{Position, Purpose, Rule, Table};

use crate::markup::{Layout, Markup, Syntax, class_attr, one_paragraph};

impl Markup<'_> {
    /// A table, its columns as wide as their cells (in the browser's
    /// fonts).
    pub fn table(&mut self, table: &Table) -> String {
        let rows = &table.rows;
        let place = match table.position {
            // At the column's right edge.
            Position::Left(m)
                if m > 2.0 * self.base
                    && m + table.columns.iter().sum::<f64>() > self.flow.page.text_width - 2.0 =>
            {
                "margin-left:auto;margin-right:0".to_owned()
            }
            Position::Left(m) => format!("margin-left:{}", self.place(m)),
            Position::Centred => "margin-left:auto;margin-right:auto".to_owned(),
        };
        let role = match self.syntax {
            Syntax::Epub if table.purpose == Purpose::Layout => " role=\"presentation\"",
            _ => "",
        };
        let simple = self.layout == Layout::Simple;
        let place = match simple {
            true => String::new(),
            false => format!(" style=\"{place}\""),
        };
        let mut out = format!("<table{role}{place}>\n");
        let header_rows = table.header_rows.min(rows.len());
        for (k, row) in rows.iter().enumerate() {
            // A longtable's head: repeated on each page when printed.
            if k == 0 && header_rows > 0 {
                out.push_str("<thead>\n");
            }
            if k == header_rows && header_rows > 0 {
                out.push_str("<tbody>\n");
            }
            // A row's height in a table is its least height.
            // The rules that go through all the row.
            let sides = ["top", "bottom", "left", "right"];
            let through = |side: usize| {
                simple && side < 2 && row.cells.iter().all(|c| c.rules[side] != Rule::None)
            };
            let rules = |of: &dyn Fn(usize) -> bool| -> String {
                let sides = sides.iter().enumerate().filter(|(k, _)| of(*k));
                let classes: Vec<String> = sides.map(|(_, s)| format!("rule-{s}")).collect();
                classes.join(" ")
            };
            match row.height {
                _ if simple => {
                    let _ = write!(out, "<tr{}>", class_attr(&rules(&through)));
                }
                Some(h) => {
                    let _ = write!(out, "<tr style=\"height:{}\">", self.rem(h));
                }
                None => out.push_str("<tr>"),
            }
            for c in &row.cells {
                let mut span = if c.columns > 1 {
                    format!(" colspan=\"{}\"", c.columns)
                } else {
                    String::new()
                };
                if c.rows > 1 {
                    let _ = write!(span, " rowspan=\"{}\"", c.rows);
                }
                if simple {
                    let outer = std::mem::replace(&mut self.cell, false);
                    let body = self.inner_blocks(&c.blocks);
                    self.cell = outer;
                    let mut class = rules(&|k| c.rules[k] != Rule::None && !through(k));
                    // (A cell of one paragraph is the paragraph.)
                    let mut body = body.trim_end();
                    if let Some((of, text)) = one_paragraph(body) {
                        class = format!("{class} {of}");
                        body = text;
                    }
                    let class = class_attr(class.trim());
                    let _ = write!(out, "<td{span}{class}>{body}</td>");
                    continue;
                }
                let mut style = String::new();
                for (rule, side) in c.rules.iter().zip(sides) {
                    if *rule != Rule::None {
                        let _ = write!(style, "border-{side}:1px solid;");
                    }
                }
                if c.padding != (0.0, 0.0) {
                    let _ = write!(
                        style,
                        "padding-left:{};padding-right:{};",
                        self.rem(c.padding.0),
                        self.rem(c.padding.1)
                    );
                }
                if let Some(bg) = &c.background {
                    let _ = write!(style, "background-color:{bg};");
                }
                let style = if style.is_empty() {
                    String::new()
                } else {
                    format!(" style=\"{style}\"")
                };
                let outer = std::mem::replace(&mut self.cell, c.padding == (0.0, 0.0));
                let body = self.inner_blocks(&c.blocks);
                self.cell = outer;
                let _ = write!(out, "<td{span}{style}>{}</td>", body.trim_end());
            }
            out.push_str("</tr>\n");
            if k + 1 == header_rows {
                out.push_str("</thead>\n");
            }
        }
        if header_rows > 0 && header_rows < rows.len() {
            out.push_str("</tbody>\n");
        }
        out.push_str("</table>\n");
        out
    }
}
