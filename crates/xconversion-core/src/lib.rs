pub use xconversion_config::{config, i18n, paths};
pub mod converter;
pub mod engine;
pub mod extra_converters;
pub mod extras;
pub mod gpu;
pub mod image_converter;
pub mod integration;
pub mod probe;

pub use converter::{
    ConversionBackend, ConversionEvent, ConversionJob, ConversionManager, ConversionResult,
    ProgressMetrics,
};
pub use engine::{DownloadProgress, EngineManager, EngineStatus};
pub use extras::{ExtraPackStatus, ExtrasManager};
pub use gpu::{DetectedGpu, GpuCapabilities, GpuVendor, HardwareEncoder};
pub use integration::{IntegrationStatus, OsIntegration};
pub use probe::{MediaInfo, StreamInfo};
pub use xconversion_config::{
    all_known_input_groups, default_presets, detect_system_language_tag, extra_pack_presets,
    AppConfig, AppLanguage, AppPaths, AudioCodec, BatchCompatibility, EncodingSpeed, EngineKind,
    ExtraPackId, OutputFormat, PostConversionAction, PreferredGpuVendor, Preset, ResolvedLanguage,
    Rotation, VideoCodec,
};
