pub mod config;
pub mod i18n;
pub mod paths;

pub use config::{
    all_known_input_groups, default_presets, extra_pack_presets, AppConfig, AudioCodec,
    BatchCompatibility, EncodingSpeed, EngineKind, ExtraPackId, OutputFormat,
    PostConversionAction, PreferredGpuVendor, Preset, Rotation, VideoCodec,
};
pub use i18n::{detect_system_language_tag, AppLanguage, ResolvedLanguage};
pub use paths::AppPaths;
