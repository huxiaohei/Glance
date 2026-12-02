//! OKLab 色彩空间换算（Björn Ottosson 的标准公式，sRGB 8 位输入）。

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lab {
    pub l: f32,
    pub a: f32,
    pub b: f32,
}

impl Lab {
    /// 彩度 C = √(a² + b²)。
    pub fn chroma(&self) -> f32 {
        self.a.hypot(self.b)
    }

    /// 色相角，范围 [0, 360)。
    pub fn hue_deg(&self) -> f32 {
        let h = self.b.atan2(self.a).to_degrees();
        let h = if h < 0.0 { h + 360.0 } else { h };
        if h >= 360.0 { 0.0 } else { h }
    }
}

fn to_linear(c: u8) -> f32 {
    let v = f32::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

pub fn srgb_to_oklab(rgb: [u8; 3]) -> Lab {
    let (r, g, b) = (to_linear(rgb[0]), to_linear(rgb[1]), to_linear(rgb[2]));
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    Lab {
        l: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        a: 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        b: 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    }
}

pub fn oklab_to_srgb(lab: Lab) -> [u8; 3] {
    let l = lab.l + 0.396_337_78 * lab.a + 0.215_803_76 * lab.b;
    let m = lab.l - 0.105_561_346 * lab.a - 0.063_854_17 * lab.b;
    let s = lab.l - 0.089_484_18 * lab.a - 1.291_485_5 * lab.b;
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    let r = 4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s;
    let g = -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s;
    let b = -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s;
    [from_linear(r), from_linear(g), from_linear(b)]
}

/// 欧氏距离。
pub fn delta_e(a: Lab, b: Lab) -> f32 {
    let (dl, da, db) = (a.l - b.l, a.a - b.a, a.b - b.b);
    (dl * dl + da * da + db * db).sqrt()
}

/// 存储量化：L ∈ [0,1] → u8；a、b ∈ [-0.4, 0.4] → i8（以补码字节存放）。
pub fn pack_lab(lab: Lab) -> [u8; 3] {
    let q = |v: f32| ((v / 0.4 * 127.0).round().clamp(-127.0, 127.0) as i8) as u8;
    [
        (lab.l.clamp(0.0, 1.0) * 255.0).round() as u8,
        q(lab.a),
        q(lab.b),
    ]
}

pub fn unpack_lab(p: [u8; 3]) -> Lab {
    let d = |v: u8| f32::from(v as i8) / 127.0 * 0.4;
    Lab {
        l: f32::from(p[0]) / 255.0,
        a: d(p[1]),
        b: d(p[2]),
    }
}
