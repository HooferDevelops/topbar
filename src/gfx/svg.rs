//! Minimal SVG path-data parser feeding a D2D geometry sink.
use anyhow::Result;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows_numerics::Vector2;

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

struct Lex<'a> {
    b: &'a [u8],
    i: usize,
}

impl Lex<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && (self.b[self.i].is_ascii_whitespace() || self.b[self.i] == b',') {
            self.i += 1;
        }
    }
    fn cmd(&mut self) -> Option<u8> {
        self.ws();
        let c = *self.b.get(self.i)?;
        if c.is_ascii_alphabetic() {
            self.i += 1;
            Some(c)
        } else {
            None
        }
    }
    fn num(&mut self) -> Option<f32> {
        self.ws();
        let st = self.i;
        let (mut dot, mut exp) = (false, false);
        while let Some(&c) = self.b.get(self.i) {
            match c {
                b'0'..=b'9' => {}
                b'-' | b'+' if self.i == st || matches!(self.b[self.i - 1], b'e' | b'E') => {}
                b'.' if !dot && !exp => dot = true,
                b'e' | b'E' if !exp && self.i > st => exp = true,
                _ => break,
            }
            self.i += 1;
        }
        std::str::from_utf8(&self.b[st..self.i]).ok()?.parse().ok()
    }
    fn flag(&mut self) -> Option<bool> {
        self.ws();
        let c = *self.b.get(self.i)?;
        self.i += 1;
        Some(c == b'1')
    }
}

pub fn parse(factory: &ID2D1Factory1, d: &str, filled: bool) -> Result<ID2D1PathGeometry1> {
    unsafe {
        let geo = factory.CreatePathGeometry()?;
        let sink = geo.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        let begin = if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW };
        let mut lx = Lex { b: d.as_bytes(), i: 0 };
        let (mut p, mut start, mut ctl) = ((0f32, 0f32), (0f32, 0f32), (0f32, 0f32));
        let (mut open, mut prev, mut cmd) = (false, 0u8, 0u8);
        loop {
            if let Some(c) = lx.cmd() {
                cmd = c;
            } else if lx.i >= lx.b.len() || cmd == 0 {
                break;
            } else if cmd == b'M' {
                cmd = b'L';
            } else if cmd == b'm' {
                cmd = b'l';
            }
            let rel = cmd.is_ascii_lowercase();
            let (ox, oy) = if rel { p } else { (0.0, 0.0) };
            let up = cmd.to_ascii_uppercase();
            if up != b'M' && up != b'Z' && !open {
                sink.BeginFigure(v(p.0, p.1), begin);
                open = true;
            }
            macro_rules! n {
                () => {
                    match lx.num() {
                        Some(x) => x,
                        None => break,
                    }
                };
            }
            match up {
                b'M' => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    p = (ox + n!(), oy + n!());
                    start = p;
                    sink.BeginFigure(v(p.0, p.1), begin);
                    open = true;
                }
                b'L' => {
                    p = (ox + n!(), oy + n!());
                    sink.AddLine(v(p.0, p.1));
                }
                b'H' => {
                    p.0 = ox + n!();
                    sink.AddLine(v(p.0, p.1));
                }
                b'V' => {
                    p.1 = oy + n!();
                    sink.AddLine(v(p.0, p.1));
                }
                b'C' | b'S' => {
                    let c1 = if up == b'C' {
                        (ox + n!(), oy + n!())
                    } else if matches!(prev, b'C' | b'S') {
                        (2.0 * p.0 - ctl.0, 2.0 * p.1 - ctl.1)
                    } else {
                        p
                    };
                    let c2 = (ox + n!(), oy + n!());
                    let e = (ox + n!(), oy + n!());
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(c1.0, c1.1), point2: v(c2.0, c2.1), point3: v(e.0, e.1) });
                    ctl = c2;
                    p = e;
                }
                b'Q' | b'T' => {
                    let c1 = if up == b'Q' {
                        (ox + n!(), oy + n!())
                    } else if matches!(prev, b'Q' | b'T') {
                        (2.0 * p.0 - ctl.0, 2.0 * p.1 - ctl.1)
                    } else {
                        p
                    };
                    let e = (ox + n!(), oy + n!());
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: v(c1.0, c1.1), point2: v(e.0, e.1) });
                    ctl = c1;
                    p = e;
                }
                b'A' => {
                    let (rx, ry, rot) = (n!(), n!(), n!());
                    let (Some(large), Some(sweep)) = (lx.flag(), lx.flag()) else { break };
                    let e = (ox + n!(), oy + n!());
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: v(e.0, e.1),
                        size: D2D_SIZE_F { width: rx, height: ry },
                        rotationAngle: rot,
                        sweepDirection: if sweep { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                        arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    });
                    p = e;
                }
                b'Z' => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                    p = start;
                }
                _ => break,
            }
            prev = up;
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(geo)
    }
}
