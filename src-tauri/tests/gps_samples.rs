//! 拍摄位置端到端：样张拼成 JPEG 写盘，经 `image_details` 与 `gps_of` 读回。

use glance_imaging::testkit::{GPS_SAMPLES, gps_exif, jpeg_with_exif};
use glance_lib::catalog::details::{gps_of, image_details};
use glance_lib::catalog::gps;

#[test]
fn samples_show_expected_coords_and_altitude() {
    let tmp = tempfile::tempdir().unwrap();
    let want: [(&str, Option<&str>, Option<&str>); 6] = [
        ("north-east", Some("31.23042° N, 121.47370° E"), None),
        ("south-west", Some("33.85690° S, 70.67000° W"), None),
        ("altitude", Some("31.23042° N, 121.47370° E"), Some("12 m")),
        ("below-sea", Some("31.23042° N, 121.47370° E"), Some("-6 m")),
        ("zero", None, None),
        ("broken", None, None),
    ];
    for (name, spec) in GPS_SAMPLES.iter() {
        let path = tmp.path().join(format!("{name}.jpg"));
        std::fs::write(&path, jpeg_with_exif(&gps_exif(spec))).unwrap();
        let got = image_details(&path).unwrap().gps;
        let (_, coords, alt) = want.iter().find(|(n, _, _)| n == name).unwrap();
        assert_eq!(
            got.as_ref().map(|g| g.coords.as_str()),
            *coords,
            "coords of {name}"
        );
        assert_eq!(
            got.as_ref().and_then(|g| g.altitude.as_deref()),
            *alt,
            "altitude of {name}"
        );
    }
}

#[test]
fn gps_of_gives_copy_text_and_none_for_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("ne.jpg");
    std::fs::write(&path, jpeg_with_exif(&gps_exif(&GPS_SAMPLES[0].1))).unwrap();
    assert_eq!(
        gps_of(&path).map(|g| gps::copy_text(&g)).as_deref(),
        Some("31.23042, 121.47370")
    );
    assert!(gps_of(&tmp.path().join("nope.jpg")).is_none());
}
