use crate::scanner::{DiscoveryOutcome, filters};
use pylaios_core::category::{self, CategoryChange};
use pylaios_core::{AppEntry, AppSourceKind, PylaiosConfig};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use thiserror::Error;

const CURRENT_SCHEMA_VERSION: i32 = 5;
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

/// 校验并解码 `icon_cache` 行，避免批量读取与单条读取出现两套不一致的损坏检测逻辑。
fn decode_cached_icon_row(
    width_i: i64,
    height_i: i64,
    rgba: Vec<u8>,
) -> Result<CachedIcon, StoreError> {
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
    Ok(CachedIcon {
        width,
        height,
        rgba,
    })
}

/// 解析单个应用的图标缓存主键 `(source_key, icon_index, mtime)`。
/// 返回 `Ok(None)` 表示图标源文件不存在；`Err(..)` 为用于批量加载告警的降级原因。
fn resolve_icon_cache_key(app: &AppEntry) -> Result<Option<(String, i32, i64)>, String> {
    use std::io::ErrorKind;
    use std::time::UNIX_EPOCH;

    let (mut src_path, mut icon_index) =
        crate::icon::resolve_icon_source(&app.exec_path, app.icon_location.as_deref());
    let meta = match std::fs::metadata(&src_path) {
        Ok(m) => m,
        Err(err) if err.kind() == ErrorKind::NotFound && src_path != app.exec_path => {
            src_path = app.exec_path.clone();
            icon_index = 0;
            match std::fs::metadata(&src_path) {
                Ok(m) => m,
                Err(err2) if err2.kind() == ErrorKind::NotFound => return Ok(None),
                Err(err2) => {
                    return Err(format!(
                        "读取应用「{}」图标源元数据失败 ({}): {err2}",
                        app.name,
                        src_path.display()
                    ));
                }
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(format!(
                "读取应用「{}」图标源元数据失败 ({}): {err}",
                app.name,
                src_path.display()
            ));
        }
    };
    let modified = meta.modified().map_err(|err| {
        format!(
            "读取应用「{}」图标源修改时间失败 ({}): {err}",
            app.name,
            src_path.display()
        )
    })?;
    let mtime = match modified.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).map_err(|_| {
            format!(
                "应用「{}」图标源修改时间超出范围 ({})",
                app.name,
                src_path.display()
            )
        })?,
        Err(err) => {
            return Err(format!(
                "应用「{}」图标源修改时间早于 UNIX 纪元 ({}): {err}",
                app.name,
                src_path.display()
            ));
        }
    };
    Ok(Some((encode_path_lossless(&src_path), icon_index, mtime)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedDirConfig {
    pub dir_path: PathBuf,
    pub config_sha256: String,
    pub trusted_at: i64,
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(transparent)]
    Config(#[from] pylaios_core::ConfigError),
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
        // journal_mode 是持久化在数据库头中的设置，已启用 WAL 时不再重复执行写权限 PRAGMA，减少多进程打开时的锁竞争。
        let journal_mode: String = conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        if !journal_mode.eq_ignore_ascii_case("wal") {
            let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        }
        // WAL + NORMAL 在保持应用崩溃不损坏数据库的前提下，避免每次提交都强制 fsync，显著降低历史/图标缓存写入延迟。
        conn.execute_batch(
            "
            PRAGMA synchronous = NORMAL;
            PRAGMA temp_store = MEMORY;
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
            migrate_to_latest(&mut conn)?;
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

    /// 同步应用索引（无外部配置的调用方）。生产扫描使用 `reconcile_scan` 保护规则和方案引用。
    /// 对不完整来源只清理已确认为噪音的旧条目。
    pub fn reconcile_apps(
        &mut self,
        apps: &[AppEntry],
        succeeded_sources: &[AppSourceKind],
    ) -> Result<ReconcileReport, StoreError> {
        self.reconcile(
            apps,
            succeeded_sources,
            &HashSet::new(),
            &PylaiosConfig::default(),
        )
    }

    pub fn reconcile_scan(
        &mut self,
        outcome: &DiscoveryOutcome,
        cfg: &PylaiosConfig,
    ) -> Result<ReconcileReport, StoreError> {
        self.reconcile(
            &outcome.apps,
            &outcome.succeeded_sources,
            &outcome.secondary_ids,
            cfg,
        )
    }

    fn reconcile(
        &mut self,
        apps: &[AppEntry],
        succeeded_sources: &[AppSourceKind],
        secondary_ids: &HashSet<String>,
        cfg: &PylaiosConfig,
    ) -> Result<ReconcileReport, StoreError> {
        let new_ids: HashSet<&str> = apps.iter().map(|a| a.id.as_str()).collect();
        // Missing rows from incomplete sources are not stale. Only positive evidence
        // of a rejected executable permits cleanup there, never a read error.
        let stale_ids: Vec<_> = self
            .list_apps(true)?
            .into_iter()
            .filter(|old| {
                old.source != AppSourceKind::Manual
                    && !new_ids.contains(old.id.as_str())
                    && !referenced(cfg, old)
                    && (succeeded_sources.contains(&old.source)
                        || secondary_ids.contains(&old.id)
                        || filters::is_noise(
                            crate::scanner::shim_target(&old.exec_path)
                                .as_ref()
                                .map_or(&old.exec_path, |(p, _)| p),
                        ))
            })
            .map(|old| old.id)
            .collect();
        let tx = self.conn.transaction()?;
        upsert_in_tx(&tx, apps)?;

        let mut removed = 0usize;
        if !stale_ids.is_empty() {
            let mut delete_stmt =
                tx.prepare("DELETE FROM apps WHERE id = ?1 AND source <> 'manual'")?;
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
        self.read_apps(include_hidden, None)
    }

    /// Primary-key lookup for launch requests, including legacy app:app: IDs.
    /// Names and aliases need the entire library to detect ambiguity.
    pub fn launch_candidates(
        &self,
        key: &str,
        include_hidden: bool,
    ) -> Result<Vec<AppEntry>, StoreError> {
        let apps = self.read_apps(include_hidden, Some(key))?;
        if apps.len() == 1 {
            Ok(apps)
        } else {
            self.list_apps(include_hidden)
        }
    }

    fn read_apps(
        &self,
        include_hidden: bool,
        key: Option<&str>,
    ) -> Result<Vec<AppEntry>, StoreError> {
        const SELECT: &str = "SELECT id, name, pinyin_full, pinyin_abbr, exec_path, aumid, source, default_args, working_dir, icon_location, aliases, hidden, updated_at, category, category_manual FROM apps WHERE (?1 OR hidden = 0)";
        // Separate statements let SQLite seek by primary key rather than scan through an OR.
        let suffix = if key.is_some() {
            " AND id IN (?2, ?3)"
        } else {
            " ORDER BY name COLLATE NOCASE"
        };
        let mut stmt = self.conn.prepare(&format!("{SELECT}{suffix}"))?;
        let mut rows = match key {
            Some(key) => stmt.query(params![include_hidden, key, key.strip_prefix("app:")])?,
            None => stmt.query([include_hidden])?,
        };
        let mut apps = Vec::new();
        while let Some(row) = rows.next()? {
            let exec_path_raw: String = row.get(4)?;
            let source_raw: String = row.get(6)?;
            let default_args_raw: String = row.get(7)?;
            let working_dir_raw: Option<String> = row.get(8)?;
            let aliases_raw: String = row.get(10)?;
            let category: String = row.get(13)?;
            apps.push(AppEntry {
                id: row.get(0)?,
                name: row.get(1)?,
                pinyin_full: row.get(2)?,
                pinyin_abbr: row.get(3)?,
                exec_path: decode_path_lossless(&exec_path_raw)?,
                aumid: row.get(5)?,
                source: AppSourceKind::from_db_str(&source_raw)
                    .ok_or(StoreError::InvalidSource(source_raw))?,
                default_args: serde_json::from_str(&default_args_raw)?,
                working_dir: working_dir_raw
                    .as_deref()
                    .map(decode_path_lossless)
                    .transpose()?,
                icon_location: row.get(9)?,
                aliases: serde_json::from_str(&aliases_raw)?,
                hidden: row.get::<_, i64>(11)? != 0,
                updated_at: row.get(12)?,
                category: category::normalize_category(&category),
                category_manual: row.get(14)?,
            });
        }
        Ok(apps)
    }

    /// Stage the SQLite updates first: invalid changes or config write failures
    /// roll back the whole subtree, including hidden and manually added apps.
    pub fn change_category(
        &mut self,
        config_file: &Path,
        change: &CategoryChange,
    ) -> Result<PylaiosConfig, StoreError> {
        let tx = self.conn.transaction()?;
        if !matches!(change, CategoryChange::Add(_)) {
            let mut query = tx.prepare("SELECT DISTINCT category FROM apps")?;
            let categories = query
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            for path in categories {
                let new = change.remap(&path).unwrap_or_else(|| match change {
                    CategoryChange::Delete(branch) if branch.contains('/') => {
                        category::root(branch).into()
                    }
                    _ => category::OTHER.into(),
                });
                if new != path {
                    tx.execute(
                        "UPDATE apps SET category = ?1, category_manual = 1 WHERE category = ?2",
                        params![new, path],
                    )?;
                }
            }
        }
        let prev_raw = std::fs::read_to_string(config_file).ok();
        let cfg = pylaios_core::config::change_category(config_file, change)?;
        match tx.commit() {
            Ok(()) => Ok(cfg),
            Err(err) => {
                // 数据库提交失败时补偿回滚已写入的 TOML 配置，避免两个存储不一致。
                if let Some(raw) = prev_raw {
                    let _ = pylaios_core::config::restore_config_raw(config_file, &raw);
                }
                Err(err.into())
            }
        }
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
        if let Some(app) = self.list_apps(true)?.into_iter().find(|a| a.id == id) {
            let (src_path, icon_index) =
                crate::icon::resolve_icon_source(&app.exec_path, app.icon_location.as_deref());
            let source_key = encode_path_lossless(&src_path);
            let _ = self.conn.execute(
                "DELETE FROM icon_cache WHERE source_key = ?1 AND icon_index = ?2",
                params![source_key, icon_index],
            );
        }
        let affected = self
            .conn
            .execute("DELETE FROM apps WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    /// 重写应用记录主键与历史引用（`exec_path` / `default_args` 变化导致应用 ID 变更时使用），
    /// 并在同一流程中改写配置文件里的规则/方案引用；配置改写失败会回滚数据库事务。
    pub fn rekey_app(
        &mut self,
        config_file: &Path,
        old_id: &str,
        new_id: &str,
        updated: &AppEntry,
    ) -> Result<(), StoreError> {
        let prev_raw = if old_id != new_id {
            std::fs::read_to_string(config_file).ok()
        } else {
            None
        };
        let tx = self.conn.transaction()?;
        {
            let args_json = serde_json::to_string(&updated.default_args)?;
            let aliases_json = serde_json::to_string(&updated.aliases)?;
            let working_dir = updated.working_dir.as_deref().map(encode_path_lossless);
            let changed = tx.execute(
                "UPDATE apps SET id=?1, name=?2, pinyin_full=?3, pinyin_abbr=?4, exec_path=?5, aumid=?6, source=?7, default_args=?8, working_dir=?9, icon_location=?10, aliases=?11, hidden=?12, updated_at=?13, category=?14, category_manual=?15 WHERE id=?16",
                params![
                    new_id,
                    updated.name,
                    updated.pinyin_full,
                    updated.pinyin_abbr,
                    encode_path_lossless(&updated.exec_path),
                    updated.aumid,
                    updated.source.as_str(),
                    args_json,
                    working_dir,
                    updated.icon_location,
                    aliases_json,
                    if updated.hidden { 1i64 } else { 0i64 },
                    updated.updated_at,
                    category::normalize_category(&updated.category),
                    updated.category_manual,
                    old_id,
                ],
            )?;
            if changed != 1 {
                return Err(StoreError::InvalidArgument(
                    "应用已不存在，请刷新应用库".into(),
                ));
            }
            if old_id == new_id {
                tx.commit()?;
                return Ok(());
            }
            tx.execute(
                "UPDATE open_history SET app_or_profile_id = ?1 WHERE app_or_profile_id IN (?2, ?3)",
                params![new_id, old_id, format!("app:{old_id}")],
            )?;
        }
        pylaios_core::config::rename_app_references(config_file, old_id, new_id)?;
        match tx.commit() {
            Ok(()) => Ok(()),
            Err(err) => {
                if let Some(raw) = prev_raw {
                    let _ = pylaios_core::config::restore_config_raw(config_file, &raw);
                }
                Err(err.into())
            }
        }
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
        if keep_days == 0 {
            return Ok(0);
        }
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
        let mut stmt = self.conn.prepare(
            "SELECT dir_hash, app_or_profile_id, timestamp FROM open_history
             WHERE ext = ?1 AND (?1 <> 'url' OR (dir_hash = '') = ?2)
             ORDER BY timestamp DESC, id DESC LIMIT 500",
        )?;
        // Web visits have no directory fingerprint, local .url shortcuts do.
        let rows = stmt.query_map(params![clean_ext, dir_hash.is_empty()], |row| {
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
            // Keep a single score per stored reference. The resolver understands legacy app:app: IDs.
            *scores.entry(app_ref).or_insert(0.0) += delta;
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
        let row = stmt
            .query_row(params![source_key, icon_index, mtime], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            })
            .optional()?;
        row.map(|(width_i, height_i, rgba)| decode_cached_icon_row(width_i, height_i, rgba))
            .transpose()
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

    /// 仅读取已命中的 RGBA 图标缓存（不执行 GDI/Shell 提取、不写数据库）。
    /// 适用于不应触发图标提取或缓存写入的读取操作。
    pub fn load_cached_icons(
        &self,
        apps: &[AppEntry],
    ) -> Result<std::collections::HashMap<String, CachedIcon>, StoreError> {
        let mut select_stmt = self.conn.prepare(
            "SELECT width, height, rgba FROM icon_cache WHERE source_key = ?1 AND icon_index = ?2 AND mtime = ?3",
        )?;
        let mut icons = std::collections::HashMap::new();
        for app in apps {
            let Ok(Some((source_key, icon_index, mtime))) = resolve_icon_cache_key(app) else {
                continue;
            };
            let cached_row = select_stmt
                .query_row(params![&source_key, icon_index, mtime], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, Vec<u8>>(2)?,
                    ))
                })
                .optional()?;
            if let Some((width_i, height_i, rgba)) = cached_row
                && let Ok(cached) = decode_cached_icon_row(width_i, height_i, rgba)
            {
                icons.insert(app.id.clone(), cached);
            }
        }
        Ok(icons)
    }

    /// 批量加载或提取应用图标（SQLite 底层错误向上传播；单应用权限/mtime/损坏缓存/GDI 异常记录结构化告警并优雅降级）。
    /// 复用同一条预编译 SELECT，并把本轮所有新增/清理合并到单个事务提交，避免每个图标一次 fsync。
    pub fn load_or_extract_icons(
        &mut self,
        apps: &[AppEntry],
    ) -> Result<IconLoadOutcome, StoreError> {
        self.load_or_extract_icon_refs(apps)
    }

    /// Batch the requested subset without copying every entry from the shared icon index.
    pub fn load_or_extract_icon_refs<'a>(
        &mut self,
        apps: impl IntoIterator<Item = &'a AppEntry>,
    ) -> Result<IconLoadOutcome, StoreError> {
        let mut outcome = IconLoadOutcome::default();
        let mut pending_writes: Vec<(String, i32, i64, CachedIcon)> = Vec::new();
        let mut damaged_rows: Vec<(String, i32)> = Vec::new();

        {
            let mut select_stmt = self.conn.prepare(
                "SELECT width, height, rgba FROM icon_cache WHERE source_key = ?1 AND icon_index = ?2 AND mtime = ?3",
            )?;
            for app in apps {
                let (source_key, icon_index, mtime) = match resolve_icon_cache_key(app) {
                    Ok(Some(key)) => key,
                    Ok(None) => continue,
                    Err(warning) => {
                        outcome.warnings.push(warning);
                        continue;
                    }
                };

                let cached_row = select_stmt
                    .query_row(params![&source_key, icon_index, mtime], |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, Vec<u8>>(2)?,
                        ))
                    })
                    .optional()?;
                if let Some((width_i, height_i, rgba)) = cached_row {
                    match decode_cached_icon_row(width_i, height_i, rgba) {
                        Ok(cached) => {
                            outcome.icons.insert(app.id.clone(), cached);
                            continue;
                        }
                        Err(StoreError::InvalidArgument(reason)) => {
                            outcome.warnings.push(format!(
                                "应用「{}」图标缓存行已损坏，正在清理重建: {reason}",
                                app.name
                            ));
                            damaged_rows.push((source_key.clone(), icon_index));
                        }
                        Err(err) => return Err(err),
                    }
                }

                match crate::icon::extract_app_icon(&app.exec_path, app.icon_location.as_deref()) {
                    Ok(Some(extracted)) => {
                        let cached = CachedIcon {
                            width: extracted.width,
                            height: extracted.height,
                            rgba: extracted.rgba,
                        };
                        pending_writes.push((source_key, icon_index, mtime, cached.clone()));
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
        }

        if !damaged_rows.is_empty() || !pending_writes.is_empty() {
            let tx = self.conn.transaction()?;
            {
                let mut delete_stmt =
                    tx.prepare("DELETE FROM icon_cache WHERE source_key = ?1 AND icon_index = ?2")?;
                for (source_key, icon_index) in &damaged_rows {
                    delete_stmt.execute(params![source_key, icon_index])?;
                }
                for (source_key, icon_index, _, _) in &pending_writes {
                    delete_stmt.execute(params![source_key, icon_index])?;
                }
                let mut insert_stmt = tx.prepare(
                    "INSERT INTO icon_cache (source_key, icon_index, mtime, width, height, rgba) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )?;
                for (source_key, icon_index, mtime, cached) in &pending_writes {
                    insert_stmt.execute(params![
                        source_key,
                        icon_index,
                        mtime,
                        i64::from(cached.width),
                        i64::from(cached.height),
                        cached.rgba.as_slice(),
                    ])?;
                }
            }
            tx.commit()?;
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
        let mut affected = self.conn.execute(
            "DELETE FROM trusted_dir_configs WHERE dir_path = ?1",
            params![key],
        )?;
        // 目录已被删除/无法规范化时，原始编码可能因大小写、斜杠或 `\\?\` 前缀与存储键不一致，
        // 此时逐条比较规范化路径并删除匹配记录，避免信任记录永久残留。
        if affected == 0 {
            let raw_key = encode_path_lossless(dir_path);
            affected = self.conn.execute(
                "DELETE FROM trusted_dir_configs WHERE dir_path = ?1",
                params![raw_key],
            )?;
        }
        if affected == 0 {
            let target = Self::normalize_path_for_compare(dir_path);
            let mut stmt = self
                .conn
                .prepare("SELECT dir_path FROM trusted_dir_configs")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            let mut matched = Vec::new();
            for row in rows {
                let stored = row?;
                let stored_path =
                    decode_path_lossless(&stored).unwrap_or_else(|_| PathBuf::from(&stored));
                if Self::normalize_path_for_compare(&stored_path) == target {
                    matched.push(stored);
                }
            }
            drop(stmt);
            for stored in matched {
                affected += self.conn.execute(
                    "DELETE FROM trusted_dir_configs WHERE dir_path = ?1",
                    params![stored],
                )?;
            }
        }
        Ok(affected > 0)
    }

    fn normalize_path_for_compare(path: &Path) -> String {
        // 目录可能已被删除：对最长的仍存在祖先做 canonicalize（展开 8.3 短名/规范化盘符），再把剩余分量拼回，
        // 这样短路径（如 `XINGLI~1`）与信任时记录的长路径也能匹配。
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        };
        let mut tail: Vec<std::ffi::OsString> = Vec::new();
        let mut cur: &Path = &abs;
        let mut base: Option<PathBuf> = None;
        loop {
            if let Ok(canonical) = std::fs::canonicalize(cur) {
                base = Some(canonical);
                break;
            }
            let Some(name) = cur.file_name() else {
                break;
            };
            tail.push(name.to_os_string());
            let Some(parent) = cur.parent() else {
                break;
            };
            cur = parent;
        }
        let resolved = if let Some(mut base) = base {
            for part in tail.iter().rev() {
                base.push(part);
            }
            base
        } else {
            abs
        };
        let raw = resolved.to_string_lossy().replace('/', "\\");
        let trimmed = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        let lower = trimmed.trim_end_matches('\\').to_ascii_lowercase();
        if lower.len() == 2 && lower.ends_with(':') {
            format!("{lower}\\")
        } else {
            lower
        }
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

fn referenced(cfg: &PylaiosConfig, app: &AppEntry) -> bool {
    let refers = |spec: &str| {
        let spec = spec.trim();
        if let Some(cat) = spec.strip_prefix("category:") {
            return !app.hidden
                && category::parse_category(cat)
                    .is_some_and(|c| category::contains(&c, &app.category));
        }
        !spec.starts_with("profile:") && (app.matches_id(spec) || app.matches_name(spec))
    };
    cfg.profiles.values().any(|p| refers(&p.app_id))
        || cfg
            .rules
            .iter()
            .flat_map(|r| r.target.iter().chain(&r.candidates))
            .chain(
                cfg.url_rules
                    .iter()
                    .flat_map(|r| r.target.iter().chain(&r.candidates)),
            )
            .any(|s| refers(s))
}

fn migrate_to_latest(conn: &mut Connection) -> Result<(), StoreError> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    // Another process can migrate while this connection is waiting on the writer lock.
    let from_version = tx.query_row("PRAGMA user_version", [], |row| row.get::<_, i32>(0))?;
    if from_version >= CURRENT_SCHEMA_VERSION {
        return Ok(());
    }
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

    if from_version < 4 {
        tx.execute_batch(
            "ALTER TABLE apps ADD COLUMN category TEXT NOT NULL DEFAULT '其他';
                          ALTER TABLE apps ADD COLUMN category_manual INTEGER NOT NULL DEFAULT 0;",
        )?;
        let mut query = tx.prepare("SELECT id, name, exec_path FROM apps")?;
        let mut update = tx.prepare("UPDATE apps SET category = ?1 WHERE id = ?2")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            let path = decode_path_lossless(&row.get::<_, String>(2)?)?;
            let cat = category::infer_category(&name, &path, &filters::supported_types(&path));
            update.execute(params![cat, row.get::<_, String>(0)?])?;
        }
    }

    if from_version < 5 {
        // Schema v5：规范化历史扩展名并建立贴合实际查询模式的索引：
        // - 按扩展名查 Frecency（等值 + 时间倒序）不再包 lower()/ltrim() 导致索引失效；
        // - 最近历史列表与过期清理按 timestamp 索引直接读取，避免全表扫描与临时排序。
        tx.execute_batch(
            "UPDATE open_history
                SET ext = lower(ltrim(ext, '.'))
              WHERE ext <> lower(ltrim(ext, '.'));
             DROP INDEX IF EXISTS idx_open_history_ext_dir;
             DROP INDEX IF EXISTS idx_open_history_ext_dir_ts;
             CREATE INDEX IF NOT EXISTS idx_open_history_ext_ts
                ON open_history (ext, timestamp DESC);
             CREATE INDEX IF NOT EXISTS idx_open_history_ts_id
                ON open_history (timestamp DESC, id DESC);",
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
            default_args, working_dir, icon_location, aliases, hidden, updated_at, category, category_manual
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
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
            aliases = CASE WHEN excluded.category_manual OR apps.aliases = '[]' OR apps.aliases = '' THEN excluded.aliases ELSE apps.aliases END,
            category = CASE WHEN apps.category_manual AND NOT excluded.category_manual THEN apps.category ELSE excluded.category END,
            category_manual = apps.category_manual OR excluded.category_manual,
            updated_at = excluded.updated_at
        WHERE apps.source <> 'manual' OR excluded.source = 'manual'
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
            category::normalize_category(&app.category),
            app.category_manual,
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
            default_args: vec![
                "--flag".to_string(),
                "a,b\u{1f}c".to_string(),
                "".to_string(),
            ],
            working_dir: None,
            icon_location: None,
            aliases: vec!["alias,1".to_string(), "alias \"2\"".to_string()],
            hidden: false,
            category: category::OTHER.into(),
            category_manual: false,
            updated_at: 100,
        }
    }

    #[test]
    fn rescan_keeps_manual_categories_sources_and_referenced_noise() {
        let mut store = StateStore::open(Path::new(":memory:")).unwrap();
        let mut pinned = make_entry("app:main", "Main", AppSourceKind::Registry);
        let auto = pinned.clone();
        pinned.category = "代码与文本/编辑器".into();
        pinned.category_manual = true;
        let manual = make_entry("app:m", "helper", AppSourceKind::Manual);
        let mut collision = manual.clone();
        collision.source = AppSourceKind::StartMenu;
        store
            .upsert_apps(&[
                pinned,
                manual,
                make_entry("app:p", "ahelper", AppSourceKind::Registry),
                make_entry("app:u", "bhelper", AppSourceKind::Registry),
                make_entry("app:f", "chelpER", AppSourceKind::Registry),
                make_entry("app:stale", "unins000", AppSourceKind::Registry),
                make_entry("app:partial", "updater", AppSourceKind::StartMenu),
                make_entry("app:valid", "Normal", AppSourceKind::StartMenu),
            ])
            .unwrap();
        let path = std::env::temp_dir().join(format!("pylaios_refs_{}.toml", std::process::id()));
        std::fs::write(&path, "[profiles.dev]\napp_id='app:p'\nlabel='p'\n[[url_rules]]\nname='url'\naction='filter_picker'\ncandidates=['app:app:u']\n[[rules]]\nname='file'\naction='open'\ntarget='app:f'").unwrap();
        let cfg = pylaios_core::load_or_create_config(&path).unwrap();
        let report = store
            .reconcile(
                &[auto, collision],
                &[AppSourceKind::Registry],
                &HashSet::new(),
                &cfg,
            )
            .unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(report.removed, 2);
        let apps = store.list_apps(true).unwrap();
        assert_eq!(
            apps.iter().find(|a| a.id == "app:m").unwrap().source,
            AppSourceKind::Manual
        );
        assert_eq!(
            apps.iter().find(|a| a.id == "app:main").unwrap().category,
            "代码与文本/编辑器"
        );
        assert!(
            apps.iter()
                .all(|a| !matches!(a.id.as_str(), "app:stale" | "app:partial"))
        );
    }

    #[test]
    fn delete_branch_falls_back_to_parent_then_other() {
        let mut store = StateStore::open(Path::new(":memory:")).unwrap();
        let dir = std::env::temp_dir().join(format!("pylaios_branch_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut a = make_entry("a", "test", AppSourceKind::Manual);
        a.category = "工作/项目".into();
        store.upsert_apps(&[a]).unwrap();
        store
            .change_category(&path, &CategoryChange::Add("工作/项目".into()))
            .unwrap();
        for (del, expected) in [("工作/项目", "工作"), ("工作", "其他")] {
            store
                .change_category(&path, &CategoryChange::Delete(del.into()))
                .unwrap();
            assert_eq!(store.list_apps(true).unwrap()[0].category, expected);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn deleting_parent_does_not_leave_children_in_a_removed_category() {
        let mut store = StateStore::open(Path::new(":memory:")).unwrap();
        let dir = std::env::temp_dir().join(format!("pylaios_subtree_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut a = make_entry("id", "Test", AppSourceKind::Manual);
        a.category = "工作/开发".into();
        a.hidden = true;
        store.upsert_apps(&[a]).unwrap();
        store
            .change_category(&path, &CategoryChange::Add("工作/开发".into()))
            .unwrap();
        store
            .change_category(
                &path,
                &CategoryChange::Rename {
                    from: "工作".into(),
                    to: "日常".into(),
                },
            )
            .unwrap();
        assert_eq!(store.list_apps(true).unwrap()[0].category, "日常/开发");
        let cfg = store
            .change_category(&path, &CategoryChange::Delete("日常".into()))
            .unwrap();
        assert!(cfg.custom_categories.is_empty());
        assert_eq!(store.list_apps(true).unwrap()[0].category, category::OTHER);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn partial_rescan_removes_old_console_but_not_manual_console() {
        let mut store = StateStore::open(Path::new(":memory:")).unwrap();
        let mut auto = make_entry("auto", "CLI", AppSourceKind::Scoop);
        auto.exec_path = std::env::current_exe().unwrap();
        let manual = AppEntry {
            id: "manual".into(),
            source: AppSourceKind::Manual,
            ..auto.clone()
        };
        store.upsert_apps(&[auto, manual.clone()]).unwrap();
        let report = store.reconcile_apps(&[], &[]).unwrap();
        assert_eq!(report.removed, 1);
        assert_eq!(store.list_apps(true).unwrap(), [manual]);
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
        assert!(!code.category.is_empty());
        assert!(!code.category_manual);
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

        assert_eq!(store.prune_history(0, now).unwrap(), 0);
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
            store
                .get_cached_icon(r"C:\Tools\demo.exe", 0, 1000)
                .unwrap(),
            Some(icon.clone())
        );
        // mtime 变更应未命中
        assert_eq!(
            store
                .get_cached_icon(r"C:\Tools\demo.exe", 0, 2000)
                .unwrap(),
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
            store
                .get_cached_icon(r"C:\Tools\demo.exe", 0, 1000)
                .unwrap(),
            None
        );
        assert_eq!(
            store
                .get_cached_icon(r"C:\Tools\demo.exe", 0, 2000)
                .unwrap(),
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

        store
            .trust_dir_config(&dir, "abc123", 1_700_000_000)
            .unwrap();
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
    fn revoke_dir_config_matches_deleted_directory_with_different_path_spelling() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("pylaios_revoke_deleted_{nanos}"));
        let project = root.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let db_path = root.join("state.db");
        let store = StateStore::open(&db_path).unwrap();
        store
            .trust_dir_config(&project, "abc123", 1_700_000_000)
            .unwrap();

        // 删除项目目录后，用大小写/末尾斜杠不同的路径撤销信任也必须成功
        std::fs::remove_dir_all(&project).unwrap();
        let different_spelling = PathBuf::from(
            project
                .to_string_lossy()
                .replace('/', "\\")
                .to_ascii_uppercase(),
        );
        assert!(store.revoke_dir_config(&different_spelling).unwrap());
        assert!(store.list_trusted_dir_configs().unwrap().is_empty());

        drop(store);
        let _ = std::fs::remove_dir_all(&root);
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

    #[test]
    fn history_separates_shortcuts_web_and_extensionless_entries() {
        let store = StateStore::open(Path::new(":memory:")).unwrap();
        let now = 1_700_000_000;
        store.record_open("url", "", "app:web", now).unwrap();
        store.record_open("url", "dir", "app:file", now).unwrap();
        store.record_open("", "dir", "app:bare", now).unwrap();
        for (ext, dir, id) in [
            ("url", "", "app:web"),
            ("url", "dir", "app:file"),
            ("", "dir", "app:bare"),
        ] {
            let scores = store.query_ext_frecency(ext, dir, now).unwrap();
            assert_eq!(scores.len(), 1);
            assert!(scores.contains_key(id));
        }
    }

    #[test]
    fn editing_a_removed_app_does_not_recreate_or_retarget_it() {
        let mut store = StateStore::open(Path::new(":memory:")).unwrap();
        let updated = make_entry("app:new", "Edited", AppSourceKind::Manual);
        for old in ["app:new", "app:old"] {
            assert!(
                store
                    .rekey_app(Path::new("unused"), old, &updated.id, &updated)
                    .is_err()
            );
        }
        assert!(store.list_apps(true).unwrap().is_empty());
    }

    #[test]
    fn frecency_query_normalizes_ext_case_and_leading_dot() {
        let store = StateStore::open(Path::new(":memory:")).unwrap();
        let now = 1_700_000_000i64;
        store.record_open("d", "hash1", "app:test", now).unwrap();
        let scores = store.query_ext_frecency(".D", "hash1", now).unwrap();
        assert!(scores.get("app:test").copied().unwrap_or(0.0) > 0.0);
        assert!(
            store
                .query_ext_frecency("txt", "hash1", now)
                .unwrap()
                .is_empty()
        );
    }

    #[cfg(windows)]
    #[test]
    fn batch_load_icons_writes_cache_once_and_reuses_it() {
        use std::time::UNIX_EPOCH;

        let notepad = PathBuf::from(r"C:\Windows\System32\notepad.exe");
        if !notepad.is_file() {
            return;
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!("pylaios_batch_icon_{nanos}.db"));
        let mut store = StateStore::open(&db_path).unwrap();
        let mut app = make_entry("app:notepad", "Notepad", AppSourceKind::Registry);
        app.exec_path = notepad;

        let first = store
            .load_or_extract_icons(std::slice::from_ref(&app))
            .unwrap();
        let icon = first.icons.get(&app.id).expect("notepad 图标应成功提取");
        assert!(icon.width >= 16 && icon.height >= 16);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
        let cache_rows: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM icon_cache", [], |row| row.get(0))
            .unwrap();
        assert_eq!(cache_rows, 1);

        // 只读预取应直接命中缓存且不新增数据库行（供冷启动首帧使用）。
        let prefetched = store.load_cached_icons(std::slice::from_ref(&app)).unwrap();
        assert_eq!(prefetched.get(&app.id), Some(icon));
        let cache_rows_after_prefetch: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM icon_cache", [], |row| row.get(0))
            .unwrap();
        assert_eq!(cache_rows_after_prefetch, 1);

        // 第二次调用应直接命中刚批量写入的缓存行，不重复插入。
        let second = store
            .load_or_extract_icons(std::slice::from_ref(&app))
            .unwrap();
        assert_eq!(second.icons.get(&app.id), Some(icon));
        let cache_rows_after: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM icon_cache", [], |row| row.get(0))
            .unwrap();
        assert_eq!(cache_rows_after, 1);

        drop(store);
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("db-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("db-shm"));
    }
}
