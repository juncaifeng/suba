//! HTTP surface for suba. The CLI and the Rune UI speak only this API.

use std::convert::Infallible;
use std::path::Path as FsPath;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures::Stream;
use futures::StreamExt;
use serde::Deserialize;
use serde_json::json;
use tokio_stream::wrappers::BroadcastStream;
use tower_http::compression::CompressionLayer;
use tower_http::trace::TraceLayer;

use suba_core::model::*;
use suba_core::{market, ops, recipe, Core};

#[derive(Clone)]
pub struct AppState {
    pub core: Arc<Core>,
    pub token: Arc<String>,
}

type ApiResult<T> = Result<T, ApiError>;

pub struct ApiError(anyhow::Error);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = if self.0.to_string().contains("not found") {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        (status, Json(json!({ "error": self.0.to_string() }))).into_response()
    }
}

impl<E> From<E> for ApiError
where
    E: Into<anyhow::Error>,
{
    fn from(err: E) -> Self {
        Self(err.into())
    }
}

pub fn load_token(data_dir: &FsPath) -> anyhow::Result<String> {
    let path = data_dir.join("token");
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let existing = existing.trim().to_string();
        if existing.len() >= 16 {
            return Ok(existing);
        }
    }
    let mut buf = [0u8; 32];
    getrandom::getrandom(&mut buf).map_err(|e| anyhow::anyhow!("getrandom: {e}"))?;
    let token: String = buf.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::write(&path, &token)?;
    Ok(token)
}

pub async fn serve(core: Arc<Core>, addr: &str) -> anyhow::Result<()> {
    let token = Arc::new(load_token(&core.data_dir)?);
    let app = router(core.clone(), token.clone());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let local = listener.local_addr()?;
    println!("suba listening on http://{local}");
    println!("token file: {}", core.data_dir.join("token").display());
    axum::serve(listener, app).await?;
    Ok(())
}

pub fn router(core: Arc<Core>, token: Arc<String>) -> Router {
    let state = AppState { core, token };
    let protected = Router::new()
        .route("/feeds", get(list_feeds).post(create_feed))
        .route(
            "/feeds/{id}",
            get(get_feed).patch(patch_feed).delete(delete_feed),
        )
        .route("/feeds/{id}/refresh", post(refresh_feed))
        .route("/feeds/{id}/read", post(mark_feed_read))
        .route("/folders", get(list_folders).post(create_folder))
        .route("/folders/{id}", delete(delete_folder))
        .route("/items", get(list_items))
        .route("/items/{id}", get(get_item).patch(patch_item))
        .route("/items/{id}/fulltext", post(fetch_fulltext))
        .route("/search", get(search))
        .route("/opml", get(export_opml).post(import_opml))
        .route("/presets", get(list_presets))
        .route("/presets/{id}", post(install_preset))
        .route("/recipes", get(list_recipes))
        .route("/recipes/{id}", delete(remove_recipe))
        .route("/market", get(list_market))
        .route("/market/install/{id}", post(install_recipe))
        .route("/discover", post(discover))
        .route("/stats", get(stats))
        .route("/events", get(events))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_auth));

    Router::new()
        .route("/", get(root))
        .route("/health", get(health))
        .nest("/api/v1", protected)
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn require_auth(
    State(state): State<AppState>,
    headers: HeaderMap,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    let provided = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    if provided == state.token.as_str() {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "missing or invalid bearer token" })),
        )
            .into_response()
    }
}

async fn root() -> Json<serde_json::Value> {
    Json(json!({
        "name": "suba",
        "version": env!("CARGO_PKG_VERSION"),
        "api": "/api/v1",
    }))
}

async fn health() -> Json<serde_json::Value> {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

// ------------------------------------------------------------------- feeds

async fn list_feeds(State(state): State<AppState>) -> ApiResult<Json<Vec<Feed>>> {
    Ok(Json(state.core.store.list_feeds()?))
}

async fn create_feed(
    State(state): State<AppState>,
    Json(body): Json<NewFeed>,
) -> ApiResult<Json<Feed>> {
    let feed = ops::add_url(
        &state.core,
        &body.url,
        body.folder.as_deref(),
        body.recipe_id.as_deref(),
        body.title.as_deref(),
    )
    .await?;
    Ok(Json(feed))
}

async fn get_feed(State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<Json<Feed>> {
    Ok(Json(state.core.store.get_feed(id)?))
}

async fn patch_feed(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<FeedPatch>,
) -> ApiResult<Json<Feed>> {
    state.core.store.update_feed(id, &body)?;
    Ok(Json(state.core.store.get_feed(id)?))
}

async fn delete_feed(State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    state.core.store.delete_feed(id)?;
    let _ = state.core.events.send(suba_core::Event::FeedsChanged);
    Ok(StatusCode::NO_CONTENT)
}

async fn refresh_feed(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<serde_json::Value>> {
    let inserted = ops::refresh_feed(&state.core, id).await?;
    Ok(Json(json!({ "inserted": inserted })))
}

async fn mark_feed_read(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<serde_json::Value>> {
    let marked = state.core.store.mark_feed_read(id)?;
    Ok(Json(json!({ "marked": marked })))
}

// ----------------------------------------------------------------- folders

async fn list_folders(State(state): State<AppState>) -> ApiResult<Json<Vec<Folder>>> {
    Ok(Json(state.core.store.list_folders()?))
}

#[derive(Deserialize)]
struct FolderBody {
    name: String,
}

async fn create_folder(
    State(state): State<AppState>,
    Json(body): Json<FolderBody>,
) -> ApiResult<Json<Folder>> {
    let id = state.core.store.add_folder(&body.name)?;
    let folder = state
        .core
        .store
        .list_folders()?
        .into_iter()
        .find(|f| f.id == id)
        .ok_or_else(|| anyhow::anyhow!("folder not found"))?;
    Ok(Json(folder))
}

async fn delete_folder(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    state.core.store.delete_folder(id)?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------- items

async fn list_items(
    State(state): State<AppState>,
    Query(filter): Query<ItemFilter>,
) -> ApiResult<Json<Vec<Item>>> {
    Ok(Json(state.core.store.list_items(&filter)?))
}

async fn list_presets(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<suba_core::preset::Preset>>> {
    Ok(Json(suba_core::preset::load_all(&state.core.presets_dir())?))
}

async fn install_preset(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<ops::PresetInstall>> {
    Ok(Json(ops::install_preset(&state.core, &id).await?))
}

async fn fetch_fulltext(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Item>> {
    Ok(Json(ops::fetch_fulltext(&state.core, id).await?))
}

async fn get_item(State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<Json<Item>> {
    Ok(Json(state.core.store.get_item(id)?))
}

async fn patch_item(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ItemPatch>,
) -> ApiResult<Json<Item>> {
    state.core.store.patch_item(id, &body)?;
    let _ = state.core.events.send(suba_core::Event::ItemUpdated { item_id: id });
    Ok(Json(state.core.store.get_item(id)?))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    #[serde(default)]
    limit: Option<i64>,
}

async fn search(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> ApiResult<Json<Vec<Item>>> {
    let filter = ItemFilter {
        q: Some(query.q),
        limit: query.limit.or(Some(50)),
        ..Default::default()
    };
    Ok(Json(state.core.store.list_items(&filter)?))
}

// -------------------------------------------------------------------- opml

async fn export_opml(State(state): State<AppState>) -> ApiResult<Response> {
    let body = ops::export_opml(&state.core)?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/x-opml; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"subscriptions.opml\"",
            ),
        ],
        body,
    )
        .into_response())
}

async fn import_opml(
    State(state): State<AppState>,
    body: Bytes,
) -> ApiResult<Json<serde_json::Value>> {
    let count = ops::import_opml(&state.core, &body)?;
    Ok(Json(json!({ "imported": count })))
}

// --------------------------------------------------------- recipes & market

async fn list_recipes(State(state): State<AppState>) -> ApiResult<Json<Vec<recipe::Recipe>>> {
    Ok(Json(recipe::load_all(&state.core.recipes_dir())?))
}

async fn remove_recipe(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    ops::remove_recipe(&state.core, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct MarketQuery {
    #[serde(default)]
    refresh: bool,
}

async fn list_market(
    State(state): State<AppState>,
    Query(query): Query<MarketQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let client = market::Market::new(state.core.http.clone(), &state.core.data_dir.join("market"));
    let cached = client.cached();
    let manifest = if query.refresh || cached.is_none() {
        match client.fetch().await {
            Ok(manifest) => manifest,
            Err(err) => {
                if let Some(cached) = cached.clone() {
                    tracing::warn!(error = %err, "market refresh failed, serving cache");
                    cached
                } else {
                    return Err(err.into());
                }
            }
        }
    } else {
        cached.unwrap_or(market::Manifest {
            version: 1,
            recipes: Vec::new(),
        })
    };
    let installed: Vec<String> = recipe::load_all(&state.core.recipes_dir())?
        .into_iter()
        .map(|r| r.id)
        .collect();
    Ok(Json(json!({
        "manifest": manifest,
        "installed": installed,
        "source": client.manifest_url,
    })))
}

async fn install_recipe(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<recipe::Recipe>> {
    Ok(Json(ops::install_recipe(&state.core, &id).await?))
}

// ---------------------------------------------------------------- discovery

#[derive(Deserialize)]
struct DiscoverBody {
    url: String,
}

async fn discover(
    State(state): State<AppState>,
    Json(body): Json<DiscoverBody>,
) -> ApiResult<Json<Vec<suba_core::discovery::Discovered>>> {
    Ok(Json(ops::discover(&state.core, &body.url).await?))
}

async fn stats(State(state): State<AppState>) -> ApiResult<Json<Stats>> {
    Ok(Json(state.core.store.stats()?))
}

// ------------------------------------------------------------------- events

async fn events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let rx = state.core.events.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|message| async move {
        let event = message.ok()?;
        let frame = SseEvent::default().json_data(event).ok()?;
        Some(Ok::<SseEvent, Infallible>(frame))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}
