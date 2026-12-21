pub mod config;
pub mod model;
pub mod template;

pub use config::{
    ConfigError, GeneralSettingsPatch, StoragePaths, append_routing_rule, append_url_rule,
    delete_launch_profile, delete_routing_rule, delete_url_rule, duplicate_routing_rule,
    load_or_create_config, move_routing_rule, patch_general_settings, patch_general_settings_ext,
    save_discovery_config, save_launch_profile, save_modifiers_config, set_routing_rule_enabled,
    set_url_rule_enabled, update_routing_rule, update_url_rule,
};
pub use model::*;
pub use template::{
    TemplateError, find_git_root, render_args, render_single_token, to_posix_path, to_wsl_path,
};
