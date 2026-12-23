mod extractor;
mod models;

use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderValue, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use extractor::{check_health, fetch_info, run_download, JobEntry, JobMap};
use futures_util::stream::Stream;
use models::{
    DownloadRequest, DownloadStartResponse, HealthResponse, InfoRequest, JobStatus, MediaInfo,
    ProgressEvent,
};
use rust_embed::Embed;
use std::{
    collections::HashMap,
    convert::Infallible,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{broadcast, RwLock};
use tokio_stream::{wrappers::BroadcastStream, StreamExt};
use tower_http::cors::CorsLayer;
use uuid::Uuid;

#[derive(Embed)]
#[folder = "frontend/dist"]
struct Assets;

#[derive(Clone)]
struct AppState {
    jobs: JobMap,
    temp_root: PathBuf,
}

#[tokio::main]
async fn main() {
    let temp_root = std::env::temp_dir().join("anylink");
    let _ = tokio::fs::create_dir_all(&temp_root).await;

    let cookies_path = temp_root.join("cookies.txt");
    if let Ok(b64) = std::env::var("YTDLP_COOKIES_B64") {
        let cleaned: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
        if !cleaned.is_empty() {
            use base64::Engine;
            match base64::engine::general_purpose::STANDARD.decode(&cleaned) {
                Ok(bytes) => {
                    if let Err(e) = tokio::fs::write(&cookies_path, bytes).await {
                        eprintln!("Warning: failed to write YTDLP_COOKIES_B64: {e}");
                    } else {
                        println!("Loaded YTDLP_COOKIES_B64 into {}", cookies_path.display());
                    }
                }
                Err(e) => eprintln!("Warning: invalid base64 in YTDLP_COOKIES_B64: {e}"),
            }
        }
    } else if let Ok(cookies_content) = std::env::var("YTDLP_COOKIES") {
        if !cookies_content.trim().is_empty() {
            let mut normalized = cookies_content.replace("\r\n", "\n");
            if !normalized.contains('\n') && normalized.contains("\\n") {
                normalized = normalized.replace("\\n", "\n");
            }
            if !normalized.starts_with("# Netscape HTTP Cookie File")
                && !normalized.starts_with("# HTTP Cookie File")
            {
                normalized = format!("# Netscape HTTP Cookie File\n{normalized}");
            }
            if let Err(e) = tokio::fs::write(&cookies_path, normalized).await {
                eprintln!("Warning: failed to write YTDLP_COOKIES: {e}");
            } else {
                println!("Loaded YTDLP_COOKIES into {}", cookies_path.display());
            }
        }
    }

    let state = AppState {
        jobs: Arc::new(RwLock::new(HashMap::new())),
        temp_root,
    };

    // Periodic cleanup of stale temp directories (> 30 min old)
    let cleanup_jobs = state.jobs.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(300));
        loop {
            interval.tick().await;
            let cutoff = Duration::from_secs(1800);
            let mut to_remove = Vec::new();
            {
                let map = cleanup_jobs.read().await;
                for (id, entry) in map.iter() {
                    if entry.created_at.elapsed() > cutoff {
                        to_remove.push((id.clone(), entry.job_dir.clone()));
                    }
                }
            }
            if !to_remove.is_empty() {
                let mut map = cleanup_jobs.write().await;
                for (id, dir) in to_remove {
                    map.remove(&id);
                    let _ = tokio::fs::remove_dir_all(dir).await;
                }
            }
        }
    });

    let app = Router::new()
        .route("/api/health", get(health_handler))
        .route("/api/info", post(info_handler))
        .route("/api/download", post(download_handler))
        .route("/api/jobs/{id}/events", get(events_handler))
        .route("/api/jobs/{id}/file", get(file_handler))
        .fallback(static_handler)
        .layer(CorsLayer::permissive())
        .with_state(state);

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3000);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    println!("AnyLink running at http://{addr}");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .unwrap_or_else(|e| panic!("failed to bind port {port}: {e}"));
    axum::serve(listener, app).await.expect("server error");
}

async fn health_handler() -> Json<HealthResponse> {
    Json(check_health().await)
}

async fn info_handler(
    Json(payload): Json<InfoRequest>,
) -> Result<Json<MediaInfo>, (StatusCode, String)> {
    fetch_info(&payload.url)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn download_handler(
    State(state): State<AppState>,
    Json(payload): Json<DownloadRequest>,
) -> Result<Json<DownloadStartResponse>, (StatusCode, String)> {
    extractor::validate_url(&payload.url).map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    let job_id = Uuid::new_v4().to_string();
    let job_dir = state.temp_root.join(&job_id);
    let (tx, _) = broadcast::channel::<ProgressEvent>(32);

    {
        let mut map = state.jobs.write().await;
        map.insert(
            job_id.clone(),
            JobEntry {
                status: JobStatus::Queued,
                tx,
                created_at: Instant::now(),
                job_dir: job_dir.clone(),
            },
        );
    }

    let jobs = state.jobs.clone();
    let id_clone = job_id.clone();
    tokio::spawn(async move {
        run_download(id_clone, payload, jobs, job_dir).await;
    });

    Ok(Json(DownloadStartResponse { job_id }))
}

async fn events_handler(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    let (initial_event, rx) = {
        let map = state.jobs.read().await;
        let entry = map.get(&id).ok_or(StatusCode::NOT_FOUND)?;
        (entry.status.to_event(), entry.tx.subscribe())
    };

    let initial_stream = tokio_stream::once(Ok(Event::default()
        .data(serde_json::to_string(&initial_event).unwrap_or_default())));

    let updates_stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(ev) => {
            let json = serde_json::to_string(&ev).unwrap_or_default();
            Some(Ok(Event::default().data(json)))
        }
        Err(_) => None,
    });

    Ok(Sse::new(initial_stream.chain(updates_stream)).keep_alive(KeepAlive::default()))
}

async fn file_handler(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, (StatusCode, String)> {
    let (filename, file_path, job_dir) = {
        let map = state.jobs.read().await;
        let entry = map
            .get(&id)
            .ok_or((StatusCode::NOT_FOUND, "Job not found".to_string()))?;
        match &entry.status {
            JobStatus::Ready {
                filename,
                file_path,
            } => (filename.clone(), file_path.clone(), entry.job_dir.clone()),
            _ => {
                return Err((
                    StatusCode::CONFLICT,
                    "File is not ready for download yet.".to_string(),
                ))
            }
        }
    };

    let bytes = tokio::fs::read(&file_path)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Read error: {e}")))?;

    // Clean up temp directory in background after reading into memory
    let jobs = state.jobs.clone();
    tokio::spawn(async move {
        let mut map = jobs.write().await;
        map.remove(&id);
        let _ = tokio::fs::remove_dir_all(job_dir).await;
    });

    let mime = mime_guess::from_path(&filename)
        .first_or_octet_stream()
        .to_string();

    let safe_filename = filename.replace('"', "_");
    let disposition = format!("attachment; filename=\"{safe_filename}\"");

    let mut response = Response::new(Body::from(bytes));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&mime).unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
    );
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).unwrap_or_else(|_| HeaderValue::from_static("attachment")),
    );
    Ok(response)
}

async fn static_handler(uri: axum::http::Uri) -> impl IntoResponse {
    let path = uri.path().trim_start_matches('/');
    let target = if path.is_empty() { "index.html" } else { path };

    if let Some(content) = Assets::get(target) {
        let mime = mime_guess::from_path(target).first_or_octet_stream();
        return (
            [(header::CONTENT_TYPE, mime.as_ref().to_string())],
            content.data.into_owned(),
        )
            .into_response();
    }

    if let Some(index) = Assets::get("index.html") {
        return (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string())],
            index.data.into_owned(),
        )
            .into_response();
    }

    (
        StatusCode::NOT_FOUND,
        "Frontend not built yet. Run `npm run build` in frontend/.",
    )
        .into_response()
}
