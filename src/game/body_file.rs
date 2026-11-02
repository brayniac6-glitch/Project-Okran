//! Character appearance files (.bod2, CHARACTER_APPEARANCE): a CHARACTER's "body" file, the
//! character editor's look for the game's named characters (data/character/bodies): its
//! "race", "sex female", "head", "hair style", "beard", the hair's "Hair Colour" /
//! "Hair Saturation" / "Hair Brightness", "Skin Tone", every Body and Face slider by name, and
//! its "idle stance" (an ANIMATION's anim name). Read once each.

use kenshi_data::GameDataContainer;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Default)]
pub struct BodyFile {
    /// The RACE record (string id).
    pub race: Option<String>,
    pub female: bool,
    /// HEAD and hair / beard ATTACHMENT records (string ids or names as stored).
    pub head: Option<String>,
    pub hair: Option<String>,
    pub beard: Option<String>,
    /// The sliders by name (Body, Face, hair colour), as the editor keeps them.
    pub values: Vec<(String, f32)>,
    pub skin_tone: [f32; 3],
    pub idle_stance: Option<String>,
}

static FILES: Mutex<Option<HashMap<String, Option<Arc<BodyFile>>>>> = Mutex::new(None);

/// The body file of CHARACTER `character`, if it names one that reads.
pub fn body_of(install: &std::path::Path, data: &GameDataContainer, character: &str) -> Option<Arc<BodyFile>> {
    let rel = data.get(character)?.files.get("body").filter(|f| !f.is_empty())?.clone();
    let mut cache = FILES.lock().ok()?;
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some(b) = cache.get(&rel) {
        return b.clone();
    }
    let path = install.join(rel.trim_start_matches(".\\").trim_start_matches("./").replace('\\', "/"));
    let b = read(&path).map(Arc::new);
    cache.insert(rel, b.clone());
    b
}

/// A .bod2 file read.
pub fn read(path: &std::path::Path) -> Option<BodyFile> {
    let f = kenshi_io::fcs::read(path).ok()?;
    let r = f.records.into_iter().next()?;
    let string = |k: &str| r.strings.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).filter(|v| !v.is_empty());
    Some(BodyFile {
        race: r.references.iter().find(|(c, _)| c == "race").and_then(|(_, v)| v.first()).map(|x| x.target.clone()),
        female: r.bools.iter().any(|(n, v)| n == "sex female" && *v),
        head: string("head"),
        hair: string("hair style"),
        beard: string("beard"),
        values: r.floats.clone(),
        skin_tone: r.vec3s.iter().find(|(n, _)| n == "Skin Tone").map_or([1.0; 3], |(_, v)| *v),
        idle_stance: string("idle stance"),
    })
}

/// Ogre's ColourValue::setHSB (OgreColourValue.cpp): hue wrapped into 0..1, saturation and
/// brightness clamped to 0..1, then the colour of that hue sextant.
pub fn set_hsb(hue: f32, saturation: f32, brightness: f32) -> [f32; 3] {
    let mut hue = hue;
    if hue > 1.0 {
        hue -= hue as i32 as f32;
    } else if hue < 0.0 {
        hue += (hue as i32) as f32 + 1.0;
    }
    let s = saturation.clamp(0.0, 1.0);
    let v = brightness.clamp(0.0, 1.0);
    if v == 0.0 {
        return [0.0; 3];
    }
    if s == 0.0 {
        return [v; 3];
    }
    let mut domain_f = hue * 6.0;
    if domain_f >= 6.0 {
        domain_f = 0.0;
    }
    let domain = domain_f as u16;
    let f1 = v * (1.0 - s);
    let f2 = v * (1.0 - s * (domain_f - domain as f32));
    let f3 = v * (1.0 - s * (1.0 - (domain_f - domain as f32)));
    match domain {
        0 => [v, f3, f1],
        1 => [f2, v, f1],
        2 => [f1, v, f3],
        3 => [f1, f2, v],
        4 => [f3, f1, v],
        _ => [v, f1, f2],
    }
}

/// Ogre's ColourValue::getHSB: (hue, saturation, brightness), each 0..1 (grey: hue and
/// saturation 0).
pub fn get_hsb(c: [f32; 3]) -> (f32, f32, f32) {
    let [r, g, b] = c;
    let lo = r.min(g.min(b));
    let hi = r.max(g.max(b));
    let delta = hi - lo;
    if (delta - 0.0).abs() <= 1e-6 {
        return (0.0, 0.0, hi);
    }
    let s = delta / hi;
    let dr = ((hi - r) / 6.0 + delta / 2.0) / delta;
    let dg = ((hi - g) / 6.0 + delta / 2.0) / delta;
    let db = ((hi - b) / 6.0 + delta / 2.0) / delta;
    let eq = |a: f32, b: f32| (a - b).abs() <= f32::EPSILON;
    let mut h = 0.0;
    if eq(r, hi) {
        h = db - dg;
    } else if eq(g, hi) {
        h = 0.333_333_3 + dr - db;
    } else if eq(b, hi) {
        h = 0.666_666_7 + dg - dr;
    }
    if h < 0.0 {
        h += 1.0;
    }
    if h > 1.0 {
        h -= 1.0;
    }
    (h, s, hi)
}

/// @fn F037428
///
/// The hair colour of an appearance's sliders: ColourValue::setHSB("Hair Colour" x 0.01,
/// "Hair Saturation" x 0.01, "Hair Brightness" x 0.01) (an unset one 0).
pub fn hair_colour(values: impl Fn(&str) -> Option<f32>) -> [f32; 3] {
    let v = |k: &str| values(k).unwrap_or(0.0) * 0.01;
    set_hsb(v("Hair Colour"), v("Hair Saturation"), v("Hair Brightness"))
}

/// @fn F021090
///
/// An RGB hair colour as the appearance keeps it (F021090 / F021091: a COLOR_DATA's "color 1"
/// through ColourValue::getHSB, each x 100): "Hair Colour", "Hair Saturation", "Hair
/// Brightness".
pub fn hair_sliders(c: [f32; 3]) -> [(&'static str, f32); 3] {
    let (h, s, b) = get_hsb(c);
    [("Hair Colour", h * 100.0), ("Hair Saturation", s * 100.0), ("Hair Brightness", b * 100.0)]
}

/// An editor limits file's ColourRange (F021088): its colours (each Colour's r, g, b / 255) and
/// its slider's range: min 0, max (colours - 1) x 10, mid its "mid" percent (0..100, default 50)
/// of the max, rounded (none given: (max - min) x 0.5 + min, rounded).
#[derive(Debug, Clone, PartialEq)]
pub struct ColourRange {
    pub name: String,
    pub colours: Vec<[f32; 3]>,
    pub min: i32,
    pub max: i32,
    pub mid: i32,
}

impl ColourRange {
    pub fn new(name: &str, colours: Vec<[f32; 3]>, mid: Option<i32>) -> Self {
        let max = ((colours.len().max(1) - 1) * 10) as i32;
        let mid = match mid {
            Some(m) => (m.clamp(0, 100) as f32 * max as f32 * 0.01).round() as i32,
            None => (max as f32 * 0.5).round() as i32,
        };
        ColourRange { name: name.to_string(), colours, min: 0, max, mid }
    }

    /// @fn F021042
    ///
    /// The colour at slider position `pos`: pos x 0.1 picks the colour (its whole part) and how
    /// far towards the next (its fraction), each channel lerped; a range of one colour is that
    /// colour.
    pub fn colour_at(&self, pos: i32) -> [f32; 3] {
        let n = self.colours.len();
        if n == 0 {
            return [1.0; 3];
        }
        if n == 1 {
            return self.colours[0];
        }
        let f = pos as f32 * 0.1;
        let i = (f.floor() as i64).clamp(0, n as i64 - 1) as usize;
        let j = if i == n - 1 { i } else { i + 1 };
        let t = f - i as f32;
        let (a, b) = (self.colours[i], self.colours[j]);
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
    }

    /// @fn F021043
    ///
    /// The slider position of colour `c`: the first pair of neighbouring colours it lies
    /// between with the same fraction t on all three channels (within 1.19e-6), (i + t) x 10;
    /// none: 0. (as Kenshi) a channel the two colours share divides by zero and never matches.
    pub fn pos_of(&self, c: [f32; 3]) -> i32 {
        let n = self.colours.len();
        if n == 1 {
            return 0;
        }
        for i in 0..n.saturating_sub(1) {
            let (a, b) = (self.colours[i], self.colours[i + 1]);
            let t = (c[0] - a[0]) / (b[0] - a[0]);
            let tg = (c[1] - a[1]) / (b[1] - a[1]);
            let tb = (c[2] - a[2]) / (b[2] - a[2]);
            if ((t as f64 - tg as f64).abs() as f32) < 1.192_092_9e-6 && ((t as f64 - tb as f64).abs() as f32) < 1.192_092_9e-6 {
                return ((i as f32 + t) * 10.0) as i32;
            }
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_range() {
        // editor_data_human.xml's Skin Tone
        let c = |r: f32, g: f32, b: f32| [r / 255.0, g / 255.0, b / 255.0];
        let r = ColourRange::new("Skin Tone", vec![c(255., 255., 255.), c(251., 219., 219.), c(201., 190., 180.), c(137., 119., 102.), c(97., 73., 61.), c(67., 64., 69.)], None);
        assert_eq!((r.min, r.max, r.mid), (0, 50, 25));
        assert_eq!(r.colour_at(0), [1.0; 3]);
        assert_eq!(r.colour_at(50), c(67., 64., 69.));
        // a colour between the 3rd and 4th, and back
        let x = r.colour_at(25);
        assert_eq!(r.pos_of(x), 25);
        // white (all channels of the first pair equal at 1 -> the first pair's t is 0)
        assert_eq!(r.pos_of([1.0; 3]), 0);
    }

    #[test]
    fn hsb_round_trip() {
        for c in [[0.24f32, 0.16, 0.1], [1.0, 0.0, 0.0], [0.2, 0.6, 0.3], [0.1, 0.2, 0.9], [0.5, 0.5, 0.5]] {
            let (h, s, b) = get_hsb(c);
            let back = set_hsb(h, s, b);
            for i in 0..3 {
                assert!((back[i] - c[i]).abs() < 1e-4, "{c:?} -> {h} {s} {b} -> {back:?}");
            }
        }
        // F037428: the sliders x 0.01
        let c = hair_colour(|k| match k {
            "Hair Colour" => Some(0.0),
            "Hair Saturation" => Some(100.0),
            "Hair Brightness" => Some(50.0),
            _ => None,
        });
        assert_eq!(c, [0.5, 0.0, 0.0]);
    }
}
