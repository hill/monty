//! Colours, and pictures made of them.

use crate::machine::{index, Machine};
use crate::methods::whole;
use crate::native::Host;
use crate::text::number;
use crate::value::Object;
use crate::{Error, Result, Value};
use std::any::Any;
use std::rc::Rc;

/// Rec. 709 luma coefficients. They weight the encoded channels, which is
/// what a program comparing rendered output means by how light a pixel is.
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

/// Red, green, blue and alpha.
#[derive(Clone, Copy, PartialEq)]
struct Colour([u8; 4]);

impl Colour {
    fn hex(&self) -> String {
        let [r, g, b, a] = self.0;
        let alpha = if a == 255 { String::new() } else { format!("{a:02x}") };
        format!("#{r:02x}{g:02x}{b:02x}{alpha}")
    }

    /// The largest difference in any one channel. The question is whether an
    /// encoder wrote what a renderer meant, and not how a colour looks.
    fn distance(&self, other: &Colour) -> u8 {
        self.0.iter().zip(&other.0).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
    }
}

impl Object for Colour {
    fn type_name(&self) -> &str {
        "Colour"
    }

    fn present(&self) -> String {
        self.hex()
    }

    fn attr(&self, name: &str) -> Option<Value> {
        let [r, g, b, a] = self.0.map(f64::from);
        Some(match name {
            "r" => Value::Num(r),
            "g" => Value::Num(g),
            "b" => Value::Num(b),
            "a" => Value::Num(a),
            "luma" => Value::Num(LUMA[0] * r + LUMA[1] * g + LUMA[2] * b),
            "hex" => Value::str(self.hex()),
            _ => return None,
        })
    }

    fn method(&self, _: &mut dyn Host, name: &str, args: &[Value]) -> Result<Value> {
        match (name, args) {
            ("near", [other, within]) => {
                Ok(Value::Bool(f64::from(self.distance(other.downcast()?)) <= within.as_num()?))
            }
            _ => err(format!("{} has no method '{name}'", self.hex())),
        }
    }

    fn equals(&self, other: &dyn Object) -> bool {
        other.as_any().downcast_ref::<Colour>() == Some(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub fn rgb(m: &mut Machine, a: &[Value]) -> Result<Value> {
    let mut out = [255; 4];
    for ((slot, v), what) in out.iter_mut().zip(a).zip(["red", "green", "blue", "alpha"]) {
        *slot = match v {
            Value::Unset => 255,
            Value::Num(n) if n.fract() == 0.0 && (0.0..=255.0).contains(n) => *n as u8,
            Value::Num(n) if n.fract() == 0.0 => {
                return err(format!("rgb's {what} is {}, outside 0 to 255", number(*n)));
            }
            v => {
                let shown = m.pretty(v);
                return err(format!("rgb's {what} wants a whole number, got {shown}"));
            }
        };
    }
    Ok(Value::object(Colour(out)))
}

/// CSS hex notation: `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
pub fn colour(m: &mut Machine, a: &[Value]) -> Result<Value> {
    let text = a[0].as_str().unwrap_or_default();
    let digits: Option<Vec<u8>> =
        text.strip_prefix('#').unwrap_or(text).chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect();
    let parts: Vec<u8> = match digits {
        Some(d) if matches!(d.len(), 3 | 4) => d.iter().map(|d| d * 17).collect(),
        Some(d) if matches!(d.len(), 6 | 8) => d.chunks(2).map(|p| p[0] * 16 + p[1]).collect(),
        _ => {
            let shown = m.pretty(&a[0]);
            return err(format!("colour wants hex like \"#1e1e2e\", got {shown}"));
        }
    };
    let mut out = [255; 4];
    out[..parts.len()].copy_from_slice(&parts);
    Ok(Value::object(Colour(out)))
}

struct Image {
    pixels: Rc<Vec<Colour>>,
    width: usize,
    height: usize,
}

impl Object for Image {
    fn type_name(&self) -> &str {
        "Image"
    }

    fn present(&self) -> String {
        format!("<image {}x{}>", self.width, self.height)
    }

    fn attr(&self, name: &str) -> Option<Value> {
        match name {
            "width" => Some(Value::Num(self.width as f64)),
            "height" => Some(Value::Num(self.height as f64)),
            _ => None,
        }
    }

    fn method(&self, _: &mut dyn Host, name: &str, args: &[Value]) -> Result<Value> {
        match (name, args) {
            ("pixels", []) => Ok(Value::list(self.pixels.iter().map(|c| Value::object(*c)).collect())),
            _ => err(format!("an image's {name} is not available in this build of monty")),
        }
    }

    fn equals(&self, other: &dyn Object) -> bool {
        let other = other.as_any().downcast_ref::<Image>();
        other.is_some_and(|o| o.width == self.width && o.pixels == self.pixels)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Every pixel from a function of its position.
pub fn paint(m: &mut Machine, a: &[Value]) -> Result<Value> {
    let width = whole(m, &a[0], "paint wants a whole width")?;
    let height = whole(m, &a[1], "paint wants a whole height")?;
    if width < 1 || height < 1 {
        return err("paint wants a width and a height of at least 1");
    }
    let mut pixels = vec![];
    for y in 0..height {
        for x in 0..width {
            let v = m.call_value(&a[2], &[Value::Num(x as f64), Value::Num(y as f64)])?;
            let Ok(c) = v.downcast::<Colour>() else {
                let shown = m.pretty(&v);
                return err(format!("paint's function returned {shown} at {x},{y}, not a Colour"));
            };
            pixels.push(*c);
        }
    }
    Ok(Value::object(Image { pixels: Rc::new(pixels), width, height }))
}

impl Machine {
    /// `image[x, y]`, where either side may be a slice. `axes` holds the two
    /// ends of x and then of y, and `spans` has a bit for each side that is a
    /// slice.
    pub(crate) fn pick(&mut self, v: &Value, axes: &[Value], spans: u8) -> Result<Value> {
        let Ok(image) = v.downcast::<Image>() else {
            let shown = self.pretty(v);
            return err(format!("cannot index {shown}"));
        };
        let (x0, x1) = self.span(&axes[0], &axes[1], spans & 1 != 0, image.width)?;
        let (y0, y1) = self.span(&axes[2], &axes[3], spans & 2 != 0, image.height)?;
        if spans == 0 {
            return Ok(Value::object(image.pixels[y0 * image.width + x0]));
        }
        let row = |y: usize| &image.pixels[y * image.width + x0..y * image.width + x1];
        let pixels = (y0..y1).flat_map(row).copied().collect();
        Ok(Value::object(Image { pixels: Rc::new(pixels), width: x1 - x0, height: y1 - y0 }))
    }

    fn span(&mut self, a: &Value, b: &Value, slice: bool, extent: usize) -> Result<(usize, usize)> {
        if slice {
            return self.cut(a, b, extent);
        }
        let at = index(extent, a)?;
        Ok((at, at + 1))
    }
}
