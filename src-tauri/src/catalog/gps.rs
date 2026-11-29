//! 拍摄位置：从 EXIF 读 GPS，并格式化成界面文字、复制文字与地图地址。

use exif::{Exif, In, Tag, Value};

/// 十进制度；`alt` 是海拔（米，海平面以下为负）。
#[derive(Debug, Clone, PartialEq)]
pub struct Gps {
    pub lat: f64,
    pub lon: f64,
    pub alt: Option<f64>,
}

/// 读拍摄位置。经纬度任一项缺失、非法、越界，或两者恰好都为 0（相机常用来表示“没有定位”），返回 `None`。
/// 海拔读不出只让 `alt` 为 `None`，不影响坐标。
pub fn read(exif: &Exif) -> Option<Gps> {
    let lat = signed_degrees(exif, Tag::GPSLatitude, Tag::GPSLatitudeRef, b'N', b'S')?;
    let lon = signed_degrees(exif, Tag::GPSLongitude, Tag::GPSLongitudeRef, b'E', b'W')?;
    if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
        return None;
    }
    if lat == 0.0 && lon == 0.0 {
        return None;
    }
    Some(Gps {
        lat,
        lon,
        alt: altitude(exif),
    })
}

fn field(exif: &Exif, tag: Tag) -> Option<&Value> {
    exif.get_field(tag, In::PRIMARY).map(|f| &f.value)
}

/// 度、分、秒三个有理数（分母都不为 0），换成十进制度。
fn degrees(exif: &Exif, tag: Tag) -> Option<f64> {
    let Value::Rational(v) = field(exif, tag)? else {
        return None;
    };
    if v.len() != 3 || v.iter().any(|r| r.denom == 0) {
        return None;
    }
    let f = |i: usize| f64::from(v[i].num) / f64::from(v[i].denom);
    Some(f(0) + f(1) / 60.0 + f(2) / 3600.0)
}

/// 参考方向取首字符，只认 `pos` 与 `neg` 两个大写字母。
fn signed_degrees(exif: &Exif, tag: Tag, ref_tag: Tag, pos: u8, neg: u8) -> Option<f64> {
    let d = degrees(exif, tag)?;
    let Value::Ascii(parts) = field(exif, ref_tag)? else {
        return None;
    };
    match *parts.first()?.first()? {
        c if c == pos => Some(d),
        c if c == neg => Some(-d),
        _ => None,
    }
}

fn altitude(exif: &Exif) -> Option<f64> {
    let Value::Rational(v) = field(exif, Tag::GPSAltitude)? else {
        return None;
    };
    let r = v.first()?;
    if r.denom == 0 {
        return None;
    }
    let m = f64::from(r.num) / f64::from(r.denom);
    let below = field(exif, Tag::GPSAltitudeRef).and_then(|v| v.get_uint(0)) == Some(1);
    Some(if below { -m } else { m })
}

/// 保留 5 位小数；结果为 -0.0 的改成 0.0。四个输出函数都从这个值出。
fn r5(x: f64) -> f64 {
    let v = (x * 1e5).round() / 1e5;
    if v == 0.0 { 0.0 } else { v }
}

/// `31.23042° N, 121.47370° E`
pub fn coords_text(g: &Gps) -> String {
    let (lat, lon) = (r5(g.lat), r5(g.lon));
    format!(
        "{:.5}° {}, {:.5}° {}",
        lat.abs(),
        if lat < 0.0 { 'S' } else { 'N' },
        lon.abs(),
        if lon < 0.0 { 'W' } else { 'E' },
    )
}

/// `31.23042, 121.47370`（南纬、西经为负）
pub fn copy_text(g: &Gps) -> String {
    format!("{:.5}, {:.5}", r5(g.lat), r5(g.lon))
}

/// 四舍五入到米，如 `12 m`、`-6 m`。
pub fn altitude_text(g: &Gps) -> Option<String> {
    let m = g.alt?.round();
    if !m.is_finite() {
        return None;
    }
    let m = if m == 0.0 { 0.0 } else { m };
    Some(format!("{m:.0} m"))
}

/// macOS 地图的地址。
pub fn maps_url(g: &Gps) -> String {
    let c = copy_text(g).replace(", ", ",");
    format!("maps://?ll={c}&q={c}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use glance_imaging::testkit::{GPS_SAMPLES, GpsSpec, Rat, gps_exif};

    fn sample(name: &str) -> GpsSpec {
        let s = &GPS_SAMPLES.iter().find(|(n, _)| *n == name).unwrap().1;
        GpsSpec {
            lat: s.lat,
            lat_ref: s.lat_ref,
            lon: s.lon,
            lon_ref: s.lon_ref,
            alt: s.alt,
            alt_ref: s.alt_ref,
        }
    }

    fn parse(spec: &GpsSpec) -> Option<Gps> {
        let exif = exif::Reader::new().read_raw(gps_exif(spec)).unwrap();
        read(&exif)
    }

    fn with(lat: [Rat; 3], lat_ref: Option<&'static str>, lon: [Rat; 3]) -> GpsSpec {
        let mut s = sample("north-east");
        s.lat = Some(lat);
        s.lat_ref = lat_ref;
        s.lon = Some(lon);
        s
    }

    const LON: [Rat; 3] = [(121, 1), (28, 1), (2532, 100)];
    const LAT: [Rat; 3] = [(31, 1), (13, 1), (49512, 1000)];

    #[test]
    fn north_east() {
        let g = parse(&sample("north-east")).unwrap();
        assert_eq!(coords_text(&g), "31.23042° N, 121.47370° E");
        assert_eq!(copy_text(&g), "31.23042, 121.47370");
        assert_eq!(altitude_text(&g), None);
        assert_eq!(
            maps_url(&g),
            "maps://?ll=31.23042,121.47370&q=31.23042,121.47370"
        );
    }

    #[test]
    fn south_west() {
        let g = parse(&sample("south-west")).unwrap();
        assert_eq!(coords_text(&g), "33.85690° S, 70.67000° W");
        assert_eq!(copy_text(&g), "-33.85690, -70.67000");
        assert_eq!(
            maps_url(&g),
            "maps://?ll=-33.85690,-70.67000&q=-33.85690,-70.67000"
        );
    }

    #[test]
    fn altitude_rounds_to_metres() {
        assert_eq!(
            altitude_text(&parse(&sample("altitude")).unwrap()).as_deref(),
            Some("12 m")
        );
        assert_eq!(
            altitude_text(&parse(&sample("below-sea")).unwrap()).as_deref(),
            Some("-6 m")
        );
    }

    #[test]
    fn zero_and_broken_have_no_location() {
        assert!(parse(&sample("zero")).is_none());
        assert!(parse(&sample("broken")).is_none());
    }

    #[test]
    fn zero_longitude_alone_is_valid() {
        let g = parse(&with(LAT, Some("N"), [(0, 1), (0, 1), (0, 1)])).unwrap();
        assert_eq!(coords_text(&g), "31.23042° N, 0.00000° E");
    }

    #[test]
    fn invalid_inputs_are_none() {
        assert!(parse(&with(LAT, Some("n"), LON)).is_none());
        assert!(parse(&with(LAT, Some("X"), LON)).is_none());
        assert!(parse(&with(LAT, None, LON)).is_none());
        let mut no_lon = sample("north-east");
        no_lon.lon = None;
        assert!(parse(&no_lon).is_none());
        assert!(parse(&with([(91, 1), (0, 1), (0, 1)], Some("N"), LON)).is_none());
        assert!(parse(&with(LAT, Some("N"), [(181, 1), (0, 1), (0, 1)])).is_none());
    }

    #[test]
    fn rounding_carries() {
        let g = parse(&with([(29999996, 1000000), (0, 1), (0, 1)], Some("N"), LON)).unwrap();
        assert!(coords_text(&g).starts_with("30.00000° N, "));
        assert!(copy_text(&g).starts_with("30.00000, "));
    }

    #[test]
    fn negative_zero_is_normalised() {
        let g = parse(&with([(1, 1000000), (0, 1), (0, 1)], Some("S"), LON)).unwrap();
        assert!(coords_text(&g).starts_with("0.00000° N"));
        assert!(copy_text(&g).starts_with("0.00000, "));
        assert!(maps_url(&g).starts_with("maps://?ll=0.00000,"));
    }

    #[test]
    fn altitude_edge_cases() {
        let mut s = sample("altitude");
        s.alt = Some((1, 10));
        s.alt_ref = Some(1);
        assert_eq!(altitude_text(&parse(&s).unwrap()).as_deref(), Some("0 m"));

        let mut s = sample("altitude");
        s.alt_ref = None;
        assert_eq!(altitude_text(&parse(&s).unwrap()).as_deref(), Some("12 m"));

        let mut s = sample("altitude");
        s.alt = Some((124, 0));
        let g = parse(&s).unwrap();
        assert_eq!(coords_text(&g), "31.23042° N, 121.47370° E");
        assert_eq!(altitude_text(&g), None);
    }

    #[test]
    fn all_fraction_in_degrees_and_trailing_space_ref() {
        let g = parse(&with([(3123042, 100000), (0, 1), (0, 1)], Some("N"), LON)).unwrap();
        assert!(coords_text(&g).starts_with("31.23042° N, "));
        let g = parse(&with(LAT, Some("N "), LON)).unwrap();
        assert_eq!(coords_text(&g), "31.23042° N, 121.47370° E");
    }
}
