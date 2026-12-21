use pylaios_core::{AppEntry, AppSourceKind};
use rusqlite::{Connection, params};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use thiserror::Error;

const CURRENT_SCHEMA_VERSION: i32 = 3;
const LOSSLESS_U16_PREFIX: &str = "\0u16:";
pub const MAX_HISTORY_QUERY_LIMIT: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct IconLoadOutcome {
    pub icons: std::collections::HashMap<String, CachedIcon>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedDirConfig {
    pub dir_path: PathBuf,
    pub config_sha256: String,
    pub trusted_at: i64,
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("SQLite 操作失败: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("JSON 序列化或反序列化失败: {0}")]
    Json(#[from] serde_json::Error),
    #[error("数据库中的 source 字段无效: {0}")]
    InvalidSource(String),
    #[error("数据库中的无损路径编码无效: {0}")]
    InvalidEncodedPath(String),
    #[error("数据库 Schema 版本过新（当前 {found}，支持最高 {supported}）")]
    UnsupportedSchemaVersion { found: i32, supported: i32 },
    #[error("无效查询参数: {0}")]
    InvalidArgument(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconcileReport {
    pub upserted: usize,
    pub removed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRow {
    pub id: i64,
    pub ext: String,
    pub dir_hash: String,
    pub app_or_profile_id: String,
    pub timestamp: i64,
}

pub struct StateStore {
    conn: Connection,
}

impl StateStore {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = FULL;
            ",
        )?;

        let version: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > CURRENT_SCHEMA_VERSION {
            return Err(StoreError::UnsupportedSchemaVersion {
                found: version,
                supported: CURRENT_SCHEMA_VERSION,
            });
        }
        if version < CURRENT_SCHEMA_VERSION {
            migrate_to_latest(&mut conn, version)?;
        }

        Ok(Self { conn })
    }

    /// 仅批量 UPSERT 应用条目（保留用户已设置的 `hidden` 与 `aliases`）。
    pub fn upsert_apps(&mut self, apps: &[AppEntry]) -> Result<usize, StoreError> {
        let tx = self.conn.transaction()?;
        upsert_in_tx(&tx, apps)?;
        tx.commit()?;
        Ok(apps.len())
    }

    /// 在单个事务内同步应用索引：UPSERT 本次发现的全部应用，
    /// 并仅清理 `succeeded_sources` 中已不存在于本次结果的陈旧记录，
    /// 同时保留未扫描或扫描失败来源的条目，以及用户的 `hidden` 与 `aliases`。
    pub fn reconcile_apps(
        &mut self,
        apps: &[AppEntry],
        succeeded_sources: &[AppSourceKind],
    ) -> Result<ReconcileReport, StoreError> {
        let tx = self.conn.transaction()?;
        upsert_in_tx(&tx, apps)?;

        let new_ids: HashSet<&str> = apps.iter().map(|a| a.id.as_str()).collect();
        let unique_sources: HashSet<AppSourceKind> = succeeded_sources.iter().copied().collect();

        let mut stale_ids = Vec::new();
        {
            let mut select_stmt = tx.prepare("SELECT id FROM apps WHERE source = ?1")?;
            for src in &unique_sources {
                let rows = select_stmt.query_map([src.as_str()], |row| row.get::<_, String>(0))?;
                for row in rows {
                    let id = row?;
                    if !new_ids.contains(id.as_str()) {
                        stale_ids.push(id);
                    }
                }
            }
        }

        let mut removed = 0usize;
        if !stale_ids.is_empty() {
            let mut delete_stmt = tx.prepare("DELETE FROM apps WHERE id = ?1")?;
            for id in &stale_ids {
                removed += delete_stmt.execute([id.as_str()])?;
            }
        }

        tx.commit()?;
        Ok(ReconcileReport {
            upserted: apps.len(),
            removed,
        })
    }

    pub fn list_apps(&self, include_hidden: bool) -> Result<Vec<AppEntry>, StoreError> {
        let sql = if include_hidden {
            "SELECT id, name, pinyin_full, pinyin_abbr, exec_path, aumid, source, default_args, working_dir, icon_location, aliases, hidden, updated_at FROM apps ORDER BY name COLLATE NOCASE"
        } else {
            "SELECT id, name, pinyin_full, pinyin_abbr, exec_path, aumid, source, default_args, working_dir, icon_location, aliases, hidden, updated_at FROM apps WHERE hidden = 0 ORDER BY name COLLATE NOCASE"
        };

        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |row| {
            let source_raw: String = row.get(6)?;
            let default_args_raw: String = row.get(7)?;
            let working_dir_raw: Option<String> = row.get(8)?;
            let aliases_raw: String = row.get(10)?;
            let hidden_int: i64 = row.get(11)?;

            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                source_raw,
                default_args_raw,
                working_dir_raw,
                row.get::<_, Option<String>>(9)?,
                aliases_raw,
                hidden_int != 0,
                row.get::<_, i64>(12)?,
            ))
        })?;

        let mut apps = Vec::new();
        for item in rows {
            let (
                id,
                name,
                pinyin_full,
                pinyin_abbr,
                exec_path_raw,
                aumid,
                source_raw,
                default_args_raw,
                working_dir_raw,
                icon_location,
                aliases_raw,
                hidden,
                updated_at,
            ) = item?;

            let source = AppSourceKind::from_db_str(&source_raw)
                .ok_or(StoreError::InvalidSource(source_raw))?;
            let exec_path = decode_path_lossless(&exec_path_raw)?;
            let working_dir = match working_dir_raw {
                Some(raw) => Some(decode_path_lossless(&raw)?),
                None => None,
            };
            let default_args: Vec<String> = serde_json::from_str(&default_args_raw)?;
            let aliases: Vec<String> = serde_json::from_str(&aliases_raw)?;

            apps.push(AppEntry {
                id,
                name,
                pinyin_full,
                pinyin_abbr,
                exec_path,
                aumid,
                source,
                default_args,
                working_dir,
                icon_location,
                aliases,
                hidden,
                updated_at,
            });
        }
        Ok(apps)
    }

    pub fn set_app_hidden(&self, id: &str, hidden: bool) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE apps SET hidden = ?1 WHERE id = ?2",
            params![if hidden { 1i64 } else { 0i64 }, id],
        )?;
        Ok(())
    }

    pub fn set_app_aliases(&self, id: &str, aliases: &[String]) -> Result<(), StoreError> {
        let aliases_json = serde_json::to_string(aliases)?;
        self.conn.execute(
            "UPDATE apps SET aliases = ?1 WHERE id = ?2",
            params![aliases_json, id],
        )?;
        Ok(())
    }

    /// 删除指定应用记录及其图标缓存（用于移除手动添加的应用）。
    pub fn delete_app(&self, id: &str) -> Result<bool, StoreError> {
        let _ = self
            .conn
            .execute("DELETE FROM icon_cache WHERE app_id = ?1", params![id]);
        let affected = self
            .conn
            .execute("DELETE FROM apps WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    pub fn record_open(
        &self,
        ext: &str,
        dir_hash: &str,
        app_or_profile_id: &str,
        timestamp: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO open_history (ext, dir_hash, app_or_profile_id, timestamp) VALUES (?1, ?2, ?3, ?4)",
            params![ext, dir_hash, app_or_profile_id, timestamp],
        )?;
        Ok(())
    }

    /// 在单个事务中批量记录多选文件的打开历史。
    pub fn record_opens(
        &mut self,
        entries: &[(String, String)],
        app_or_profile_id: &str,
        timestamp: i64,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO open_history (ext, dir_hash, app_or_profile_id, timestamp) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (ext, dir_hash) in entries {
                stmt.execute(params![ext, dir_hash, app_or_profile_id, timestamp])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// 清理早于 `now_unix - keep_days * 86400` 的历史打开记录。
    pub fn prune_history(&self, keep_days: u32, now_unix: i64) -> Result<usize, StoreError> {
        let retention_secs = i64::from(keep_days).saturating_mul(86_400);
        let cutoff = now_unix.saturating_sub(retention_secs);
        let deleted = self
            .conn
            .execute("DELETE FROM open_history WHERE timestamp < ?1", [cutoff])?;
        Ok(deleted)
    }

    /// 按时间倒序读取最近的打开历史记录，供管理后台展示。
    pub fn list_recent_history(&self, limit: usize) -> Result<Vec<HistoryRow>, StoreError> {
        if limit > MAX_HISTORY_QUERY_LIMIT {
            return Err(StoreError::InvalidArgument(format!(
                "历史查询 limit ({limit}) 超出上限 {MAX_HISTORY_QUERY_LIMIT}"
            )));
        }
        let sql_limit = i64::try_from(limit).map_err(|_| {
            StoreError::InvalidArgument(format!("历史查询 limit ({limit}) 无法转换为 SQLite 整数"))
        })?;
        let mut stmt = self.conn.prepare(
            "SELECT id, ext, dir_hash, app_or_profile_id, timestamp FROM open_history ORDER BY timestamp DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([sql_limit], |row| {
            Ok(HistoryRow {
                id: row.get(0)?,
                ext: row.get(1)?,
                dir_hash: row.get(2)?,
                app_or_profile_id: row.get(3)?,
                timestamp: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    /// 按扩展名与目录指纹计算历史打开 Frecency 分数（14 天时间半衰期；同目录权重 3x）。
    pub fn query_ext_frecency(
        &self,
        ext: &str,
        dir_hash: &str,
        now_unix: i64,
    ) -> Result<std::collections::HashMap<String, f64>, StoreError> {
        let clean_ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        let mut scores = std::collections::HashMap::new();
        if clean_ext.is_empty() {
            return Ok(scores);
        }

        let mut stmt = self.conn.prepare(
            "SELECT dir_hash, app_or_profile_id, timestamp FROM open_history
             WHERE lower(ltrim(ext, '.')) = ?1
             ORDER BY timestamp DESC LIMIT 500",
        )?;
        let rows = stmt.query_map([clean_ext], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;

        for item in rows {
            let (row_dir, app_ref, ts) = item?;
            let age_days = (now_unix.saturating_sub(ts) as f64 / 86_400.0).max(0.0);
            let decay = 1.0 / (1.0 + age_days / 14.0);
            let dir_boost = if !dir_hash.is_empty() && row_dir == dir_hash {
                3.0
            } else {
                1.0
            };
            let delta = dir_boost * decay;
            *scores.entry(app_ref.clone()).or_insert(0.0) += delta;
            if let Some(stripped) = app_ref.strip_prefix("app:") {
                *scores.entry(stripped.to_string()).or_insert(0.0) += delta;
            }
        }
        Ok(scores)
    }

    /// 读取缓存的 RGBA 图标（按 `(source_key, icon_index, mtime)` 精确命中，并校验尺寸上限与字节长度）。
    pub fn get_cached_icon(
        &self,
        source_key: &str,
        icon_index: i32,
        mtime: i64,
    ) -> Result<Option<CachedIcon>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT width, height, rgba FROM icon_cache WHERE source_key = ?1 AND icon_index = ?2 AND mtime = ?3",
        )?;
        let mut rows = stmt.query(params![source_key, icon_index, mtime])?;
        if let Some(row) = rows.next()? {
            let width_i: i64 = row.get(0)?;
            let height_i: i64 = row.get(1)?;
            let rgba: Vec<u8> = row.get(2)?;
            let (Ok(width), Ok(height)) = (u32::try_from(width_i), u32::try_from(height_i)) else {
                return Err(StoreError::InvalidArgument(format!(
                    "图标缓存行包含非法宽高 ({width_i}x{height_i})"
                )));
            };
            let expected = (width as usize)
                .checked_mul(height as usize)
                .and_then(|p| p.checked_mul(4));
            if width == 0
                || height == 0
                || width > crate::icon::MAX_ICON_DIMENSION
                || height > crate::icon::MAX_ICON_DIMENSION
                || expected != Some(rgba.len())
            {
                return Err(StoreError::InvalidArgument(format!(
                    "图标缓存行尺寸越界或字节长度损坏 ({width}x{height}, {} bytes)",
                    rgba.len()
                )));
            }
            return Ok(Some(CachedIcon {
                width,
                height,
                rgba,
            }));
        }
        Ok(None)
    }

    /// 写入或更新应用 RGBA 图标缓存（校验安全尺寸上限，并清理同一 `(source_key, icon_index)` 的旧时间戳条目）。
    pub fn put_cached_icon(
        &mut self,
        source_key: &str,
        icon_index: i32,
        mtime: i64,
        icon: &CachedIcon,
    ) -> Result<(), StoreError> {
        let expected = (icon.width as usize)
            .checked_mul(icon.height as usize)
            .and_then(|p| p.checked_mul(4));
        if icon.width == 0
            || icon.height == 0
            || icon.width > crate::icon::MAX_ICON_DIMENSION
            || icon.height > crate::icon::MAX_ICON_DIMENSION
            || expected != Some(icon.rgba.len())
        {
            return Err(StoreError::InvalidArgument(format!(
                "图标 RGBA 缓冲尺寸超限或与宽高不匹配 ({}x{}, {} bytes)",
                icon.width,
                icon.height,
                icon.rgba.len()
            )));
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM icon_cache WHERE source_key = ?1 AND icon_index = ?2",
            params![source_key, icon_index],
        )?;
        tx.execute(
            "INSERT INTO icon_cache (source_key, icon_index, mtime, width, height, rgba) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                source_key,
                icon_index,
                mtime,
                i64::from(icon.width),
                i64::from(icon.height),
                icon.rgba.as_slice(),
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 批量加载或提取应用图标（SQLite 底层错误向上传播；单应用权限/mtime/损坏缓存/GDI 异常记录结构化告警并优雅降级）。
    pub fn load_or_extract_icons(
        &mut self,
        apps: &[AppEntry],
    ) -> Result<IconLoadOutcome, StoreError> {
        use std::io::ErrorKind;
        use std::time::UNIX_EPOCH;

        let mut outcome = IconLoadOutcome::default();
        for app in apps {
            let (src_path, icon_index) =
                crate::icon::resolve_icon_source(&app.exec_path, app.icon_location.as_deref());
            let meta = match std::fs::metadata(&src_path) {
                Ok(m) => m,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => {
                    outcome.warnings.push(format!(
                        "读取应用「{}」图标源元数据失败 ({}): {err}",
                        app.name,
                        src_path.display()
                    ));
                    continue;
                }
            };
            let modified = match meta.modified() {
                Ok(t) => t,
                Err(err) => {
                    outcome.warnings.push(format!(
                        "读取应用「{}」图标源修改时间失败 ({}): {err}",
                        app.name,
                        src_path.display()
                    ));
                    continue;
                }
            };
            let mtime = match modified.duration_since(UNIX_EPOCH) {
                Ok(d) => match i64::try_from(d.as_secs()) {
                    Ok(secs) => secs,
                    Err(_) => {
                        outcome.warnings.push(format!(
                            "应用「{}」图标源修改时间超出范围 ({})",
                            app.name,
                            src_path.display()
                        ));
                        continue;
                    }
                },
                Err(err) => {
                    outcome.warnings.push(format!(
                        "应用「{}」图标源修改时间早于 UNIX 纪元 ({}): {err}",
                        app.name,
                        src_path.display()
                    ));
                    continue;
                }
            };
            let source_key = encode_path_lossless(&src_path);

            match self.get_cached_icon(&source_key, icon_index, mtime) {
                Ok(Some(cached)) => {
                    outcome.icons.insert(app.id.clone(), cached);
                    continue;
                }
                Ok(None) => {}
                Err(StoreError::InvalidArgument(reason)) => {
                    outcome.warnings.push(format!(
                        "应用「{}」图标缓存行已损坏，正在清理重建: {reason}",
                        app.name
                    ));
                    self.conn.execute(
                        "DELETE FROM icon_cache WHERE source_key = ?1 AND icon_index = ?2",
                        params![source_key, icon_index],
                    )?;
                }
                Err(err) => return Err(err),
            }

            match crate::icon::extract_app_icon(&app.exec_path, app.icon_location.as_deref()) {
                Ok(Some(extracted)) => {
                    let cached = CachedIcon {
                        width: extracted.width,
                        height: extracted.height,
                        rgba: extracted.rgba,
                    };
                    self.put_cached_icon(&source_key, icon_index, mtime, &cached)?;
                    outcome.icons.insert(app.id.clone(), cached);
                }
                Ok(None) => {}
                Err(err) => {
                    outcome
                        .warnings
                        .push(format!("提取应用「{}」图标失败: {err}", app.name));
                }
            }
        }
        Ok(outcome)
    }

    /// 信任指定目录下的 `.openwith.toml`（绑定精确 SHA-256 摘要，拒绝包含符号链接/重解析点的目录路径）。
    pub fn trust_dir_config(
        &self,
        dir_path: &Path,
        sha256_hex: &str,
        trusted_at: i64,
    ) -> Result<(), StoreError> {
        let key = validate_real_trusted_dir_key(dir_path)?;
        self.conn.execute(
            "INSERT INTO trusted_dir_configs (dir_path, config_sha256, trusted_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(dir_path) DO UPDATE SET
                config_sha256 = excluded.config_sha256,
                trusted_at = excluded.trusted_at",
            params![key, sha256_hex, trusted_at],
        )?;
        Ok(())
    }

    /// 校验指定目录及其 `.openwith.toml` 的 SHA-256 是否已通过显式信任（包含符号链接/重解析点时一律返回 false）。
    pub fn is_dir_config_trusted(
        &self,
        dir_path: &Path,
        sha256_hex: &str,
    ) -> Result<bool, StoreError> {
        let Ok(key) = validate_real_trusted_dir_key(dir_path) else {
            return Ok(false);
        };
        let mut stmt = self
            .conn
            .prepare("SELECT config_sha256 FROM trusted_dir_configs WHERE dir_path = ?1")?;
        let mut rows = stmt.query(params![key])?;
        if let Some(row) = rows.next()? {
            let stored_hash: String = row.get(0)?;
            return Ok(stored_hash.eq_ignore_ascii_case(sha256_hex));
        }
        Ok(false)
    }

    /// 撤销指定目录 `.openwith.toml` 的信任记录。
    pub fn revoke_dir_config(&self, dir_path: &Path) -> Result<bool, StoreError> {
        let key = normalize_trusted_dir_key(dir_path);
        let affected = self.conn.execute(
            "DELETE FROM trusted_dir_configs WHERE dir_path = ?1",
            params![key],
        )?;
        Ok(affected > 0)
    }

    /// 列出所有当前受信任的目录级 `.openwith.toml` 记录。
    pub fn list_trusted_dir_configs(&self) -> Result<Vec<TrustedDirConfig>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT dir_path, config_sha256, trusted_at FROM trusted_dir_configs ORDER BY trusted_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (raw_dir, config_sha256, trusted_at) = row?;
            let dir_path = decode_path_lossless(&raw_dir)?;
            out.push(TrustedDirConfig {
                dir_path,
                config_sha256,
                trusted_at,
            });
        }
        Ok(out)
    }
}

fn is_dir_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

/// 严格校验目录路径链上无符号链接或 Windows 重解析点，并编码规范化的实体目录键。
fn validate_real_trusted_dir_key(dir_path: &Path) -> Result<String, StoreError> {
    let abs = if dir_path.is_absolute() {
        dir_path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| StoreError::InvalidArgument(format!("获取当前目录失败: {e}")))?
            .join(dir_path)
    };
    let mut prefix = PathBuf::new();
    for comp in abs.components() {
        prefix.push(comp);
        if matches!(
            comp,
            std::path::Component::Prefix(_) | std::path::Component::RootDir
        ) {
            continue;
        }
        let meta = std::fs::symlink_metadata(&prefix).map_err(|e| {
            StoreError::InvalidArgument(format!("读取目录元数据失败 ({}): {e}", prefix.display()))
        })?;
        if is_dir_symlink_or_reparse(&meta) {
            return Err(StoreError::InvalidArgument(format!(
                "拒绝信任包含符号链接或重解析点的目录路径: {}",
                prefix.display()
            )));
        }
    }
    let dir_meta = std::fs::symlink_metadata(&abs).map_err(|e| {
        StoreError::InvalidArgument(format!("读取目标目录失败 ({}): {e}", abs.display()))
    })?;
    if !dir_meta.is_dir() {
        return Err(StoreError::InvalidArgument(format!(
            "目标路径不是有效目录: {}",
            abs.display()
        )));
    }
    let canonical = std::fs::canonicalize(&abs).map_err(|e| {
        StoreError::InvalidArgument(format!("规范化目录路径失败 ({}): {e}", abs.display()))
    })?;
    Ok(encode_path_lossless(&canonical))
}

fn normalize_trusted_dir_key(dir_path: &Path) -> String {
    let canonical = std::fs::canonicalize(dir_path).unwrap_or_else(|_| dir_path.to_path_buf());
    encode_path_lossless(&canonical)
}

fn migrate_to_latest(conn: &mut Connection, from_version: i32) -> Result<(), StoreError> {
    let tx = conn.transaction()?;

    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS apps (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            pinyin_full TEXT NOT NULL,
            pinyin_abbr TEXT NOT NULL,
            exec_path TEXT NOT NULL,
            aumid TEXT,
            source TEXT NOT NULL,
            default_args TEXT NOT NULL,
            working_dir TEXT,
            icon_location TEXT,
            aliases TEXT NOT NULL,
            hidden INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS open_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ext TEXT NOT NULL,
            dir_hash TEXT NOT NULL,
            app_or_profile_id TEXT NOT NULL,
            timestamp INTEGER NOT NULL
        );

        DROP INDEX IF EXISTS idx_open_history_ext_dir;
        CREATE INDEX IF NOT EXISTS idx_open_history_ext_dir_ts
            ON open_history (ext, dir_hash, timestamp DESC);

        CREATE TABLE IF NOT EXISTS trusted_dir_configs (
            dir_path TEXT PRIMARY KEY,
            config_sha256 TEXT NOT NULL,
            trusted_at INTEGER NOT NULL
        );
        ",
    )?;

    if from_version < 2 {
        // 清理早期版本遗留的未实现 `uwp` 来源记录，避免升级后读取失败。
        tx.execute("DELETE FROM apps WHERE source = 'uwp'", [])?;

        // 当 user_version < 2 时，确定性地按旧版分隔符格式（\u{1f} 与 ,）解析并转换为 JSON 数组，
        // 不通过“能否解析为 JSON”做启发式推断，避免旧参数本身恰好为 `[]` 等文本时被误解释。
        let mut updates: Vec<(String, String, String)> = Vec::new();
        {
            let mut stmt = tx.prepare("SELECT id, default_args, aliases FROM apps")?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (id, raw_args, raw_aliases) = row?;
                let parsed_args: Vec<String> = if raw_args.is_empty() {
                    Vec::new()
                } else {
                    raw_args.split('\u{1f}').map(ToString::to_string).collect()
                };
                let parsed_aliases: Vec<String> = raw_aliases
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
                let new_args = serde_json::to_string(&parsed_args)?;
                let new_aliases = serde_json::to_string(&parsed_aliases)?;
                updates.push((id, new_args, new_aliases));
            }
        }

        if !updates.is_empty() {
            let mut update_stmt =
                tx.prepare("UPDATE apps SET default_args = ?1, aliases = ?2 WHERE id = ?3")?;
            for (id, new_args, new_aliases) in updates {
                update_stmt.execute(params![new_args, new_aliases, id])?;
            }
        }
    }

    if from_version < 3 {
        // Schema v3：升级 icon_cache 为直接缓存 32-bit RGBA 像素块，主键 (source_key, icon_index, mtime)
        tx.execute_batch(
            "
            DROP TABLE IF EXISTS icon_cache;
            CREATE TABLE icon_cache (
                source_key TEXT NOT NULL,
                icon_index INTEGER NOT NULL,
                mtime INTEGER NOT NULL,
                width INTEGER NOT NULL,
                height INTEGER NOT NULL,
                rgba BLOB NOT NULL,
                PRIMARY KEY (source_key, icon_index, mtime)
            );
            ",
        )?;
    }

    tx.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(())
}

fn upsert_in_tx(tx: &rusqlite::Transaction<'_>, apps: &[AppEntry]) -> Result<(), StoreError> {
    let mut stmt = tx.prepare(
        "
        INSERT INTO apps (
            id, name, pinyin_full, pinyin_abbr, exec_path, aumid, source,
            default_args, working_dir, icon_location, aliases, hidden, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
        ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            pinyin_full = excluded.pinyin_full,
            pinyin_abbr = excluded.pinyin_abbr,
            exec_path = excluded.exec_path,
            aumid = excluded.aumid,
            source = excluded.source,
            default_args = excluded.default_args,
            working_dir = excluded.working_dir,
            icon_location = excluded.icon_location,
            updated_at = excluded.updated_at
        ",
    )?;

    for app in apps {
        let default_args_json = serde_json::to_string(&app.default_args)?;
        let aliases_json = serde_json::to_string(&app.aliases)?;
        let exec_path_encoded = encode_path_lossless(&app.exec_path);
        let working_dir_encoded = app.working_dir.as_deref().map(encode_path_lossless);

        stmt.execute(params![
            app.id,
            app.name,
            app.pinyin_full,
            app.pinyin_abbr,
            exec_path_encoded,
            app.aumid,
            app.source.as_str(),
            default_args_json,
            working_dir_encoded,
            app.icon_location,
            aliases_json,
            if app.hidden { 1i64 } else { 0i64 },
            app.updated_at,
        ])?;
    }

    Ok(())
}

/// 无损编码路径：合法 UTF-8 路径原样存为可读文本；包含孤立 UTF-16 代理项的 Windows 路径使用 `\0u16:<hex>` 无损保存。
pub fn encode_path_lossless(path: &Path) -> String {
    if let Some(s) = path.to_str()
        && !s.starts_with(LOSSLESS_U16_PREFIX)
    {
        return s.to_string();
    }

    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let mut out = String::from(LOSSLESS_U16_PREFIX);
        for unit in path.as_os_str().encode_wide() {
            use std::fmt::Write;
            let _ = write!(&mut out, "{unit:04x}");
        }
        out
    }

    #[cfg(not(windows))]
    {
        path.to_string_lossy().into_owned()
    }
}

pub fn decode_path_lossless(raw: &str) -> Result<PathBuf, StoreError> {
    if let Some(hex) = raw.strip_prefix(LOSSLESS_U16_PREFIX) {
        #[cfg(windows)]
        {
            use std::ffi::OsString;
            use std::os::windows::ffi::OsStringExt;
            let (chunks, rem) = hex.as_bytes().as_chunks::<4>();
            if !rem.is_empty() {
                return Err(StoreError::InvalidEncodedPath(raw.to_string()));
            }
            let mut units = Vec::with_capacity(chunks.len());
            for chunk in chunks {
                let s = std::str::from_utf8(chunk)
                    .map_err(|_| StoreError::InvalidEncodedPath(raw.to_string()))?;
                let val = u16::from_str_radix(s, 16)
                    .map_err(|_| StoreError::InvalidEncodedPath(raw.to_string()))?;
                units.push(val);
            }
            return Ok(PathBuf::from(OsString::from_wide(&units)));
        }
        #[cfg(not(windows))]
        {
            let _ = hex;
            return Err(StoreError::InvalidEncodedPath(raw.to_string()));
        }
    }
    Ok(PathBuf::from(raw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_entry(id: &str, name: &str, source: AppSourceKind) -> AppEntry {
        AppEntry {
            id: id.to_string(),
            name: name.to_string(),
            pinyin_full: name.to_lowercase(),
            pinyin_abbr: "t".to_string(),
            exec_path: PathBuf::from(format!(r"C:\Apps\{name}.exe")),
            aumid: None,
            source,
            default_args: vec!["--flag".to_string(), "a,b\u{1f}c".to_string(), "".to_string()],
            working_dir: None,
            icon_location: None,
            aliases: vec!["alias,1".to_string(), "alias \"2\"".to_string()],
            hidden: false,
            updated_at: 100,
        }
    }

    #[test]
    fn roundtrip_json_fields_and_preserve_user_edits_on_reconcile() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!("pylaios_store_{nanos}.db"));

        let mut store = StateStore::open(&db_path).unwrap();
        let vsc = make_entry("app:vscode", "VSCode", AppSourceKind::Registry);
        let old_reg = make_entry("app:old", "OldRegApp", AppSourceKind::Registry);
        let scoop_app = make_entry("app:mpv", "mpv", AppSourceKind::Scoop);

        store
            .upsert_apps(&[vsc.clone(), old_reg, scoop_app.clone()])
            .unwrap();
        store.set_app_hidden("app:vscode", true).unwrap();
        store
            .set_app_aliases("app:vscode", &["my,custom".to_string()])
            .unwrap();

        let report = store
            .reconcile_apps(&[vsc], &[AppSourceKind::Registry])
            .unwrap();
        assert_eq!(report.upserted, 1);
        assert_eq!(report.removed, 1);

        let all = store.list_apps(true).unwrap();
        assert_eq!(all.len(), 2);

        let found_vsc = all.iter().find(|a| a.id == "app:vscode").unwrap();
        assert!(found_vsc.hidden);
        assert_eq!(found_vsc.aliases, vec!["my,custom"]);
        assert_eq!(found_vsc.default_args, vec!["--flag", "a,b\u{1f}c", ""]);

        let found_mpv = all.iter().find(|a| a.id == "app:mpv").unwrap();
        assert_eq!(found_mpv.source, AppSourceKind::Scoop);

        drop(store);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn migrates_legacy_v0_database_to_v2_json_format() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!("pylaios_legacy_{nanos}.db"));

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "
                CREATE TABLE apps (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    pinyin_full TEXT NOT NULL,
                    pinyin_abbr TEXT NOT NULL,
                    exec_path TEXT NOT NULL,
                    aumid TEXT,
                    source TEXT NOT NULL,
                    default_args TEXT NOT NULL,
                    working_dir TEXT,
                    icon_location TEXT,
                    aliases TEXT NOT NULL,
                    hidden INTEGER NOT NULL DEFAULT 0,
                    updated_at INTEGER NOT NULL
                );
                CREATE TABLE open_history (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    ext TEXT NOT NULL,
                    dir_hash TEXT NOT NULL,
                    app_or_profile_id TEXT NOT NULL,
                    timestamp INTEGER NOT NULL
                );
                CREATE INDEX idx_open_history_ext_dir ON open_history (ext, dir_hash);
                ",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO apps VALUES ('app:1', 'Code', 'code', 'c', 'C:\\Code.exe', NULL, 'registry', '-r\u{1f}--new-window', NULL, NULL, 'vsc,code', 0, 1)",
                [],
            )
            .unwrap();
            // 旧版单参数恰好形如 JSON 数组 `[]`，升级后必须保留为 ["[]"] 而非被误判为空数组
            conn.execute(
                "INSERT INTO apps VALUES ('app:2', 'JsonArgApp', 'jsonarg', 'j', 'C:\\J.exe', NULL, 'registry', '[]', NULL, NULL, '', 0, 1)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO apps VALUES ('app:uwp', 'LegacyUwp', 'uwp', 'u', 'uwp.exe', 'pkg!app', 'uwp', '', NULL, NULL, '', 0, 1)",
                [],
            )
            .unwrap();
        }

        let store = StateStore::open(&db_path).unwrap();
        let version: i32 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, CURRENT_SCHEMA_VERSION);

        let apps = store.list_apps(true).unwrap();
        assert_eq!(apps.len(), 2);
        let code = apps.iter().find(|a| a.id == "app:1").unwrap();
        assert_eq!(code.default_args, vec!["-r", "--new-window"]);
        assert_eq!(code.aliases, vec!["vsc", "code"]);
        let japp = apps.iter().find(|a| a.id == "app:2").unwrap();
        assert_eq!(japp.default_args, vec!["[]"]);

        drop(store);
        let _ = std::fs::remove_file(&db_path);
    }

    #[cfg(windows)]
    #[test]
    fn lossless_path_roundtrip_with_unpaired_surrogate() {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;

        let weird = PathBuf::from(OsString::from_wide(&[
            b'C' as u16,
            b':' as u16,
            b'\\' as u16,
            0xD800,
            b'.' as u16,
            b'e' as u16,
            b'x' as u16,
            b'e' as u16,
        ]));
        let encoded = encode_path_lossless(&weird);
        assert!(encoded.starts_with(LOSSLESS_U16_PREFIX));
        let decoded = decode_path_lossless(&encoded).unwrap();
        assert_eq!(decoded, weird);
    }

    #[test]
    fn record_and_prune_open_history() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!("pylaios_hist_{nanos}.db"));

        let mut store = StateStore::open(&db_path).unwrap();
        let now = 1_700_000_000i64;
        store
            .record_open("rs", "hash1", "app:vscode", now - 40 * 86_400)
            .unwrap();
        store
            .record_opens(
                &[
                    ("rs".to_string(), "hash1".to_string()),
                    ("toml".to_string(), "hash2".to_string()),
                ],
                "app:vscode",
                now - 2 * 86_400,
            )
            .unwrap();

        let deleted = store.prune_history(30, now).unwrap();
        assert_eq!(deleted, 1);

        let remaining: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM open_history", [], |r| r.get(0))
            .unwrap();
        assert_eq!(remaining, 2);

        let recent = store.list_recent_history(10).unwrap();
        assert_eq!(recent.len(), 2);

        let err = store.list_recent_history(usize::MAX).unwrap_err();
        assert!(matches!(err, StoreError::InvalidArgument(_)));

        drop(store);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn icon_cache_roundtrip_and_mtime_invalidation() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!("pylaios_icon_{nanos}.db"));

        let mut store = StateStore::open(&db_path).unwrap();
        let icon = CachedIcon {
            width: 2,
            height: 2,
            rgba: vec![255; 16],
        };
        store
            .put_cached_icon(r"C:\Tools\demo.exe", 0, 1000, &icon)
            .unwrap();
        assert_eq!(
            store.get_cached_icon(r"C:\Tools\demo.exe", 0, 1000).unwrap(),
            Some(icon.clone())
        );
        // mtime 变更应未命中
        assert_eq!(
            store.get_cached_icon(r"C:\Tools\demo.exe", 0, 2000).unwrap(),
            None
        );
        // 写入新 mtime 应替换旧缓存
        let icon2 = CachedIcon {
            width: 2,
            height: 2,
            rgba: vec![128; 16],
        };
        store
            .put_cached_icon(r"C:\Tools\demo.exe", 0, 2000, &icon2)
            .unwrap();
        assert_eq!(
            store.get_cached_icon(r"C:\Tools\demo.exe", 0, 1000).unwrap(),
            None
        );
        assert_eq!(
            store.get_cached_icon(r"C:\Tools\demo.exe", 0, 2000).unwrap(),
            Some(icon2)
        );

        drop(store);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn trusted_dir_config_roundtrip_and_hash_mismatch_rejection() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pylaios_trust_dir_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("state.db");

        let store = StateStore::open(&db_path).unwrap();
        assert!(!store.is_dir_config_trusted(&dir, "abc123").unwrap());

        store.trust_dir_config(&dir, "abc123", 1_700_000_000).unwrap();
        assert!(store.is_dir_config_trusted(&dir, "abc123").unwrap());
        // 内容变更导致 SHA-256 变化时必须拒绝信任
        assert!(!store.is_dir_config_trusted(&dir, "def456").unwrap());

        let listed = store.list_trusted_dir_configs().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].config_sha256, "abc123");

        assert!(store.revoke_dir_config(&dir).unwrap());
        assert!(!store.is_dir_config_trusted(&dir, "abc123").unwrap());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manual_app_survives_reconcile_and_can_be_deleted() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!("pylaios_manual_app_{nanos}.db"));
        let mut store = StateStore::open(&db_path).unwrap();

        let manual = make_entry("app:manual_tool", "MyPortableTool", AppSourceKind::Manual);
        let reg = make_entry("app:reg_tool", "RegTool", AppSourceKind::Registry);
        store.upsert_apps(&[manual.clone(), reg]).unwrap();

        // 重新扫描仅覆盖 Registry 来源时，Manual 来源必须完整保留
        let report = store
            .reconcile_apps(&[], &[AppSourceKind::Registry])
            .unwrap();
        assert_eq!(report.removed, 1);

        let apps = store.list_apps(true).unwrap();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].id, manual.id);
        assert_eq!(apps[0].source, AppSourceKind::Manual);

        assert!(store.delete_app(&manual.id).unwrap());
        assert!(store.list_apps(true).unwrap().is_empty());

        drop(store);
        let _ = std::fs::remove_file(&db_path);
    }
}
