use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    YouTube,
    Instagram,
    Facebook,
    Pinterest,
    Twitter,
    TikTok,
    Reddit,
    Other,
}

impl Platform {
    pub fn detect(url: &str) -> Self {
        let lower = url.to_lowercase();
        if lower.contains("youtube.com") || lower.contains("youtu.be") {
            Self::YouTube
        } else if lower.contains("instagram.com") || lower.contains("instagr.am") {
            Self::Instagram
        } else if lower.contains("facebook.com") || lower.contains("fb.watch") || lower.contains("fb.com") {
            Self::Facebook
        } else if lower.contains("pinterest.") || lower.contains("pin.it") {
            Self::Pinterest
        } else if lower.contains("twitter.com") || lower.contains("x.com") || lower.contains("t.co") {
            Self::Twitter
        } else if lower.contains("tiktok.com") {
            Self::TikTok
        } else if lower.contains("reddit.com") || lower.contains("redd.it") {
            Self::Reddit
        } else {
            Self::Other
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Video,
    Audio,
    Image,
}

#[derive(Debug, Deserialize)]
pub struct InfoRequest {
    pub url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaInfo {
    pub title: String,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
    pub uploader: Option<String>,
    pub platform: Platform,
    pub url: String,
    pub qualities: Vec<String>,
    pub has_video: bool,
    pub has_image: bool,
}

#[derive(Debug, Deserialize, Clone)]
pub struct DownloadRequest {
    pub url: String,
    pub kind: MediaKind,
    pub quality: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DownloadStartResponse {
    pub job_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum ProgressEvent {
    Queued,
    Downloading {
        progress: f32,
        speed: Option<String>,
        eta: Option<String>,
    },
    Processing,
    Ready {
        filename: String,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone)]
pub enum JobStatus {
    Queued,
    Downloading {
        progress: f32,
        speed: Option<String>,
        eta: Option<String>,
    },
    Processing,
    Ready {
        filename: String,
        file_path: PathBuf,
    },
    Error {
        message: String,
    },
}

impl JobStatus {
    pub fn to_event(&self) -> ProgressEvent {
        match self {
            Self::Queued => ProgressEvent::Queued,
            Self::Downloading { progress, speed, eta } => ProgressEvent::Downloading {
                progress: *progress,
                speed: speed.clone(),
                eta: eta.clone(),
            },
            Self::Processing => ProgressEvent::Processing,
            Self::Ready { filename, .. } => ProgressEvent::Ready {
                filename: filename.clone(),
            },
            Self::Error { message } => ProgressEvent::Error {
                message: message.clone(),
            },
        }
    }
}

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub ok: bool,
    pub yt_dlp: bool,
    pub ffmpeg: bool,
    pub gallery_dl: bool,
    pub cookies_loaded: bool,
}
