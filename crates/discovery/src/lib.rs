pub mod db;
pub mod icon;
pub mod scanner;
pub mod search;
pub mod watcher;

pub use db::{
    CachedIcon, HistoryRow, IconLoadOutcome, ReconcileReport, StateStore, StoreError,
    TrustedDirConfig,
};
pub use icon::{
    ExtractedIcon, IconError, MAX_ICON_DIMENSION, extract_app_icon, resolve_icon_source,
};
pub use scanner::{
    AppSource, DiscoveryOutcome, ScanError, SourceScanResult, compute_app_id,
    dedup_apps_by_exec_path, discover_all, parse_scoop_shim, parse_windows_args,
};
pub use search::{SearchHit, build_pinyin_keys, fuzzy_search_apps};
pub use watcher::{AppDirWatcher, DEFAULT_WATCH_DEBOUNCE, WatchError, collect_watch_dirs};
