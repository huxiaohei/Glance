//! 允许连接收件进程的扩展 ID。

/// 开发用固定 ID：由 `extension/dev-key.txt` 里的公钥推出（SHA-256 前 16 字节，每 4 位换成 a–p）。
/// 公钥是公开的，任何人都能加载出同一 ID，所以只在调试构建里放行。
pub const DEV_ID: &str = "gflllkoipfpmgcadjhjbpaelniglpamm";
/// Chrome 应用商店 ID（开发者控制台里的商品 ID）。
pub const CHROME_STORE_ID: Option<&str> = Some("lnpfjfbbplkklnapmhfcdjfkhmjpojhl");
/// Edge 加载项商店 ID（Partner Center 里的 CRX ID）。
pub const EDGE_STORE_ID: Option<&str> = Some("agkmicnkaancgcalcadmmofplfagbhke");

pub fn allowed_origins() -> Vec<String> {
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut ids: Vec<&str> = [CHROME_STORE_ID, EDGE_STORE_ID]
        .into_iter()
        .flatten()
        .collect();
    #[cfg(debug_assertions)]
    ids.push(DEV_ID);
    ids.into_iter()
        .map(|id| format!("chrome-extension://{id}/"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_id_shape() {
        assert_eq!(DEV_ID.len(), 32);
        assert!(DEV_ID.bytes().all(|b| (b'a'..=b'p').contains(&b)));
    }

    #[test]
    fn store_ids_shape() {
        for id in [CHROME_STORE_ID, EDGE_STORE_ID].into_iter().flatten() {
            assert_eq!(id.len(), 32, "{id}");
            assert!(id.bytes().all(|b| (b'a'..=b'p').contains(&b)), "{id}");
        }
    }

    #[test]
    fn store_ids_always_allowed() {
        let all = allowed_origins();
        for id in [CHROME_STORE_ID, EDGE_STORE_ID].into_iter().flatten() {
            assert!(all.contains(&format!("chrome-extension://{id}/")));
        }
    }

    #[test]
    fn dev_id_only_in_debug() {
        let dev = format!("chrome-extension://{DEV_ID}/");
        assert_eq!(allowed_origins().contains(&dev), cfg!(debug_assertions));
    }
}
