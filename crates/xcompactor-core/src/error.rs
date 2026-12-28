use thiserror::Error;

#[derive(Error, Debug)]
pub enum CompactorError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Image error: {0}")]
    Image(#[from] image::ImageError),

    #[error("JPEG encoding error: {0}")]
    Jpeg(String),

    #[error("PNG optimization error: {0}")]
    Png(String),

    #[error("AVIF encoding error: {0}")]
    Avif(String),

    #[error("WebP encoding error: {0}")]
    WebP(String),

    #[error("PDF error: {0}")]
    Pdf(String),

    #[error("Archive error: {0}")]
    Archive(String),

    #[error("FFmpeg unavailable: {0}")]
    FfmpegUnavailable(String),

    #[error("FFmpeg failed: {0}")]
    FfmpegFailed(String),

    #[error("Unsupported format: {0}")]
    Unsupported(String),

    #[error("Operation cancelled")]
    Cancelled,

    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),
}

pub type Result<T> = std::result::Result<T, CompactorError>;
