use glance_lib::catalog::scan::IMAGE_EXTS;

#[test]
fn macos_关联的扩展名与扫描一致() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tauri.macos.conf.json");
    let text = std::fs::read_to_string(path).expect("读取 tauri.macos.conf.json");
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let assocs = v["bundle"]["fileAssociations"].as_array().unwrap();

    let mut exts: Vec<String> = assocs
        .iter()
        .flat_map(|a| a["ext"].as_array().unwrap().iter())
        .map(|e| e.as_str().unwrap().to_string())
        .collect();
    exts.sort();
    exts.dedup();
    let mut want: Vec<String> = IMAGE_EXTS.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(exts, want);

    for a in assocs {
        assert_eq!(a["rank"], "Alternate");
        assert_eq!(a["role"], "Viewer");
    }
    assert!(assocs.iter().any(|a| {
        a["contentTypes"]
            .as_array()
            .is_some_and(|c| c.iter().any(|t| t == "public.folder"))
    }));
}

#[test]
fn macos_声明了打开服务() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let plist = std::fs::read_to_string(format!("{dir}/Info.plist")).expect("读取 Info.plist");
    for key in [
        "NSServices",
        "openInGlance",
        "public.folder",
        "public.image",
    ] {
        assert!(plist.contains(key), "Info.plist 缺少 {key}");
    }
    let strings =
        std::fs::read_to_string(format!("{dir}/macos/zh-Hans.lproj/ServicesMenu.strings"))
            .expect("读取 ServicesMenu.strings");
    assert!(strings.contains("用 Glance 打开"));

    let text = std::fs::read_to_string(format!("{dir}/tauri.macos.conf.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        v["bundle"]["macOS"]["files"]["Resources/zh-Hans.lproj/ServicesMenu.strings"],
        "macos/zh-Hans.lproj/ServicesMenu.strings"
    );
}

/// 系统缩略图（WIC）认不了的格式另用一个 ProgID，不挂缩略图处理程序，免得盖掉别的软件装好的缩略图。
const 无系统缩略图: [&str; 3] = ["svg", "tga", "psd"];

fn 预期_prog_id(ext: &str) -> &'static str {
    if 无系统缩略图.contains(&ext) {
        "Glance.Image.Other"
    } else {
        "Glance.Image"
    }
}

fn 读钩子() -> String {
    let dir = env!("CARGO_MANIFEST_DIR");
    let bytes = std::fs::read(format!("{dir}/windows/hooks.nsh")).expect("读取 hooks.nsh");
    assert!(
        bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
        "hooks.nsh 须为 UTF-8 带 BOM"
    );
    String::from_utf8(bytes)
        .expect("hooks.nsh 须为 UTF-8")
        .trim_start_matches('\u{feff}')
        .to_string()
}

#[test]
fn windows_钩子覆盖全部扩展名且装卸对称() {
    let hooks = 读钩子();
    for ext in IMAGE_EXTS {
        let key = format!("Software\\Classes\\.{ext}\\OpenWithProgids");
        assert_eq!(hooks.matches(&key).count(), 2, "{ext} 应写一次、删一次");
        let write = format!("WriteRegStr SHCTX \"{key}\" \"{}\" \"\"", 预期_prog_id(ext));
        let del = format!("DeleteRegValue SHCTX \"{key}\" \"{}\"", 预期_prog_id(ext));
        assert_eq!(
            hooks.matches(&write).count(),
            1,
            "{ext} 的打开方式应登记到 {}",
            预期_prog_id(ext)
        );
        assert_eq!(
            hooks.matches(&del).count(),
            1,
            "{ext} 卸载时应删 {}",
            预期_prog_id(ext)
        );
    }
    assert_eq!(
        hooks.matches("\\OpenWithProgids").count(),
        2 * IMAGE_EXTS.len(),
        "钩子里不得有多余的扩展名"
    );
    for s in [
        "Directory\\shell\\Glance",
        "Directory\\Background\\shell\\Glance",
        "\"%V\"",
        "\"%1\"",
        "用 Glance 打开",
        "Open with Glance",
        "NSIS_HOOK_POSTINSTALL",
        "NSIS_HOOK_PREUNINSTALL",
    ] {
        assert!(hooks.contains(s), "hooks.nsh 缺少 {s}");
    }
    assert!(hooks.matches("DeleteRegKey").count() >= 3);
    assert!(!hooks.contains("HKCR"));
    assert!(!hooks.contains("UserChoice"));
    for line in hooks.lines().filter(|l| l.contains("Software\\Classes\\.")) {
        assert!(
            line.contains("OpenWithProgids"),
            "不得写扩展名键默认值：{line}"
        );
    }

    let dir = env!("CARGO_MANIFEST_DIR");
    let win = std::fs::read_to_string(format!("{dir}/tauri.windows.conf.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&win).unwrap();
    let hook_path = v["bundle"]["windows"]["nsis"]["installerHooks"]
        .as_str()
        .unwrap();
    assert!(std::path::Path::new(dir).join(hook_path).exists());
    let base = std::fs::read_to_string(format!("{dir}/tauri.conf.json")).unwrap();
    let langs = v["bundle"]["windows"]["nsis"]["languages"]
        .as_array()
        .unwrap();
    assert!(langs.iter().any(|l| l == "SimpChinese"));
    assert!(!win.contains("fileAssociations"));
    assert!(!base.contains("fileAssociations"));
}

#[test]
fn windows_钩子登记应用能力且卸载时删除() {
    let hooks = 读钩子();
    for ext in IMAGE_EXTS {
        let line = format!(
            "\"Software\\Glance\\Capabilities\\FileAssociations\" \".{ext}\" \"{}\"",
            预期_prog_id(ext)
        );
        assert_eq!(
            hooks.matches(&line).count(),
            1,
            "{ext} 的能力登记应恰好一次"
        );
    }
    assert!(hooks.contains("WriteRegStr SHCTX \"Software\\RegisteredApplications\" \"Glance\" \"Software\\Glance\\Capabilities\""));
    assert!(hooks.contains("DeleteRegValue SHCTX \"Software\\RegisteredApplications\" \"Glance\""));
    assert!(hooks.contains("DeleteRegKey SHCTX \"Software\\Glance\\Capabilities\""));
}

#[test]
fn nsis_registers_collector() {
    use glance_lib::collect::ids::{CHROME_STORE_ID, EDGE_STORE_ID};
    let hooks = 读钩子();
    assert!(hooks.contains("!define HOST_NAME \"app.glance.collector\""));
    for key in [
        "Software\\Google\\Chrome\\NativeMessagingHosts\\${HOST_NAME}",
        "Software\\Microsoft\\Edge\\NativeMessagingHosts\\${HOST_NAME}",
    ] {
        let write = format!("WriteRegStr SHCTX \"{key}\" \"\" ");
        let del = format!("DeleteRegKey SHCTX \"{key}\"");
        assert_eq!(hooks.matches(&write).count(), 1, "{key} 应写一次");
        assert_eq!(hooks.matches(&del).count(), 1, "{key} 应删一次");
    }
    assert!(hooks.contains("Delete \"$INSTDIR\\${HOST_NAME}.json\""));
    assert!(hooks.contains("\"type\": \"stdio\""));
    // 白名单与 ids.rs 的商店 ID 一致（两个都没填时是空数组；开发 ID 不进安装器）。
    let ids: Vec<&str> = [CHROME_STORE_ID, EDGE_STORE_ID]
        .into_iter()
        .flatten()
        .collect();
    if ids.is_empty() {
        assert!(hooks.contains("\"allowed_origins\": []"));
    } else {
        for id in ids {
            assert!(hooks.contains(&format!("chrome-extension://{id}/")));
        }
    }
    assert!(!hooks.contains(glance_lib::collect::ids::DEV_ID));
}

#[test]
fn windows_钩子给常见格式登记系统缩略图() {
    let hooks = 读钩子();
    // 资源管理器的缩略图处理程序（IThumbnailProvider）挂在 Glance.Image 上，指向系统自带、经 WIC 解码的
    // PhotoThumbnailProvider；Glance 设为默认后，WebP / HEIC / AVIF 等仍出缩略图，而不是显示应用图标。
    let thumb = "WriteRegStr SHCTX \"Software\\Classes\\Glance.Image\\ShellEx\\{e357fccd-a995-4576-b01f-234630154e96}\" \"\" \"{C7657C4A-9F68-40fa-A4DF-96BC08EB3551}\"";
    assert_eq!(hooks.matches(thumb).count(), 1);
    assert!(!hooks.contains("Glance.Image.Other\\ShellEx"));
    for prog in ["Glance.Image", "Glance.Image.Other"] {
        for (sub, val) in [
            // 出不了缩略图时资源管理器显示这个图标：用“图片文件”图标，不用应用图标，
            // 免得缺解码组件的格式（如没装 WebP 扩展时的 WebP）看着像图片变成了应用图标。
            ("DefaultIcon", "'$INSTDIR\\image-file.ico,0'"),
            (
                "shell\\open\\command",
                "'\"$INSTDIR\\${MAINBINARYNAME}.exe\" \"%1\"'",
            ),
        ] {
            let line = format!("WriteRegStr SHCTX \"Software\\Classes\\{prog}\\{sub}\" \"\" {val}");
            assert_eq!(hooks.matches(&line).count(), 1, "缺少 {line}");
        }
        // 按整行比较：Windows 上检出的文件是 CRLF，且 Glance.Image 是 Glance.Image.Other 的前缀。
        let del = format!("DeleteRegKey SHCTX \"Software\\Classes\\{prog}\"");
        assert_eq!(
            hooks.lines().filter(|l| l.trim() == del).count(),
            1,
            "卸载时应删 {prog}"
        );
    }
}

/// ICO 文件里各幅图的边长（目录项里 0 表示 256）。
fn ico_尺寸(bytes: &[u8]) -> Vec<u32> {
    assert_eq!(&bytes[..4], &[0, 0, 1, 0], "不是 ICO 文件");
    let n = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
    (0..n)
        .map(|i| {
            let e = &bytes[6 + i * 16..6 + (i + 1) * 16];
            assert_eq!(e[0], e[1], "应为正方形");
            let len = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
            let at = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
            assert!(at + len <= bytes.len(), "目录项超出文件");
            if e[0] == 0 { 256 } else { u32::from(e[0]) }
        })
        .collect()
}

#[test]
fn windows_图片文件图标随安装包带上() {
    let dir = env!("CARGO_MANIFEST_DIR");
    // 图标作为资源装到 $INSTDIR\image-file.ico，钩子里的 DefaultIcon 指向它。
    let text = std::fs::read_to_string(format!("{dir}/tauri.windows.conf.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        v["bundle"]["resources"]["windows/image-file.ico"],
        "image-file.ico"
    );
    let ico = std::fs::read(format!("{dir}/windows/image-file.ico")).expect("读取 image-file.ico");
    let sizes = ico_尺寸(&ico);
    for want in [16, 24, 32, 48, 256] {
        assert!(sizes.contains(&want), "图标缺少 {want} 像素这一幅");
    }
    // 目录右键菜单的图标仍是应用图标。
    let hooks = 读钩子();
    assert_eq!(
        hooks
            .matches("\"Icon\" '$INSTDIR\\${MAINBINARYNAME}.exe,0'")
            .count(),
        2
    );
}
