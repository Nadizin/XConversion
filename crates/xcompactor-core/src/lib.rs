pub mod archive_engine;
pub mod batch;
pub mod detect;
pub mod document_engine;
pub mod error;
pub mod ffmpeg;
pub mod image_engine;
pub mod pdf_engine;
pub mod presets;
pub mod types;

pub use batch::{run_batch, BatchCallbacks, BatchCancelHandle};
pub use detect::{detect_category, inspect_file};
pub use error::{CompactorError, Result};
pub use ffmpeg::{detect_capabilities, set_custom_ffmpeg_path};
pub use presets::config_for_preset;
pub use types::*;
