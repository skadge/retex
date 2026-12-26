//! Virtual fonts (`.vf` files).
//!
//! A virtual font pairs a TFM file (the metrics TeX typesets with) with a
//! VF file that says how to draw each character: a *packet* of DVI
//! commands (*TeX: The Program* §583–§586) that set characters of other
//! fonts, rules and specials and move around. The file format is the one
//! D. E. Knuth published with VFtoVP and in "Virtual Fonts: More Fun for
//! Grand Wizards" (TUGboat 11, 1990):
//!
//! * the preamble `pre` (247), the identification byte 202, a comment
//!   (`k[1] x[k]`), the checksum `cs[4]` and the design size `ds[4]` (a
//!   fix_word in points);
//! * font definitions `fnt_def1`–`fnt_def4` (243–246): the font number
//!   `k[1..4]`, checksum `c[4]`, scaled size `s[4]` (a fix_word relative
//!   to the virtual font's size), design size `d[4]`, then the area and
//!   name lengths `a[1] l[1]` and the name `n[a+l]`;
//! * character packets: `long_char` (242) `pl[4] cc[4] tfm[4] dvi[pl]`,
//!   or the short form `pl[1] cc[1] tfm[3] dvi[pl]` with `pl < 242`;
//! * the postamble `post` (248), padded with more 248s.
//!
//! Dimensions inside packets are fix_words relative to the design size
//! and scale with the size the font is loaded at, exactly like TFM
//! dimensions ([`FixScaler`]). The first font defined is the current font
//! when a packet starts.
//!
//! [`Vf::commands`] decodes a packet into the command list LuaTeX's
//! `font.read_vf` reports (`{"font", n}`, `{"char", c}`, `{"right", x}`,
//! `{"down", y}`, `{"rule", h, w}`, `{"push"}`, `{"pop"}`,
//! `{"special", s}`), observed with LuaTeX 1.22: the `w`, `x`, `y`, `z`
//! registers are resolved into plain moves, and a font selection is
//! inserted before the first character of a packet that selects none.

use std::collections::BTreeMap;

use crate::Error;
use crate::tfm::FixScaler;

/// A font a virtual font refers to (`fnt_def`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalFont {
    /// The font number used in the packets.
    pub number: u32,
    /// The checksum of its TFM file.
    pub checksum: u32,
    /// Its size: a fix_word relative to the size of the virtual font.
    pub scale: i32,
    /// Its design size (fix_word, points).
    pub design_size: i32,
    /// The font name (without the area).
    pub name: String,
    /// The area (directory) part of the name, usually empty.
    pub area: String,
}

/// The packet of one character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    /// The width the VF file records (fix_word; TeX uses the TFM's).
    pub width: i32,
    /// The DVI commands.
    pub dvi: Vec<u8>,
}

/// A parsed VF file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vf {
    /// The preamble comment.
    pub comment: Vec<u8>,
    /// The checksum (should match the TFM file's).
    pub checksum: u32,
    /// The design size (fix_word, points).
    pub design_size: i32,
    /// The local fonts, in definition order.
    pub fonts: Vec<LocalFont>,
    /// Packets by character code.
    pub packets: BTreeMap<u32, Packet>,
}

/// One drawing command of a decoded packet, with dimensions in sp.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Selects local font `n` (an index into [`Vf::fonts`]).
    Font(usize),
    /// Sets a character of the current font and moves right by its width.
    Char(u32),
    /// Sets a rule (lower left corner at the current point) and moves
    /// right by its width.
    Rule {
        /// Height.
        height: i32,
        /// Width.
        width: i32,
    },
    /// Moves right.
    Right(i32),
    /// Moves down.
    Down(i32),
    /// Saves the position.
    Push,
    /// Restores the position saved last.
    Pop,
    /// A `\special`.
    Special(Vec<u8>),
}

/// DVI opcodes (§586).
mod op {
    pub const SET1: u8 = 128;
    pub const SET_RULE: u8 = 132;
    pub const PUT1: u8 = 133;
    pub const PUT_RULE: u8 = 137;
    pub const NOP: u8 = 138;
    pub const PUSH: u8 = 141;
    pub const POP: u8 = 142;
    pub const RIGHT1: u8 = 143;
    pub const W0: u8 = 147;
    pub const W1: u8 = 148;
    pub const X0: u8 = 152;
    pub const X1: u8 = 153;
    pub const DOWN1: u8 = 157;
    pub const Y0: u8 = 161;
    pub const Y1: u8 = 162;
    pub const Z0: u8 = 166;
    pub const Z1: u8 = 167;
    pub const FNT_NUM_0: u8 = 171;
    pub const FNT1: u8 = 235;
    pub const XXX1: u8 = 239;
    pub const LONG_CHAR: u8 = 242;
    pub const FNT_DEF1: u8 = 243;
    pub const PRE: u8 = 247;
    pub const POST: u8 = 248;
    pub const VF_ID: u8 = 202;
}

/// A cursor over bytes.
struct Bytes<'a> {
    d: &'a [u8],
    at: usize,
}

impl Bytes<'_> {
    fn u8(&mut self) -> Result<u8, Error> {
        let b = *self.d.get(self.at).ok_or_else(crate::reader::truncated)?;
        self.at += 1;
        Ok(b)
    }

    /// An unsigned big-endian number of `n` bytes (1–4).
    fn unsigned(&mut self, n: usize) -> Result<u32, Error> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 8) | u32::from(self.u8()?);
        }
        Ok(v)
    }

    /// A signed big-endian number of `n` bytes (1–4).
    fn signed(&mut self, n: usize) -> Result<i32, Error> {
        let v = self.unsigned(n)?;
        let shift = 32 - 8 * n as u32;
        Ok(((v << shift) as i32) >> shift)
    }

    fn take(&mut self, n: usize) -> Result<&[u8], Error> {
        let end = self
            .at
            .checked_add(n)
            .ok_or_else(crate::reader::truncated)?;
        let s = self
            .d
            .get(self.at..end)
            .ok_or_else(crate::reader::truncated)?;
        self.at = end;
        Ok(s)
    }
}

impl Vf {
    /// Parses a VF file.
    pub fn parse(d: &[u8]) -> Result<Vf, Error> {
        let mut r = Bytes { d, at: 0 };
        if r.u8()? != op::PRE || r.u8()? != op::VF_ID {
            return Err(Error::Malformed("vf: bad preamble"));
        }
        let k = usize::from(r.u8()?);
        let comment = r.take(k)?.to_vec();
        let checksum = r.unsigned(4)?;
        let design_size = r.signed(4)?;
        let mut fonts = Vec::new();
        let mut packets = BTreeMap::new();
        loop {
            let cmd = r.u8()?;
            match cmd {
                op::FNT_DEF1..=246 => {
                    let number = r.unsigned(usize::from(cmd - op::FNT_DEF1) + 1)?;
                    let checksum = r.unsigned(4)?;
                    let scale = r.signed(4)?;
                    let design_size = r.signed(4)?;
                    let a = usize::from(r.u8()?);
                    let l = usize::from(r.u8()?);
                    let area = String::from_utf8_lossy(r.take(a)?).into_owned();
                    let name = String::from_utf8_lossy(r.take(l)?).into_owned();
                    fonts.push(LocalFont {
                        number,
                        checksum,
                        scale,
                        design_size,
                        name,
                        area,
                    });
                }
                op::LONG_CHAR => {
                    let pl = r.unsigned(4)? as usize;
                    let cc = r.unsigned(4)?;
                    let width = r.signed(4)?;
                    let dvi = r.take(pl)?.to_vec();
                    packets.insert(cc, Packet { width, dvi });
                }
                0..op::LONG_CHAR => {
                    let pl = usize::from(cmd);
                    let cc = u32::from(r.u8()?);
                    let width = r.unsigned(3)? as i32;
                    let dvi = r.take(pl)?.to_vec();
                    packets.insert(cc, Packet { width, dvi });
                }
                op::POST => break,
                _ => return Err(Error::Malformed("vf: unexpected command")),
            }
        }
        Ok(Vf {
            comment,
            checksum,
            design_size,
            fonts,
            packets,
        })
    }

    /// The design size in sp.
    pub fn design_size_sp(&self) -> i32 {
        self.design_size >> 4
    }

    /// The size (sp) of local font `i` when the virtual font is loaded at
    /// `size`.
    pub fn font_size(&self, i: usize, size: i32) -> i32 {
        self.fonts
            .get(i)
            .map_or(0, |f| FixScaler::new(size).scale(f.scale))
    }

    /// The commands of the packet of character `c` at `size` (sp), or
    /// `None` if there is no packet. A malformed packet is cut at the
    /// first bad command.
    pub fn commands(&self, c: u32, size: i32) -> Option<Vec<Command>> {
        let p = self.packets.get(&c)?;
        let s = FixScaler::new(size);
        let mut out = Vec::new();
        let mut r = Bytes { d: &p.dvi, at: 0 };
        // w, x, y, z, saved by push.
        let mut regs = [0i32; 4];
        let mut stack: Vec<[i32; 4]> = Vec::new();
        let mut font_set = false;
        let set_char = |out: &mut Vec<Command>, font_set: &mut bool, code: u32, put: bool| {
            if !*font_set && !self.fonts.is_empty() {
                out.push(Command::Font(0));
                *font_set = true;
            }
            if put {
                out.extend([Command::Push, Command::Char(code), Command::Pop]);
            } else {
                out.push(Command::Char(code));
            }
        };
        let decode = |r: &mut Bytes,
                      out: &mut Vec<Command>,
                      regs: &mut [i32; 4],
                      stack: &mut Vec<[i32; 4]>,
                      font_set: &mut bool|
         -> Result<(), Error> {
            while r.at < r.d.len() {
                let cmd = r.u8()?;
                match cmd {
                    0..op::SET1 => set_char(out, font_set, u32::from(cmd), false),
                    op::SET1..op::SET_RULE => {
                        let c = r.unsigned(usize::from(cmd - op::SET1) + 1)?;
                        set_char(out, font_set, c, false);
                    }
                    op::PUT1..op::PUT_RULE => {
                        let c = r.unsigned(usize::from(cmd - op::PUT1) + 1)?;
                        set_char(out, font_set, c, true);
                    }
                    op::SET_RULE | op::PUT_RULE => {
                        let height = s.scale(r.signed(4)?);
                        let width = s.scale(r.signed(4)?);
                        let rule = Command::Rule { height, width };
                        if cmd == op::PUT_RULE {
                            out.extend([Command::Push, rule, Command::Pop]);
                        } else {
                            out.push(rule);
                        }
                    }
                    op::NOP => {}
                    op::PUSH => {
                        stack.push(*regs);
                        out.push(Command::Push);
                    }
                    op::POP => {
                        if let Some(saved) = stack.pop() {
                            *regs = saved;
                        }
                        out.push(Command::Pop);
                    }
                    op::RIGHT1..op::W0 => {
                        let v = s.scale(r.signed(usize::from(cmd - op::RIGHT1) + 1)?);
                        out.push(Command::Right(v));
                    }
                    op::W0 | op::X0 | op::Y0 | op::Z0 => {
                        let (i, down) = match cmd {
                            op::W0 => (0, false),
                            op::X0 => (1, false),
                            op::Y0 => (2, true),
                            _ => (3, true),
                        };
                        out.push(if down {
                            Command::Down(regs[i])
                        } else {
                            Command::Right(regs[i])
                        });
                    }
                    op::W1..=151 | op::X1..=156 | op::Y1..=165 | op::Z1..=170 => {
                        let (base, i, down) = match cmd {
                            op::W1..=151 => (op::W1, 0, false),
                            op::X1..=156 => (op::X1, 1, false),
                            op::Y1..=165 => (op::Y1, 2, true),
                            _ => (op::Z1, 3, true),
                        };
                        let v = s.scale(r.signed(usize::from(cmd - base) + 1)?);
                        regs[i] = v;
                        out.push(if down {
                            Command::Down(v)
                        } else {
                            Command::Right(v)
                        });
                    }
                    op::DOWN1..op::Y0 => {
                        let v = s.scale(r.signed(usize::from(cmd - op::DOWN1) + 1)?);
                        out.push(Command::Down(v));
                    }
                    op::FNT_NUM_0..op::FNT1 | op::FNT1..op::XXX1 => {
                        let k = if cmd < op::FNT1 {
                            u32::from(cmd - op::FNT_NUM_0)
                        } else {
                            r.unsigned(usize::from(cmd - op::FNT1) + 1)?
                        };
                        let i = self
                            .fonts
                            .iter()
                            .position(|f| f.number == k)
                            .ok_or(Error::Malformed("vf: undefined font"))?;
                        out.push(Command::Font(i));
                        *font_set = true;
                    }
                    op::XXX1..op::FNT_DEF1 => {
                        let k = r.unsigned(usize::from(cmd - op::XXX1) + 1)? as usize;
                        out.push(Command::Special(r.take(k)?.to_vec()));
                    }
                    _ => return Err(Error::Malformed("vf: bad command in packet")),
                }
            }
            Ok(())
        };
        // A bad command ends the packet; what came before is kept.
        let _ = decode(&mut r, &mut out, &mut regs, &mut stack, &mut font_set);
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(name: &str) -> Option<Vec<u8>> {
        let out = std::process::Command::new("kpsewhich")
            .arg(name)
            .output()
            .ok()?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        std::fs::read(path).ok()
    }

    #[test]
    fn rejects_garbage() {
        assert!(Vf::parse(b"").is_err());
        assert!(Vf::parse(&[247, 202, 0]).is_err());
    }

    #[test]
    fn synthetic_packet() {
        // pre, id, empty comment, checksum, design size 10pt.
        let mut d = vec![247, 202, 0, 0, 0, 0, 1, 0, 0xa0, 0, 0];
        // fnt_def1 5: checksum, scale 1.0, design 10pt, "abc".
        d.extend([243, 5, 0, 0, 0, 0, 0, 0x10, 0, 0, 0, 0xa0, 0, 0, 0, 3]);
        d.extend(b"abc");
        // Character 65: w3 0.5, set_char 66, push, w0, put1 67, pop,
        // xxx1 "s", fnt_num_5.
        let dvi = [
            150, 0x08, 0, 0, 66, 141, 147, 133, 67, 142, 239, 1, b's', 176,
        ];
        d.extend([dvi.len() as u8, 65, 0, 0x10, 0]);
        d.extend(dvi);
        d.extend([248, 248, 248]);
        let vf = Vf::parse(&d).unwrap();
        assert_eq!(vf.design_size_sp(), 655360);
        assert_eq!(vf.fonts[0].name, "abc");
        assert_eq!(vf.font_size(0, 1000000), 1000000);
        let c = vf.commands(65, 1000000).unwrap();
        use Command::*;
        assert_eq!(
            c,
            vec![
                Right(500000),
                Font(0),
                Char(66),
                Push,
                Right(500000),
                Push,
                Char(67),
                Pop,
                Pop,
                Special(b"s".to_vec()),
                Font(0),
            ]
        );
    }

    /// Values reported by LuaTeX 1.22's `font.read_vf`.
    #[test]
    fn matches_luatex() {
        let Some(data) = find("ptmr8t.vf") else {
            return;
        };
        let vf = Vf::parse(&data).unwrap();
        assert_eq!(vf.checksum as i32, 1069644937);
        assert_eq!(vf.design_size_sp(), 655360);
        assert_eq!(vf.fonts.len(), 1);
        assert_eq!(vf.fonts[0].name, "ptmr8r");
        use Command::*;
        assert_eq!(
            vf.commands(27, 1000000).unwrap(),
            vec![Font(0), Char(102), Right(-25000), Char(102)]
        );
        assert_eq!(
            vf.commands(27, 655360).unwrap(),
            vec![Font(0), Char(102), Right(-16384), Char(102)]
        );
        assert_eq!(vf.packets[&27].width, 672128);
        let c24 = vf.commands(24, 1000000).unwrap();
        assert_eq!(
            c24[0],
            Rule {
                height: 500000,
                width: 500000
            }
        );
        let Some(data) = find("zptmcm7v.vf") else {
            return;
        };
        let vf = Vf::parse(&data).unwrap();
        let sizes: Vec<i32> = (0..4).map(|i| vf.font_size(i, 655360)).collect();
        assert_eq!(sizes, [655360, 589823, 655360, 943711]);
        let sizes: Vec<i32> = (0..4).map(|i| vf.font_size(i, 1000000)).collect();
        assert_eq!(sizes, [1000000, 899999, 1000000, 1439990]);
    }
}
