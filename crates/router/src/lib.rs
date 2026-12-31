mod candidates;
pub mod context;
pub mod diagnostics;
mod web;

pub use candidates::expand_candidates;
pub use diagnostics::{
    DiagnosticSeverity, RuleDiagnostic, diagnose_file_rules, diagnose_url_rules,
};
pub use web::{evaluate_url_rules, is_web_url, trace_url_rules, web_host};
pub mod dir_config;
pub mod eval;

pub use context::{
    EnrichError, EnrichOptions, ModifierState, RequestContext, enrich_request,
    parse_zone_identifier,
};
pub use dir_config::{
    DIR_CONFIG_FILENAME, DirOpenWithConfig, DiscoveredDirConfig, MAX_DIR_CONFIG_BYTES,
    find_nearest_dir_config, parse_trusted_dir_config, read_dir_config_in,
};
pub use eval::{
    RouteDecision, RouterError, evaluate_rules, format_decision_summary, parse_size_threshold,
    trace_file_rules,
};
