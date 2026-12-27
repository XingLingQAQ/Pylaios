use std::time::{SystemTime, UNIX_EPOCH};

/// 当前 Unix 时间戳（秒）；系统时间早于纪元时回退为 0，避免各处重复实现与 panic。
pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}