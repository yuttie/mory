mod note_time;
mod urgency;
mod plans;
mod estimate;
use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::OsStr;
use std::iter::once;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::str::FromStr;
use std::vec::Vec;
use std::string::String;
use std::sync::{Arc, Mutex};
use std::time;

use anyhow::{Context, Result};
use argon2;
use axum::{
    BoxError,
    body::Body,
    error_handling::HandleErrorLayer,
    extract,
    http::{
        header,
        HeaderMap,
        HeaderValue,
        Method,
        Request,
        StatusCode,
    },
    Json,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    Router,
    routing::{get, post, put},
};
use chrono::{DateTime, Duration, Utc};
use dotenv::dotenv;
use git2::{Index, Repository, Oid};
use jsonwebtoken as jwt;
use mime_guess;
use reqwest;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use sqlx::sqlite::{
    SqliteConnection,
    SqliteConnectOptions,
    SqliteJournalMode,
    SqlitePoolOptions,
};
use sqlx::{Connection, Row};
use tempfile::tempdir;
use tokio::{
    process::Command,
    sync::watch,
};
use tower::ServiceBuilder;
use tower_http::{
    cors::CorsLayer,
    sensitive_headers::SetSensitiveHeadersLayer,
    trace::TraceLayer,
};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use models::*;

mod agenda;
mod alarms;
mod calendar_config;
mod creation;
mod csv;
mod gc;
mod git;
mod ical;
mod mcp;
mod note_events;
mod note_moves;
mod note_text;
mod oauth;
mod push;
mod schedule;
mod search;
mod tables;
mod task_changes;
mod task_moves;
mod tasks;
mod uploads;

#[cfg(test)]
mod tests;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer())
        .with(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    // Before the first sync, the first to parse a note.
    install_panic_hook();

    dotenv().ok();

    // Cache database
    let cache_db_url = "sqlite://cache.sqlite";
    let cache_db_opts = SqliteConnectOptions::from_str(cache_db_url)?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal);
    let mut cache_writer_conn = SqliteConnection::connect_with(&cache_db_opts.clone().read_only(false))
        .await?;
    let cache_writer_pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(cache_db_opts.clone().read_only(false))
        .await?;
    let cache_reader_pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(cache_db_opts.read_only(true))
        .await?;
    init_cache_database(&mut cache_writer_conn).await?;

    let repo: Arc<Mutex<Repository>> = {
        let git_dir = env::var("MORIED_GIT_DIR").unwrap();
        match Repository::open(git_dir) {
            Ok(repo) => Arc::new(Mutex::new(repo)),
            Err(e) => panic!("failed to open: {}", e),
        }
    };

    let (refresh_tx, refresh_rx) = watch::channel(CacheState::Fresh(Oid::ZERO_SHA1));
    let (done_tx, done_rx) = watch::channel(None);

    let search = search::SearchManager::new(
        search::SearchConfig::from_env()?,
        repo.clone(),
        cache_reader_pool.clone(),
        cache_writer_pool.clone(),
    ).await?;

    let state = models::AppState {
        repo: repo.clone(),
        cache_db: cache_reader_pool,
        cache_db_writer: cache_writer_pool,
        cache_sync: Arc::new(CacheSync { request: refresh_tx, done: done_rx }),
        http_client: reqwest::Client::builder()
            .gzip(true)
            .brotli(true)
            .build()
            .context("Failed to build a reqwest client")
            .unwrap(),
        search: search.clone(),
        push: Arc::new(push::Push::from_env()?),
    };
    // Sync before binding the listener, so the server never starts up serving a listing it knows
    // to be behind.
    let cache_state = state.check_cache_state().await?;
    sync_cache_to(&mut cache_writer_conn, state.repo.clone(), cache_state).await?;
    // Search follows the entry cache's exact generation, so reconcile it before serving requests.
    search.reconcile_initial().await?;

    tokio::spawn(cache_manager_task(
        repo.clone(),
        refresh_rx,
        done_tx,
        cache_writer_conn,
    ));
    search.spawn(state.cache_sync.done.clone());
    push::spawn(state.clone());
    gc::spawn(repo.clone());

    let addr = env::var("MORIED_LISTEN").unwrap();
    tracing::debug!("{:?}", addr);

    let cors = CorsLayer::new()
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE, header::IF_NONE_MATCH])
        .allow_origin(env::var("MORIED_ORIGIN_ALLOWED").unwrap().parse::<HeaderValue>().unwrap())
        .allow_credentials(true);

    let protected_api = Router::new()
        .route("/notes", get(get_notes).post(post_notes))
        .route("/notes/*path", get(get_notes_path).put(put_notes_path).delete(delete_notes_path))
        .route("/files", post(post_files).layer(extract::DefaultBodyLimit::max(UPLOAD_LIMIT)))
        .route("/files/*path", get(get_files_path))
        .with_state(state.clone())
        .route_layer(middleware::from_fn(auth));
    let login_api = Router::new()
        .route("/login", post(post_login))
        .route_layer(
            ServiceBuilder::new()
                .layer(HandleErrorLayer::new(|_: BoxError| async {
                    // Too many requests
                    StatusCode::SERVICE_UNAVAILABLE
                }))
                .load_shed()
                .buffer(1)  // Required to make it Clone.
                .rate_limit(1, time::Duration::from_secs(3))
        );
    let protected_api_v2 = Router::new()
        .route("/commits/head", get(v2::get_commits_head))
        .route("/zone", get(v2::get_zone))
        .route("/files/*path", get(v2::get_files_path).head(v2::head_files_path))
        .route("/entries", get(v2::get_entries))
        .route("/note-moves", post(v2::post_note_moves))
        .route("/renames", post(v2::post_renames))
        .route("/task-moves", post(v2::post_task_moves))
        .route("/plan-changes", post(v2::post_plan_changes))
        .route("/tables", get(tables::routes::get_problems))
        .route("/tables/*path", get(tables::routes::get_table))
        .route("/table-changes", post(tables::routes::post_changes))
        .route("/task-deletions", post(v2::post_task_deletions))
        .route("/task-changes", post(v2::post_task_changes))
        .route("/tasks", post(v2::post_tasks))
        .route("/tasks", get(v2::get_tasks))
        .route("/events", get(v2::get_events))
        .route("/imported-events", get(v2::get_imported_events))
        .route("/search", post(search::post_search))
        .route("/search/status", get(search::get_status))
        .route("/search/images", get(search::get_images))
        .route("/search/indexing", get(search::get_indexing))
        .route("/assess-task", post(v2::post_assess_task))
        .route("/ai-action", post(v2::post_ai_action))
        .route("/push/key", get(push::get_key))
        .route("/push/subscription", put(push::put_subscription).delete(push::delete_subscription))
        .with_state(state.clone())
        .route_layer(middleware::from_fn(auth));
    let api_v2 = Router::new()
        .merge(protected_api_v2);
    let api = Router::new()
        .merge(protected_api)
        .merge(login_api)
        .nest("/v2", api_v2)
        .layer(
            ServiceBuilder::new()
                .layer(TraceLayer::new_for_http())
                .layer(SetSensitiveHeadersLayer::new(once(header::AUTHORIZATION)))
                .layer(cors)
        );

    // MCP is off unless `MORIED_PUBLIC_URL` names the origin clients reach this server at. An
    // existing deployment that does not set it registers none of these routes and is unchanged.
    let mcp = oauth::McpConfig::from_env()?.map(|config| {
        tracing::info!("MCP is enabled at {}, issued by {}", config.resource, config.issuer);
        oauth::OauthState::new(Arc::new(config), state.clone())
    });

    let app = {
        let root_path = env::var("MORIED_ROOT_PATH").unwrap();
        assert!(root_path.starts_with('/'), "MORIED_ROOT_PATH must start with '/'");
        assert!(root_path.ends_with('/'), "MORIED_ROOT_PATH must end with '/'");

        // Merged after the layers above, so the OAuth routes carry their own CORS policy rather
        // than the single-origin, credentialed one the app's own API needs.
        let api = match &mcp {
            Some(oauth_state) => api
                .merge(oauth::routes(oauth_state.clone()))
                .merge(mcp_routes(oauth_state.clone())),
            None => api,
        };

        if root_path == "/" {
            api
        }
        else {
            let app = Router::new().nest(&root_path, api);
            // Only reachable with the `/.well-known/*` proxy rule, which clients built on the
            // MCP TypeScript SDK require (see `oauth::site_root_routes`), and only meaningful
            // when the app is not already at the site root.
            match &mcp {
                Some(oauth_state) => app.merge(oauth::site_root_routes(oauth_state.clone())),
                None => app,
            }
        }
    };

    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app.into_make_service())
        .await
        .unwrap();

    Ok(())
}

/// `/v2/mcp`, behind the access-token check.
///
/// Mounted with `route_service` at an exact path rather than nested: rmcp validates the `Host`
/// header against `allowed_hosts` to stop DNS rebinding, and its own source warns that
/// `Router::nest` can drop the `Host` hyper synthesizes from an HTTP/2 `:authority`. One layer of
/// nesting is unavoidable when `MORIED_ROOT_PATH` is not `/`, but the endpoint itself adds none.
///
/// The layers are this route's own, not the app API's: no `CorsLayer` with a single credentialed
/// origin, because the caller is Anthropic's or OpenAI's servers rather than a browser, and the
/// MCP session headers are the ones a browser-based client would need exposed.
fn mcp_routes(oauth_state: oauth::OauthState) -> Router {
    let service = mcp::service(
        oauth_state.app.clone(),
        &oauth_state.config.issuer,
    );
    Router::new()
        .route_service("/v2/mcp", service)
        .layer(
            ServiceBuilder::new()
                .layer(TraceLayer::new_for_http())
                .layer(SetSensitiveHeadersLayer::new(once(header::AUTHORIZATION)))
                .layer(middleware::from_fn_with_state(
                    oauth_state,
                    oauth::mcp_auth,
                )),
        )
}

/// Bumping this drops and refills the `entry` table on the next start. A row outlives the moried
/// that wrote it for as long as its blob is unchanged, so this moves whenever what a row holds for
/// a blob does, as well as when its columns do: 3 refilled the rows written before keys JSON cannot
/// hold were left out of the listing one by one, 4 added whether a file is text, and 5 dated the
/// rows again once `attribute_times` passed over bulk commits and moves, since a blob it had dated
/// by one keeps that time otherwise, 6 recorded whether only bulk commits wrote a file, 7
/// recorded what some reader does not take of a file's frontmatter (`unread`), and 8 listed each
/// file's version, which the rows held already but a browser's copy of the listing does not until
/// it is taken whole again.
const ENTRY_SCHEMA_VERSION: i64 = 8;

async fn init_cache_database(
    conn: &mut SqliteConnection,
) -> Result<()> {
    sqlx::query("
            CREATE TABLE IF NOT EXISTS cache_state (
                key    TEXT PRIMARY KEY,
                value  ANY
            ) STRICT, WITHOUT ROWID;
        ")
        .execute(&mut *conn)
        .await?;
    sqlx::query("
            CREATE TABLE IF NOT EXISTS openai_cache (
                request_hash  TEXT PRIMARY KEY,
                request_data  TEXT NOT NULL,
                response_data TEXT NOT NULL,
                created_at    INTEGER NOT NULL
            ) STRICT;
        ")
        .execute(&mut *conn)
        .await?;
    sqlx::query("
            CREATE TABLE IF NOT EXISTS search_state (
                key    TEXT PRIMARY KEY,
                value  TEXT NOT NULL
            ) STRICT, WITHOUT ROWID;
        ")
        .execute(&mut *conn)
        .await?;
    sqlx::query("
            CREATE TABLE IF NOT EXISTS search_passage (
                path           TEXT NOT NULL,
                blob_id        TEXT NOT NULL,
                passage_id     TEXT NOT NULL,
                text_hash      TEXT NOT NULL,
                start_byte     INTEGER NOT NULL,
                end_byte       INTEGER NOT NULL,
                start_line     INTEGER,
                end_line       INTEGER,
                mime_type      TEXT NOT NULL,
                title          TEXT,
                snippet        TEXT NOT NULL,
                semantic_text  TEXT NOT NULL,
                content_kind   TEXT NOT NULL,
                -- Where the row is that the passage is of, for one of a table, as JSON.
                row_place      TEXT,
                PRIMARY KEY (path, passage_id)
            ) STRICT;
        ")
        .execute(&mut *conn)
        .await?;
    // The index beside it is told apart by its fingerprint, which has every passage written anew.
    let holds_rows: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1 FROM pragma_table_info('search_passage') WHERE name = 'row_place'
            );",
        )
        .fetch_one(&mut *conn)
        .await?;
    if !holds_rows {
        sqlx::query("ALTER TABLE search_passage ADD COLUMN row_place TEXT;")
            .execute(&mut *conn)
            .await?;
    }
    sqlx::query("
            CREATE TABLE IF NOT EXISTS search_embedding (
                passage_id    TEXT NOT NULL,
                text_hash     TEXT NOT NULL,
                model         TEXT NOT NULL,
                dimensions    INTEGER NOT NULL,
                template      TEXT NOT NULL,
                vector        BLOB,
                norm          REAL,
                state         TEXT NOT NULL,
                last_attempt  INTEGER,
                next_retry    INTEGER,
                last_used     INTEGER NOT NULL,
                PRIMARY KEY (passage_id, model, dimensions, template)
            ) STRICT;
        ")
        .execute(&mut *conn)
        .await?;
    // Each search counts the passages and how many of them are embedded. The rows of tables come to tens
    // of thousands, and these answer it without reading the texts and the vectors beside what is counted.
    sqlx::query("
            CREATE INDEX IF NOT EXISTS search_passage_counted
            ON search_passage (passage_id, text_hash);
        ")
        .execute(&mut *conn)
        .await?;
    sqlx::query("
            CREATE INDEX IF NOT EXISTS search_embedding_counted
            ON search_embedding (passage_id, model, dimensions, template, text_hash, state);
        ")
        .execute(&mut *conn)
        .await?;
    sqlx::query("
            CREATE TABLE IF NOT EXISTS search_image_description (
                blob_id        TEXT NOT NULL,
                model          TEXT NOT NULL,
                prompt_version TEXT NOT NULL,
                preprocess     TEXT NOT NULL,
                detail         TEXT NOT NULL,
                description    TEXT,
                visible_text   TEXT,
                state          TEXT NOT NULL,
                last_attempt   INTEGER,
                next_retry     INTEGER,
                last_used      INTEGER NOT NULL,
                -- Why the description was given up, where it was.
                failure        TEXT,
                PRIMARY KEY (blob_id, model, prompt_version, preprocess, detail)
            ) STRICT;
        ")
        .execute(&mut *conn)
        .await?;
    // NULL for a blob whose header gives no size.
    sqlx::query("
            CREATE TABLE IF NOT EXISTS search_image_size (
                blob_id  TEXT PRIMARY KEY,
                width    INTEGER,
                height   INTEGER
            ) STRICT, WITHOUT ROWID;
        ")
        .execute(&mut *conn)
        .await?;
    // Added as a column rather than by recreating the table, which would describe every image
    // again at the provider's expense.
    let records_failure: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1 FROM pragma_table_info('search_image_description') WHERE name = 'failure'
            );",
        )
        .fetch_one(&mut *conn)
        .await?;
    if !records_failure {
        sqlx::query("ALTER TABLE search_image_description ADD COLUMN failure TEXT;")
            .execute(&mut *conn)
            .await?;
    }
    search::retry_earlier_failures(&mut *conn).await?;
    // The `entry` table holds exactly one generation: the listing at the commit recorded in
    // `cache_state.commit_id`. There is no migration mechanism, so a schema change is applied by
    // dropping the table and letting the next sync refill it. `openai_cache` is left alone --
    // it is expensive to refill and its schema is unrelated.
    let schema_version: Option<i64> =
        sqlx::query_scalar("SELECT value FROM cache_state WHERE key = 'schema_version';")
            .fetch_optional(&mut *conn)
            .await
            .unwrap_or(None);
    if schema_version != Some(ENTRY_SCHEMA_VERSION) {
        tracing::info!(
            "Entry cache schema is {:?}, expected {}: rebuilding it from scratch.",
            schema_version,
            ENTRY_SCHEMA_VERSION,
        );
        sqlx::query("DROP TABLE IF EXISTS entry;").execute(&mut *conn).await?;
        sqlx::query("DELETE FROM cache_state WHERE key = 'commit_id';")
            .execute(&mut *conn)
            .await?;
        // Dropping the table frees pages but does not shrink the file, and the generation-keyed
        // schema this replaces left behind a copy of the listing for every commit. Reclaim it once,
        // here, where the cost is already being paid.
        sqlx::query("VACUUM;").execute(&mut *conn).await?;
    }
    // Each page load registers its browser's subscription again, so these refill themselves.
    sqlx::query("
            CREATE TABLE IF NOT EXISTS push_subscription (
                endpoint  TEXT PRIMARY KEY,
                p256dh    TEXT NOT NULL,
                auth      TEXT NOT NULL
            ) STRICT, WITHOUT ROWID;
        ")
        .execute(&mut *conn)
        .await?;
    // A subscription once kept the zone its browser read the notes in, which alarms rang in before
    // they rang in moried's. Dropped as a column, not with the table: a browser whose subscription
    // went would hear nothing until the next time it opened mory.
    let keeps_zone: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('push_subscription') WHERE name = 'zone');",
        )
        .fetch_one(&mut *conn)
        .await?;
    if keeps_zone {
        sqlx::query("ALTER TABLE push_subscription DROP COLUMN zone;").execute(&mut *conn).await?;
    }
    sqlx::query("
            CREATE TABLE IF NOT EXISTS ical_cache (
                url            TEXT PRIMARY KEY,
                body           TEXT NOT NULL,
                etag           TEXT,
                last_modified  TEXT,
                created_at     INTEGER NOT NULL
            ) STRICT, WITHOUT ROWID;
        ")
        .execute(&mut *conn)
        .await?;
    sqlx::query("
            CREATE TABLE IF NOT EXISTS entry (
                path       TEXT NOT NULL PRIMARY KEY,
                blob_id    TEXT NOT NULL,
                size       INTEGER NOT NULL,
                mime_type  TEXT NOT NULL,
                metadata   TEXT NOT NULL,
                title      TEXT,
                time       INTEGER NOT NULL,
                tz_offset  INTEGER NOT NULL,
                binary     INTEGER NOT NULL,
                bulk_only  INTEGER NOT NULL,
                unread     TEXT NOT NULL
            ) STRICT;
        ")
        .execute(&mut *conn)
        .await?;
    sqlx::query("INSERT INTO cache_state VALUES ('schema_version', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value;")
        .bind(ENTRY_SCHEMA_VERSION)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

async fn cache_manager_task(
    repo: Arc<Mutex<Repository>>,
    mut rx: watch::Receiver<CacheState>,
    done: watch::Sender<Option<Oid>>,
    mut conn: SqliteConnection,
) {
    while rx.changed().await.is_ok() {
        let cache_state = *rx.borrow_and_update();
        if let Err(e) = sync_cache_to(&mut conn, repo.clone(), cache_state).await {
            tracing::error!("sync_cache_to() failed: {:?}", e);
        }
        // Publish what the cache describes now, successful or not, so that anyone waiting on this
        // sync wakes rather than sitting out their whole deadline.
        let current = sqlx::query_scalar::<_, String>(
                "SELECT value FROM cache_state WHERE key = 'commit_id';",
            )
            .fetch_optional(&mut conn)
            .await
            .ok()
            .flatten()
            .and_then(|value| Oid::from_str(&value).ok());
        let _ = done.send(current);
    }
}

/// How long a read waits for the cache to reach HEAD before serving what is there.
///
/// After the tree-diff sync an ordinary save lands in milliseconds, so this only matters when a
/// full rebuild is genuinely required -- an empty table, or a cached commit that has been garbage
/// collected. Startup syncs before binding the listener, so those never reach a request at all.
fn cache_sync_deadline() -> time::Duration {
    let ms = env::var("MORIED_CACHE_SYNC_DEADLINE_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(3000);
    time::Duration::from_millis(ms)
}

async fn auth(req: Request<Body>, next: Next) -> Result<Response, StatusCode> {
    let auth_header = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());

    match auth_header {
        Some(auth_header) if token_is_valid(auth_header) => {
            Ok(next.run(req).await)
        },
        _ => Err(StatusCode::UNAUTHORIZED),
    }
}

fn token_is_valid(header_value: &str) -> bool {
    // A header with no second token is a malformed request, not a panic: `Authorization: Bearer`
    // alone, or any single word, must simply fail to authorize.
    let Some(token) = header_value.split_whitespace().nth(1) else {
        tracing::debug!("the Authorization header carries no token");
        return false;
    };

    let secret = env::var("MORIED_SECRET").unwrap();
    let decoded = jwt::DecodingKey::from_secret(secret.as_ref())
        .and_then(|key| jwt::decode::<Claims>(token, &key, &jwt::Validation::default()));
    match decoded {
        Ok(_) => {
            tracing::debug!("authorized");
            true
        },
        Err(e) => {
            tracing::debug!("failed to decode token: {:?}", e);
            false
        },
    }
}

async fn post_login(
    Json(login): Json<Login>,
) -> Response {
    tracing::debug!("post_login");
    let user_name = env::var("MORIED_USER_NAME").unwrap();
    let user_email = env::var("MORIED_USER_EMAIL").unwrap();
    let user_hash = env::var("MORIED_USER_HASH").unwrap();
    let matches = user_name == login.user && argon2::verify_encoded(&user_hash, login.password.as_ref()).unwrap();

    if matches {
        let secret = env::var("MORIED_SECRET").unwrap();
        let duration = env::var("MORIED_SESSION_EXPIRY_MINUTES").map_or(Duration::hours(6), |v| {
            Duration::minutes(v.parse::<i64>().expect("Session duration in minutes represented as integer value is expected"))
        });
        let now: DateTime<Utc> = Utc::now();
        let my_claims = Claims {
            sub: login.user.to_owned(),
            exp: (now + duration).timestamp() as usize,
            email: user_email,
        };
        let token = jwt::EncodingKey::from_secret(secret.as_ref())
            .and_then(|key| jwt::encode(&jwt::Header::default(), &my_claims, &key))
            .unwrap();
        token.into_response()
    }
    else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

fn guess_mime_from_path<P: AsRef<Path>>(path: P) -> String {
    let guess = mime_guess::from_path(path);
    if let Some(mime) = guess.first() {
        mime.as_ref().parse().unwrap()
    }
    else {
        "application/octet-stream".to_string()
    }
}

/// Every path touched by a commit reachable from `head` but not from `base`.
///
/// The endpoint tree diff is not enough on its own: a file edited and then reverted within the
/// window has byte-identical blobs at both ends, so the diff reports nothing, yet it really was
/// modified and its recorded time would stay at the older edit. Walking the range catches that.
///
/// Bounded by the number of commits since `base` -- one or two for an ordinary save -- and empty
/// when `head` is an ancestor of `base`, as a rollback makes it.
fn paths_touched_since(repo: &Repository, base: Oid, head: Oid) -> Result<HashSet<PathBuf>> {
    let mut touched = HashSet::new();
    let mut revwalk = repo.revwalk()?;
    revwalk.push(head)?;
    // `hide` prunes everything reachable from the cached commit, so a rewritten history walks
    // only the commits genuinely unique to HEAD.
    if revwalk.hide(base).is_err() {
        return Ok(touched);
    }
    for oid in revwalk {
        let commit = repo.find_commit(oid?)?;
        let tree = commit.tree()?;
        let parent_tree = match commit.parents().next() {
            Some(parent) => Some(parent.tree()?),
            None => None,
        };
        if parent_tree.as_ref().is_some_and(|parent| parent.id() == tree.id()) {
            continue;
        }
        let diff = repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), None)?;
        for delta in diff.deltas() {
            if let Some(path) = delta.new_file().path() {
                touched.insert(path.to_owned());
            }
            if let Some(path) = delta.old_file().path() {
                touched.insert(path.to_owned());
            }
        }
    }
    Ok(touched)
}

/// Trailer keys that mark a commit as authoring nothing: its edits are the app's or the
/// repository's, not the user's, so they must not make every file it touched look recently
/// changed. Both are read alike; the two names only tell a reader of `git log` why.
///
/// - `Mory-Migration:` rewrites notes into the shape a newer moried reads, which this app makes
///   instead of keeping code to read the old one.
/// - `Mory-Maintenance:` is other bulk upkeep that changes no note's meaning, such as recompressing
///   images or re-encoding text.
///
/// Trailers rather than a subject prefix, because `message_trailers_strs` matches a key exactly
/// where a prefix could match a note's own title, and because plain Git reads them as this does:
/// `git log --format='%h %s %(trailers:key=Mory-Migration,key=Mory-Maintenance)'`. A `--grep`
/// for the key is not the same filter: it also matches the key in prose above the trailers, and
/// misses it spelt in another case.
const BULK_TRAILERS: [&str; 2] = ["Mory-Migration", "Mory-Maintenance"];

/// Whether `commit` carries one of `BULK_TRAILERS`. Git compares trailer keys without regard to
/// case, so this does too.
fn is_bulk_commit(commit: &git2::Commit) -> bool {
    let Ok(message) = commit.message() else {
        return false;
    };
    let Ok(trailers) = git2::message_trailers_strs(message) else {
        return false;
    };
    trailers
        .iter()
        .any(|(key, _)| BULK_TRAILERS.iter().any(|bulk| key.eq_ignore_ascii_case(bulk)))
}

/// The newest commit reachable from `head` that authored each of `wanted`.
///
/// "Authored" is git's TREESAME rule: a commit authors a path only when its content there differs
/// from the content in *every* parent. A merge that merely combines two branches is TREESAME to
/// one parent at each path it carries, so attribution falls through to the commit that really
/// wrote the content; a merge that resolved a conflict into something matching neither parent did
/// author it, and is attributed.
///
/// A bulk commit (`is_bulk_commit`) authors no path that existed before it, so the walk carries on
/// to the edit before it, following a path it renamed back to its old name. It does still own
/// what it was the first to write, as a file it created, or one whose earlier history only other
/// bulk commits wrote, since there is no older edit to give the time to.
///
/// No commit authors a file it only moved, its content unchanged: the walk follows it back to its
/// old name too, so renaming a note, or moving a task under another, leaves it where it was among
/// the recently changed.
///
/// The walk stops as soon as every wanted path is attributed, so an ordinary save costs a commit
/// or two. Only a cold cache, where every path is wanted, pays for the whole history.
///
/// `recorded` is the commit the cache describes, an ancestor of `head`, with the blob and time it
/// holds for some of that commit's paths. A search the commits after it leave open, under a name
/// recorded with the content sought, takes the recorded time instead of walking on: the cache
/// dated that content as this walk would, by the same rule from the same commit. A row only bulk
/// commits dated yields to a newer one that wrote the file since, as the walk would have given it
/// the newest of them.
///
/// That holds along one line of history. Across a merge the two can differ where both sides wrote
/// the content sought under one name: this walk visits the side without the cache's commit first,
/// and the row answers for the side with it, even for a search that came from the other side and
/// never saw that write, while a walk of the whole history takes whichever write its order reaches
/// first. Neither follows a search only through the history it came from.
fn attribute_times(
    repo: &Repository,
    head: Oid,
    wanted: &HashSet<PathBuf>,
    recorded: Option<(Oid, &RecordedRows)>,
) -> Result<HashMap<PathBuf, FileTime>> {
    let mut times: HashMap<PathBuf, FileTime> = HashMap::with_capacity(wanted.len());

    let started = time::Instant::now();
    // What the walk still looks for: under each name, the content it must find written there, and
    // the wanted paths that content stands for. A move or a bulk rename makes the name differ from
    // the wanted path, and two searches can then meet under one name: when one side of a merge
    // moved a file away from a name the other side edited, the moved file looks for what the name
    // held before the edit, and must not take the edit's time. Along one line of history the first
    // commit found writing a name always wrote the content sought there, so the content only ever
    // tells searches apart across a merge.
    let head_tree = repo.find_commit(head)?.tree()?;
    let mut remaining: HashMap<PathBuf, HashMap<Oid, Vec<PathBuf>>> = HashMap::new();
    for path in wanted {
        // A path HEAD does not hold has no content to look for, and is left to the caller.
        if let Ok(entry) = head_tree.get_path(path) {
            remaining
                .entry(path.clone())
                .or_default()
                .entry(entry.id())
                .or_default()
                .push(path.clone());
        }
    }
    if remaining.is_empty() {
        return Ok(times);
    }
    // The newest bulk commit that wrote each wanted path, which owns it if no older commit did.
    let mut bulk_times: HashMap<PathBuf, git2::Time> = HashMap::new();
    // The newest commit that moved each wanted path, for a name the walk never finds written.
    let mut moved_times: HashMap<PathBuf, git2::Time> = HashMap::new();
    let mut commits_scanned = 0usize;
    let mut bulk_commits = 0usize;

    // Topological order guarantees a descendant is never visited after its ancestor, which is the
    // property this "first hit wins" attribution relies on once merges exist. Measured against
    // Sort::TIME and the default: all within noise, so it is free.
    fn walk_from(repo: &Repository, from: Oid, hidden: Option<Oid>) -> Result<git2::Revwalk<'_>> {
        let mut revwalk = repo.revwalk()?;
        revwalk.set_sorting(git2::Sort::TOPOLOGICAL)?;
        revwalk.push(from)?;
        if let Some(hidden) = hidden {
            revwalk.hide(hidden)?;
        }
        Ok(revwalk)
    }
    // With the cache's own rows, only the commits it has not seen are walked at first: what is
    // still sought once they are takes the time the cache recorded, as the rest of the walk would
    // have found it again. Unbounded, topological order has libgit2 walk the whole commit graph
    // before it yields the first commit, and a move followed back to a note no one has edited
    // since the last migration reads most of the trees in it too: several seconds a rename on a
    // long history, with the repository locked throughout.
    let mut revwalk = walk_from(repo, head, recorded.map(|(base, _)| base))?;
    let mut resumed = false;
    'revwalk: loop {
        for oid in revwalk.by_ref() {
            let oid = oid?;
            let commit = repo.find_commit(oid)?;
            let tree = commit.tree()?;
            commits_scanned += 1;

            let parents: Vec<git2::Commit> = commit.parents().collect();
            // Identical to some parent's tree, so nothing here differs from every parent.
            if parents.iter().any(|parent| parent.tree_id() == tree.id()) {
                continue;
            }

            // A root commit has no parent to diff against, so its whole tree is an addition.
            // Without this it contributes no deltas at all, and any file introduced there and never
            // touched again is never attributed.
            let base_tree = match parents.first() {
                Some(parent) => Some(parent.tree()?),
                None => None,
            };
            let mut other_trees = Vec::with_capacity(parents.len().saturating_sub(1));
            for parent in parents.iter().skip(1) {
                other_trees.push(parent.tree()?);
            }

            let bulk = is_bulk_commit(&commit);
            let mut diff = repo.diff_tree_to_tree(base_tree.as_ref(), Some(&tree), None)?;
            if bulk {
                bulk_commits += 1;
                // Only here: in any other commit a rename that changed the content is the user's
                // edit and owns the new name, which the plain diff already gives it as an
                // addition. Detecting renames everywhere would also cost the cold walk a
                // similarity pass per commit.
                diff.find_similar(Some(git2::DiffFindOptions::new().renames(true)))?;
            }
            // Elsewhere only a move is followed: a file written with the very blob a deleted one
            // had, whether under a new name or over another file, as the web app once renamed
            // onto a name already taken. Matching blob IDs is all the similarity pass an exact
            // rename needs, and costs nothing in a commit that deletes nothing, which almost
            // every save is.
            let moved_from: HashMap<Oid, PathBuf> = match bulk {
                true => HashMap::new(),
                false => diff
                    .deltas()
                    .filter(|delta| delta.status() == git2::Delta::Deleted)
                    .filter_map(|delta| {
                        let old = delta.old_file();
                        old.path().map(|path| (old.id(), path.to_owned()))
                    })
                    .collect(),
            };
            for delta in diff.deltas() {
                use git2::Delta;
                match delta.status() {
                    Delta::Added | Delta::Modified | Delta::Renamed | Delta::Copied => {
                        let file = delta.new_file();
                        let path = file.path().unwrap();
                        let sought = remaining
                            .get(path)
                            .is_some_and(|by_content| by_content.contains_key(&file.id()));
                        if !sought {
                            continue;
                        }
                        // Present with the same content in another parent, so that parent already
                        // had it and this commit did not author it.
                        let treesame_elsewhere = other_trees.iter().any(|other| {
                            other.get_path(path).map(|entry| entry.id()).ok() == Some(file.id())
                        });
                        if treesame_elsewhere {
                            continue;
                        }
                        let by_content = remaining.get_mut(path).unwrap();
                        let standing_for = by_content.remove(&file.id()).unwrap();
                        if by_content.is_empty() {
                            remaining.remove(path);
                        }
                        if bulk {
                            let old = delta.old_file();
                            let older = match delta.status() {
                                Delta::Modified => Some(path.to_owned()),
                                Delta::Renamed | Delta::Copied => old.path().map(Path::to_owned),
                                _ => None,
                            };
                            if let Some(older) = older {
                                for wanted_path in &standing_for {
                                    bulk_times.entry(wanted_path.clone()).or_insert(commit.time());
                                }
                                remaining
                                    .entry(older)
                                    .or_default()
                                    .entry(old.id())
                                    .or_default()
                                    .extend(standing_for);
                                continue;
                            }
                        }
                        else if let Some(older) = moved_from.get(&file.id()) {
                            // Moving a file is not editing it, whoever moved it: the walk looks for
                            // what last wrote the content under its old name.
                            for wanted_path in &standing_for {
                                moved_times.entry(wanted_path.clone()).or_insert(commit.time());
                            }
                            remaining
                                .entry(older.clone())
                                .or_default()
                                .entry(file.id())
                                .or_default()
                                .extend(standing_for);
                            continue;
                        }
                        // A plain commit wrote it, or a bulk commit created it with no older name
                        // to follow. Either way nothing older wrote this content, so this commit
                        // owns it, unless a newer bulk commit already claimed it.
                        for wanted_path in standing_for {
                            let when = match bulk {
                                true => FileTime {
                                    time: *bulk_times.entry(wanted_path.clone()).or_insert(commit.time()),
                                    bulk_only: true,
                                },
                                false => FileTime { time: commit.time(), bulk_only: false },
                            };
                            times.insert(wanted_path, when);
                        }
                        if remaining.is_empty() {
                            break 'revwalk;
                        }
                    },
                    _ => (),
                }
            }
        }

        let Some((base, rows)) = recorded.filter(|_| !resumed) else {
            break;
        };
        remaining.retain(|name, by_content| {
            by_content.retain(|content, standing_for| {
                let Some((recorded_content, recorded)) = rows.get(name) else {
                    return true;
                };
                if recorded_content != content {
                    return true;
                }
                for wanted_path in standing_for.drain(..) {
                    // A bulk commit in the range wrote it after the row was dated. A real edit
                    // dated the row, and still owns it; or only bulk commits ever wrote it, and the
                    // newest of them, the one in the range, does. The row says which, so the walk
                    // never has to go back past it to find out: when it did, every push of a
                    // migration held the repository for 12 to 20 s on a long history.
                    let when = match bulk_times.get(&wanted_path) {
                        Some(bulk) if recorded.bulk_only => FileTime { time: *bulk, bulk_only: true },
                        _ => *recorded,
                    };
                    times.insert(wanted_path, when);
                }
                false
            });
            !by_content.is_empty()
        });
        if remaining.is_empty() {
            break;
        }
        revwalk = walk_from(repo, base, None)?;
        resumed = true;
    }

    // Every name a bulk commit or a move hands back existed in its parent, so some older commit
    // added it and the walk should have found it. Should one slip through anyway, the newest such
    // commit is still a truer time than HEAD's, which is all the caller could fall back to.
    for wanted_path in remaining.into_values().flat_map(HashMap::into_values).flatten() {
        let when = match (bulk_times.get(&wanted_path), moved_times.get(&wanted_path)) {
            (Some(bulk), _) => FileTime { time: *bulk, bulk_only: true },
            (None, Some(moved)) => FileTime { time: *moved, bulk_only: false },
            (None, None) => continue,
        };
        times.insert(wanted_path, when);
    }

    tracing::info!(
        "Attributed {}/{} paths over {} commits ({} bulk) in {:.2?}",
        times.len(),
        wanted.len(),
        commits_scanned,
        bulk_commits,
        started.elapsed(),
    );
    Ok(times)
}

/// The paths that differ between the cache's current contents and `head`.
struct CacheDelta {
    /// Paths to insert or refresh, with their blob at `head`.
    changed: Vec<(PathBuf, Oid)>,
    /// Paths to drop.
    deleted: Vec<PathBuf>,
}

/// Bring the entry cache to the commit `state` names.
///
/// Both transitions are a *tree* comparison, never a history walk:
///
/// - `Behind` diffs the cached commit's tree against HEAD's. `diff_tree_to_tree` does not care
///   whether the two commits share history, so a force-push costs exactly what an ordinary push
///   costs -- a rewrite that leaves the tree untouched produces an empty delta and is free.
/// - `Cold` has no commit to diff against (the cache is empty, or the base was garbage collected
///   after a force-push), so it reconciles HEAD's tree against the rows directly: a path whose
///   stored `blob_id` already matches HEAD needs no work at all. Only a genuinely empty table
///   makes every path changed, and so pays for a full attribution walk.
async fn sync_cache_to(
    conn: &mut SqliteConnection,
    repo: Arc<Mutex<Repository>>,
    state: CacheState,
) -> Result<()> {
    let (base, head) = match state {
        CacheState::Fresh(_) => return Ok(()),
        CacheState::Behind { base, head } => (Some(base), head),
        CacheState::Cold(head) => (None, head),
    };

    // The state was observed by whoever asked, which may have been before an earlier sync landed:
    // a mutation nudges, and the read that follows nudges again from the same stale reading. Both
    // then name a commit the cache has already reached, so check before doing the work again.
    let current = sqlx::query_scalar::<_, String>(
            "SELECT value FROM cache_state WHERE key = 'commit_id';",
        )
        .fetch_optional(&mut *conn)
        .await?
        .and_then(|value| Oid::from_str(&value).ok());
    if current == Some(head) {
        return Ok(());
    }

    let started = time::Instant::now();

    // Only the cold path needs the current rows; the tree diff already knows what moved.
    let existing: HashMap<PathBuf, String> = if base.is_none() {
        sqlx::query("SELECT path, blob_id FROM entry;")
            .map(|row: sqlx::sqlite::SqliteRow| {
                (PathBuf::from(row.get::<String, _>("path")), row.get::<String, _>("blob_id"))
            })
            .fetch_all(&mut *conn)
            .await
            .context("Failed to read the current entry rows")?
            .into_iter()
            .collect()
    }
    else {
        HashMap::new()
    };

    // The paths a fast-forward touched, whose rows can end the attribution walk at `base`.
    let mut recordable: Option<HashSet<PathBuf>> = None;
    let (delta, head_time) = {
        let repo = repo.lock().unwrap();
        let head_commit = repo.find_commit(head)?;
        let head_tree = head_commit.tree()?;

        let delta = match base {
            Some(base) => {
                let base_tree = repo.find_commit(base)?.tree()?;
                let diff = repo.diff_tree_to_tree(Some(&base_tree), Some(&head_tree), None)?;
                let mut changed_paths: HashSet<PathBuf> = HashSet::new();
                let mut deleted = Vec::new();
                for delta in diff.deltas() {
                    use git2::Delta;
                    match delta.status() {
                        Delta::Added | Delta::Modified | Delta::Copied => {
                            changed_paths.insert(delta.new_file().path().unwrap().to_owned());
                        },
                        Delta::Renamed => {
                            changed_paths.insert(delta.new_file().path().unwrap().to_owned());
                            deleted.push(delta.old_file().path().unwrap().to_owned());
                        },
                        Delta::Deleted => {
                            deleted.push(delta.old_file().path().unwrap().to_owned());
                        },
                        _ => (),
                    }
                }
                // On a fast-forward, union in everything touched along the way, so a revert
                // back to identical content still refreshes the recorded time.
                //
                // Deliberately not done when the history was rewritten. There, the commits in
                // the range are new objects that did not author the content they carry -- a
                // rebase or squash of unchanged files would stamp the rewrite's time on every
                // one of them. Keeping the recorded time is both cheaper and truer, and it is
                // the same principle as the TREESAME rule in `attribute_times`: a history
                // operation that changed no content authored nothing.
                if repo.graph_descendant_of(head, base).unwrap_or(false) {
                    let touched = paths_touched_since(&repo, base, head)?;
                    changed_paths.extend(touched.iter().cloned());
                    // The rows describe `base` only while the cache is still there: a stale
                    // request can name a base the cache has since moved past.
                    if current == Some(base) {
                        recordable = Some(touched);
                    }
                }

                // Resolve each against HEAD's tree; a touched path that HEAD does not contain is
                // a deletion the tree diff already recorded.
                let mut changed = Vec::with_capacity(changed_paths.len());
                for path in changed_paths {
                    if let Ok(entry) = head_tree.get_path(&path) {
                        let blob_id = entry.id();
                        changed.push((path, blob_id));
                    }
                }
                CacheDelta { changed, deleted }
            },
            None => {
                let mut index = Index::new()?;
                index.read_tree(&head_tree)?;
                let mut changed = Vec::new();
                let mut present: HashSet<PathBuf> = HashSet::with_capacity(existing.len());
                for entry in index.iter() {
                    let path = PathBuf::from(OsStr::from_bytes(&entry.path));
                    let unchanged = existing
                        .get(&path)
                        .is_some_and(|cached| cached.as_str() == entry.id.to_string());
                    if !unchanged {
                        changed.push((path.clone(), entry.id));
                    }
                    present.insert(path);
                }
                let deleted = existing
                    .keys()
                    .filter(|path| !present.contains(*path))
                    .cloned()
                    .collect();
                CacheDelta { changed, deleted }
            },
        };

        (delta, head_commit.time())
    };

    if delta.changed.is_empty() && delta.deleted.is_empty() {
        // The trees agree, so only the label moves. A history rewrite that preserved the tree
        // lands here.
        record_cache_commit(conn, head).await?;
        tracing::info!("Entry cache moved to {} with no content change.", head);
        return Ok(());
    }

    // Every name the walk can still be looking for at `base` is one the range touched: a wanted
    // path, or the old name of a file the range moved.
    let recorded = match (base, recordable) {
        (Some(base), Some(names)) => Some((base, recorded_rows(conn, names).await?)),
        _ => None,
    };
    let wanted: HashSet<PathBuf> = delta.changed.iter().map(|(path, _)| path.clone()).collect();
    let times = {
        let repo = repo.lock().unwrap();
        attribute_times(&repo, head, &wanted, recorded.as_ref().map(|(base, rows)| (*base, rows)))?
    };

    // Read blobs and extract metadata before opening the write transaction: this is the slow,
    // CPU-bound part and nothing else needs to observe it.
    let mut rows = Vec::with_capacity(delta.changed.len());
    for (path, blob_id) in &delta.changed {
        let mime_type = guess_mime_from_path(path);
        let (size, metadata, title, binary, unread) = {
            let repo = repo.lock().unwrap();
            let blob = repo.find_blob(*blob_id)?;
            let size = blob.size();
            // Names the note in what `extract_listing` warns about it, which it cannot itself.
            let _entry = tracing::warn_span!("entry", path = %path.display()).entered();
            let (metadata, title, unread) = extract_listing(blob.content(), &mime_type);
            (size, metadata, title, std::str::from_utf8(blob.content()).is_err(), unread)
        };
        // Every changed path should have been attributed; fall back to HEAD's own time rather
        // than dropping the entry from the listing if some path was not.
        let when = times.get(path).copied().unwrap_or_else(|| {
            tracing::warn!("No commit attributed {:?}; using HEAD's time.", path);
            FileTime { time: head_time, bulk_only: false }
        });
        rows.push((path.clone(), *blob_id, size, mime_type, metadata, title, when, binary, unread));
    }

    let mut tx = conn.begin().await?;
    for path in &delta.deleted {
        sqlx::query("DELETE FROM entry WHERE path = ?;")
            .bind(path.to_str())
            .execute(&mut *tx)
            .await
            .context("Failed to delete an entry")?;
    }
    for (path, blob_id, size, mime_type, metadata, title, when, binary, unread) in rows {
        sqlx::query("
                INSERT INTO entry VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                    ON CONFLICT(path) DO UPDATE SET
                        blob_id = excluded.blob_id,
                        size = excluded.size,
                        mime_type = excluded.mime_type,
                        metadata = excluded.metadata,
                        title = excluded.title,
                        time = excluded.time,
                        tz_offset = excluded.tz_offset,
                        binary = excluded.binary,
                        bulk_only = excluded.bulk_only,
                        unread = excluded.unread;
            ")
            .bind(path.to_str())
            .bind(blob_id.to_string())
            .bind(size as i64)
            .bind(mime_type)
            .bind(serde_json::to_string(&metadata).expect("extract_listing keeps only what JSON can hold"))
            .bind(title)
            .bind(when.time.seconds())
            .bind(when.time.offset_minutes() * 60)
            .bind(binary)
            .bind(when.bulk_only)
            .bind(serde_json::to_string(&unread).expect("a list of strings is JSON"))
            .execute(&mut *tx)
            .await
            .context("Failed to upsert an entry")?;
    }
    // The commit id moves in the same transaction as the rows, so the cache never describes a
    // commit its contents do not match.
    sqlx::query("INSERT INTO cache_state VALUES ('commit_id', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value;")
        .bind(head.to_string())
        .execute(&mut *tx)
        .await
        .context("Failed to record the latest commit ID of the cache")?;
    tx.commit().await.context("COMMIT should succeed")?;

    tracing::info!(
        "Entry cache synced to {}: {} changed, {} deleted, in {:.2?}",
        head,
        delta.changed.len(),
        delta.deleted.len(),
        started.elapsed(),
    );
    Ok(())
}

/// When a file was last written, as the listing dates it.
#[derive(Clone, Copy, Debug)]
struct FileTime {
    time: git2::Time,
    /// Only commits `is_bulk_commit` marks ever wrote it, so `time` is the newest of them: a later
    /// bulk commit takes its place, where a real edit's time would stand.
    bulk_only: bool,
}

/// The blob and time the cache holds for a path, by path.
type RecordedRows = HashMap<PathBuf, (Oid, FileTime)>;

/// The blob and time the cache holds for each of `paths` it has a row for.
async fn recorded_rows(
    conn: &mut SqliteConnection,
    paths: HashSet<PathBuf>,
) -> Result<RecordedRows> {
    let mut rows = HashMap::with_capacity(paths.len());
    for path in paths {
        let Some(name) = path.to_str() else {
            continue;
        };
        let row: Option<(String, i64, i64, bool)> =
            sqlx::query_as("SELECT blob_id, time, tz_offset, bulk_only FROM entry WHERE path = ?;")
                .bind(name)
                .fetch_optional(&mut *conn)
                .await
                .context("Failed to read a recorded entry")?;
        if let Some((blob_id, seconds, offset, bulk_only)) = row {
            if let Ok(blob_id) = Oid::from_str(&blob_id) {
                let time = git2::Time::new(seconds, (offset / 60) as i32);
                rows.insert(path, (blob_id, FileTime { time, bulk_only }));
            }
        }
    }
    Ok(rows)
}

async fn record_cache_commit(conn: &mut SqliteConnection, head: Oid) -> Result<()> {
    sqlx::query("INSERT INTO cache_state VALUES ('commit_id', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value;")
        .bind(head.to_string())
        .execute(&mut *conn)
        .await
        .context("Failed to record the latest commit ID of the cache")?;
    Ok(())
}

async fn get_notes(
    extract::State(state): extract::State<AppState>,
) -> Json<Vec<ListEntry>> {
    tracing::debug!("get_notes");
    Json(state.get_entries(None).await.unwrap().1)
}

async fn find_entry_blob(
    state: &AppState,
    path: &str,
) -> Option<(Oid, Vec<u8>)> {
    entry_blob(&state.repo.lock().unwrap(), path)
}

fn entry_blob(repo: &Repository, path: &str) -> Option<(Oid, Vec<u8>)> {
    let tree = repo.head().ok()?.peel_to_tree().ok()?;
    let entry = tree.get_path(Path::new(path)).ok()?;
    let blob = repo.find_blob(entry.id()).ok()?;
    // Reads and checked writes identify the file's contents, independently of other commits.
    Some((blob.id(), blob.content().to_vec()))
}

fn content_response(content: Vec<u8>, path: &Path) -> Response {
    let mut res = content.into_response();
    if let Some(mime) = mime_guess::from_path(path).first() {
        res.headers_mut().insert(
            header::CONTENT_TYPE,
            mime.as_ref().parse().unwrap(),
        );
    }
    res
}

async fn get_notes_path(
    extract::Path(path): extract::Path<String>,
    extract::State(state): extract::State<AppState>,
) -> Response {
    tracing::debug!("get_notes_path");

    if let Some((_, content)) = find_entry_blob(&state, &path).await {
        content_response(content, path.as_ref())
    }
    else {
        StatusCode::NOT_FOUND.into_response()
    }
}

/// What a save answers with: the text moried wrote, where that is not the text it was sent.
#[derive(Debug, Serialize)]
struct NoteSaved {
    content: Option<String>,
}

async fn put_notes_path(
    extract::Path(path): extract::Path<String>,
    extract::State(state): extract::State<AppState>,
    Json(note_save): Json<NoteSave>,
) -> Response {
    tracing::debug!("put_notes_path");
    tracing::debug!("{:?}", note_save);

    // A rename is `POST /v2/renames`, which gives a file another name where it stands.
    let NoteSave::Save { content: sent, message, expected_etag } = note_save;
    let written = if let Some(expected) = expected_etag {
        match state.save_note_checked(&path, sent.as_bytes(), &message, &expected).await {
            Ok(Some(commit)) => Ok(Some(commit)),
            Ok(None) => return StatusCode::PRECONDITION_FAILED.into_response(),
            Err(error) => Err(error),
        }
    }
    else {
        state.save_note(&path, sent.as_bytes(), &message).await.map(Some)
    };

    match written {
        // The version a save leaves, for a client saving again to check against, and the text
        // where moried wrote other than it was sent, as it does a note's `created_at`. Both are
        // read from the commit the save made: reading the note back would find whatever has
        // landed since, and take that for its own.
        Ok(Some(commit)) => match state.written(commit, &path) {
            Ok((blob, content)) => {
                let content = String::from_utf8(content).ok().filter(|content| *content != sent);
                v2::attach_oid(Json(&NoteSaved { content }).into_response(), blob)
            },
            Err(e) => {
                tracing::error!("Failed to read back {}: {:?}", path, e);
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            },
        },
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) if e.downcast_ref::<creation::Refused>().is_some() => {
            tracing::info!("Refused to write {}: {:#}", path, e);
            (StatusCode::CONFLICT, e.to_string()).into_response()
        },
        Err(e) if e.downcast_ref::<models::PathConflict>().is_some() => {
            tracing::info!("Refused to write {}: {:#}", path, e);
            (StatusCode::CONFLICT, e.to_string()).into_response()
        },
        Err(e) if e.downcast_ref::<models::BadPath>().is_some() => {
            tracing::info!("Refused to write {}: {:#}", path, e);
            (StatusCode::BAD_REQUEST, e.to_string()).into_response()
        },
        // A save that would change the task tree as only the task tools do.
        Err(e) if e.downcast_ref::<note_moves::Refused>().is_some() => {
            tracing::info!("Refused to write {}: {:#}", path, e);
            (StatusCode::CONFLICT, e.to_string()).into_response()
        },
        Err(e) => {
            tracing::error!("Failed to write {}: {:?}", path, e);
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        },
    }
}

#[derive(Debug, Deserialize)]
struct Deletion {
    /// The version to delete, however it is spelt (`models::version_named`): a file at another is
    /// left, with 412. In the query rather than an `If-Match` header, which the browser would have
    /// to be allowed to send.
    version: Option<String>,
}

async fn delete_notes_path(
    extract::Path(path): extract::Path<String>,
    extract::Query(deletion): extract::Query<Deletion>,
    extract::State(state): extract::State<AppState>,
) -> Response {
    tracing::debug!("delete_notes_path");

    match state.delete_note(&path, &format!("Delete {}", &path), deletion.version.as_deref()).await {
        Ok(Some(_)) => Json(&true).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) if e.downcast_ref::<models::Stale>().is_some() => StatusCode::PRECONDITION_FAILED.into_response(),
        Err(e) if e.downcast_ref::<note_moves::Refused>().is_some() => (StatusCode::CONFLICT, e.to_string()).into_response(),
        Err(e) => {
            tracing::error!("Failed to delete {}: {:?}", path, e);
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        },
    }
}

/// Write `bytes` to `path` so that a reader finds the whole of them or no file at all.
///
/// The image cache serves a file for as long as it is there, unchecked, so one cut short -- by
/// moried stopping, a full disk or the machine going down -- would be served truncated from then on,
/// and a request arriving during the write would be served the part written so far. A temporary
/// file beside it, renamed over it once complete, is never seen half-written, and one left behind
/// is at no path anything reads. It is synced before the rename: otherwise the rename can reach the
/// disk before the data does, and a power cut leaves an empty file at the path. Blocking, for
/// `spawn_blocking`.
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    let directory = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(directory)?;
    let mut partial = tempfile::Builder::new()
        .prefix(".partial-")
        // As `fs::write` creates a file, rather than the owner-only mode of a temporary one.
        .permissions(std::fs::Permissions::from_mode(0o666))
        .tempfile_in(directory)?;
    partial.write_all(bytes)?;
    partial.as_file().sync_all()?;
    partial.persist(path).map(|_| ()).map_err(|error| error.error)
}

/// The largest image served as it is. A conversion saves little of one so small, and most are icons
/// or line drawings, which come out of it blurred and in other colours.
const SMALL_IMAGE: usize = 32 * 1024;

/// Whether an image is served as the file it is: a small one of a type every browser draws, and an
/// ICO of any size, as it holds one icon in several sizes and is converted to an animation of them.
/// An SVG is converted, as a browser given its address would run a script in it.
fn is_served_whole(content: &[u8], path: &Path) -> bool {
    mime_guess::from_path(path).first().is_some_and(|mime| match mime.essence_str() {
        "image/x-icon" => true,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif" | "image/bmp" => content.len() <= SMALL_IMAGE,
        _ => false,
    })
}

/// How many images are converted at once, each by a process of its own. A page may show dozens, which
/// is more than a small server has room to convert at once.
static CONVERSIONS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// The image converted before, where the cache holds it.
async fn converted_before(cache_path: &Path) -> Option<Response> {
    let mut res = tokio::fs::read(cache_path).await.ok()?.into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("image/webp"));
    Some(res)
}

async fn serve_image_content(content: Vec<u8>, path: &Path) -> Response {
    if is_served_whole(&content, path) {
        return content_response(content, path);
    }

    // Build cache path
    let cache_root = PathBuf::from(env::var("MORIED_IMAGE_CACHE_DIR")
        .expect("MORIED_IMAGE_CACHE_DIR must be set"));
    let hash = Sha1::digest(&content);
    let mut buf = [0u8; 40];
    let hex = base16ct::lower::encode_str(&hash, &mut buf).unwrap();
    let cache_path = cache_root.join(&hex);

    if let Some(res) = converted_before(&cache_path).await {
        return res;
    }
    let _turn = CONVERSIONS.acquire().await;
    // Another request for it may have had the turn before this one.
    if let Some(res) = converted_before(&cache_path).await {
        return res;
    }

    // Otherwise write a temp file, call `convert`, cache & serve
    let tmp_dir = tempdir().unwrap();
    let tmp_file_path = tmp_dir.path().join(path.file_name().unwrap());
    tokio::fs::write(&tmp_file_path, &content).await.unwrap();

    let output = Command::new("convert")
        .arg(&tmp_file_path)
        .arg("-quality")
        .arg("1")
        .arg("webp:-")
        // It leaves the files it keeps the pixels of a large image in as it is stopped.
        .env("MAGICK_TEMPORARY_PATH", tmp_dir.path())
        .stdout(Stdio::piped())
        // The turn of a client that has disconnected goes to another, and its process must not go on
        // beside that one's.
        .kill_on_drop(true)
        .spawn()
        .unwrap()
        .wait_with_output()
        .await
        .unwrap();

    if output.status.success() {
        // The image is served whether or not it could be cached.
        let image = output.stdout.clone();
        match tokio::task::spawn_blocking(move || write_atomically(&cache_path, &image)).await {
            Ok(Ok(())) => (),
            Ok(Err(e)) => tracing::warn!("Failed to cache the converted {}: {:?}", path.display(), e),
            Err(e) => tracing::warn!("Failed to cache the converted {}: {:?}", path.display(), e),
        }

        let mut res = output.stdout.into_response();
        res.headers_mut().insert(
            header::CONTENT_TYPE,
            "image/webp".parse().unwrap(),
        );
        res
    } else {
        unconverted_response(content, &path)
    }
}

/// An image that could not be converted, as the file it is. A browser given the address of an SVG
/// runs the scripts in it, as the web app's own where one server serves both, and one from elsewhere
/// may have been made impossible to convert on purpose, so the browser is told to run none.
fn unconverted_response(content: Vec<u8>, path: &Path) -> Response {
    let mut res = content_response(content, path);
    res.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox"));
    res
}

async fn get_files_path(
    extract::Path(path): extract::Path<String>,
    extract::State(state): extract::State<AppState>,
) -> Response {
    tracing::debug!("get_files_path");

    if let Some((_, content)) = find_entry_blob(&state, &path).await {
        match mime_guess::from_path::<&Path>(path.as_ref()).first() {
            Some(mime) if mime.type_() == "image" => {
                serve_image_content(content, path.as_ref()).await
            },
            _ => content_response(content, path.as_ref()),
        }
    }
    else {
        StatusCode::NOT_FOUND.into_response()
    }
}

/// The most one upload may carry, all its files together.
const UPLOAD_LIMIT: usize = 16 * 1024 * 1024;

/// An upload that could not be read, answered with the status axum gives it: one too large is a
/// 413, which a bare 400 left the upload menu to show as "Request failed with status code 400".
fn unreadable_upload(error: &extract::multipart::MultipartError) -> Response {
    let status = error.status();
    let reason = if status == StatusCode::PAYLOAD_TOO_LARGE {
        format!("The upload is larger than the {} MiB moried takes at once", UPLOAD_LIMIT / 1024 / 1024)
    }
    else {
        error.body_text()
    };
    (status, reason).into_response()
}

async fn post_files(
    extract::State(state): extract::State<AppState>,
    mut multipart: extract::Multipart,
) -> Response {
    tracing::debug!("post_files_path");

    let mut files = Vec::new();
    let mut uuids = Vec::new();
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(e) => {
                tracing::error!("Failed to read the upload: {:?}", e);
                return unreadable_upload(&e);
            },
        };
        tracing::debug!("{:?}", field);

        let (Some(uuid), Some(filename)) = (
            field.name().map(str::to_owned),
            field.file_name().map(|name| name.as_bytes().to_vec()),
        ) else {
            tracing::error!("An uploaded part carries no name or no filename");
            return StatusCode::BAD_REQUEST.into_response();
        };
        let data = match field.bytes().await {
            Ok(data) => data,
            Err(e) => {
                tracing::error!("Failed to read the part {}: {:?}", uuid, e);
                return unreadable_upload(&e);
            },
        };

        files.push((filename, data.to_vec()));
        uuids.push(uuid);
    }

    let outcomes = match state.save_files(&files, None).await {
        Ok((_, outcomes)) => outcomes,
        Err(e) => {
            tracing::error!("Failed to commit the upload: {:?}", e);
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        },
    };

    let result = uuids.into_iter()
        .zip(outcomes)
        .map(|(uuid, outcome)| (uuid, outcome.status(), outcome.reason().map(str::to_owned)))
        .collect::<Vec<_>>();
    Json(result).into_response()
}

fn get_frontmatter_node(node: &markdown::mdast::Node) -> Option<&markdown::mdast::Node> {
    use markdown::mdast::Node;
    node.children().and_then(|children| children.get(0)).and_then(|first_child_node| {
        match first_child_node {
            Node::Yaml(_) | Node::Toml(_) => {
                Some(first_child_node)
            },
            _ => {
                None
            },
        }
    })
}

fn get_first_toplevel_rank1_heading(node: &markdown::mdast::Node) -> Option<&markdown::mdast::Node> {
    use markdown::mdast::Node;
    if let Node::Root(root) = node {
        for child in root.children.iter() {
            if let Node::Heading(heading) = child {
                if heading.depth == 1 {
                    return Some(child);
                }
            }
        }
        None
    }
    else {
        None
    }
}

/// The Markdown tree of a note, as the listing and the search index read one: GFM with
/// frontmatter.
///
/// `None` where markdown-rs panics instead, as it does, 1.0.0 too, on two kinds of note: one
/// whose frontmatter is still being written, its fence unclosed and its last line an unfinished
/// list item or block quote, such as `---\ntags:\n- a`; and one with a list item holding an
/// unclosed code fence or HTML block before an item of the other kind of list, such as
/// ``1. ```\n- c\n``. The sync and the search index parse notes before moried listens, so one
/// such note would keep moried from starting; and after that, both parse while they hold the
/// repository's lock, which a panic would leave poisoned for every request that reads the
/// repository.
fn markdown_tree(source: &str) -> Option<markdown::mdast::Node> {
    let mut options = markdown::ParseOptions::gfm();
    options.constructs.frontmatter = true;
    PARSING.set(true);
    // Asserted, because `ParseOptions` can hold callbacks, which `gfm()` leaves unset: the parser
    // only reads what it is given, so a panic leaves nothing of ours half-changed.
    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| markdown::to_mdast(source, &options)));
    PARSING.set(false);
    match parsed {
        Ok(tree) => tree.ok(),
        Err(_) => {
            tracing::warn!(
                "The Markdown parser panicked on a note, which is read without its Markdown structure: {}",
                PARSER_PANIC.take().unwrap_or_default(),
            );
            None
        },
    }
}

thread_local! {
    /// Whether `markdown_tree` is parsing on this thread, so a panic here is one it catches.
    static PARSING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What the panic hook made of the last such panic, for `markdown_tree` to warn with.
    static PARSER_PANIC: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Keeps the panics `markdown_tree` catches off stderr, and leaves every other panic as it was.
///
/// Rust's own hook prints every panic, caught or not, without a timestamp and past `RUST_LOG`:
/// in a log, a note the parser panics on would read as a crash after each sync and index build,
/// though moried goes on. The hook is the whole process's, so it asks the thread whether the panic
/// is one of the parser's, rather than being swapped out around each parse, which would race with
/// a panic on another thread.
fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !PARSING.get() {
            return default(info);
        }
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .map(|message| message.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let place = info
            .location()
            .map(|location| format!(" at {}:{}", location.file(), location.line()))
            .unwrap_or_default();
        PARSER_PANIC.set(Some(format!("{message}{place}")));
    }));
}

/// The tree of a note's frontmatter alone, for a note whose body markdown-rs panics on.
///
/// The frontmatter is what the listing knows a note by -- its task, tags and events -- and closed,
/// it is not what markdown-rs panics on: the body after it is. So the note is parsed again up to
/// the end of its closing fence, found as markdown-rs finds one: the three `-` or `+` the opening
/// fence has, then only spaces or tabs to the end of the line. The title stays with the body.
fn frontmatter_tree(text: &str) -> Option<markdown::mdast::Node> {
    let mut lines = text.split_inclusive('\n');
    let opening = lines.next()?;
    let marker = ["---", "+++"].into_iter().find(|marker| is_fence(opening, marker))?;
    let mut end = opening.len();
    for line in lines {
        end += line.len();
        if is_fence(line, marker) {
            return markdown_tree(&text[..end]);
        }
    }
    None
}

/// Whether `line` is a frontmatter fence of `marker` as markdown-rs reads one: the marker, then
/// only spaces or tabs to the end of the line.
pub(crate) fn is_fence(line: &str, marker: &str) -> bool {
    line.trim_end_matches(['\n', '\r'])
        .strip_prefix(marker)
        .is_some_and(|rest| rest.trim_end_matches([' ', '\t']).is_empty())
}

/// Extract YAML frontmatter and the first top-level `#` heading from a blob.
#[cfg(test)]
fn extract_metadata(blob: &[u8], mime_type: &str) -> (Option<serde_yaml::Value>, Option<String>) {
    let (metadata, title, _) = extract_listing(blob, mime_type);
    (metadata, title)
}

/// How the fences around a note's frontmatter are read differently by the listing, which reads
/// them as markdown-rs does, and by the other readers of the note's own text: moried's tools
/// (`mcp::frontmatter::Note::parse`) open and close only on a line that is `---` alone, and refuse
/// to edit a note the listing reads otherwise (`mcp::frontmatter::check_fences`), and the web app's editors (`editFrontmatter`) open on `---` alone and
/// close on `---` with trailing blanks allowed. Each reader is left as it is; a note they part ways
/// on is reported, for its author to write the fence every one of them reads.
///
/// A closing `...` is reported whatever the tools make of it, since neither the listing nor the web
/// app ever takes it for the end. A fence the listing never closes is not: then no reader finds
/// frontmatter there, and they agree.
fn fence_problems(text: &str) -> Vec<String> {
    let unmarked = text.strip_prefix('\u{feff}');
    let mut lines = unmarked.unwrap_or(text).split_inclusive('\n');
    let Some(opening) = lines.next().filter(|line| is_fence(line, "---")) else {
        return Vec::new();
    };
    let opening = opening.strip_suffix('\n').unwrap_or(opening);
    // The tools close on the first line that is `---` or `...`, which may come before the
    // listing's close or where it finds none.
    let mut dotted = false;
    let mut closing = None;
    for line in lines {
        let line = line.strip_suffix('\n').unwrap_or(line);
        if is_fence(line, "---") {
            closing = Some(line);
            break;
        }
        dotted |= line == "...";
    }
    if unmarked.is_some() {
        return match closing {
            Some(_) => vec![
                "The frontmatter follows a byte order mark, which the listing passes over and \
                 moried's tools do not: they find no frontmatter. Remove the mark."
                    .to_owned(),
            ],
            None => Vec::new(),
        };
    }
    if opening.trim_end_matches('\r') != "---" {
        return match closing {
            Some(_) => vec![
                "The opening `---` has blanks after it, which the listing allows and moried's tools \
                 and the web app's editors do not: they find no frontmatter. Remove them."
                    .to_owned(),
            ],
            None => Vec::new(),
        };
    }
    // The tools refuse a note opened in CRLF in so many words: only blanks before its line ending,
    // above, would go unsaid.
    if opening.ends_with('\r') {
        return Vec::new();
    }
    if dotted {
        return vec![
            "The frontmatter ends with `...`, which the listing and the web app do not take for its \
             end: they read no frontmatter, or read on to a later `---`. End it with `---`."
                .to_owned(),
        ];
    }
    match closing {
        Some(line) if line != "---" && !line.ends_with('\r') => vec![
            "The closing `---` has blanks after it, which the listing and the web app allow and \
             moried's tools do not: they read on past it. Remove them."
                .to_owned(),
        ],
        _ => Vec::new(),
    }
}

/// Extract YAML frontmatter, the first top-level `#` heading, and what some reader does not take
/// of the frontmatter as the listing gives it, from a blob.
///
/// `mime_type` gates the markdown parse. Images are skipped even when their bytes are valid
/// UTF-8, which SVG's are: parsing a multi-megabyte SVG as GFM markdown costs seconds and can
/// never yield frontmatter or a heading. In a repository with many of them that took 5 s of a cold
/// rebuild.
fn extract_listing(blob: &[u8], mime_type: &str) -> (Option<serde_yaml::Value>, Option<String>, Vec<String>) {
    if mime_type.starts_with("image/") {
        return (None, None, Vec::new());
    }
    if let Ok(text) = std::str::from_utf8(blob) {
        let mut unread = fence_problems(text);
        if let Some(node) = markdown_tree(text).or_else(|| frontmatter_tree(text)) {
            let error_metadata = |message: String| {
                let mut mapping = serde_yaml::Mapping::new();
                mapping.insert("error".into(), message.into());
                Some(serde_yaml::Value::Mapping(mapping))
            };
            let metadata = if let Some(markdown::mdast::Node::Yaml(yaml_node)) = get_frontmatter_node(&node) {
                match serde_yaml::from_str::<serde_yaml::Value>(&yaml_node.value) {
                    Ok(doc) => {
                        tracing::debug!("parsed YAML metadata: {:?}", &doc);
                        let mut left_out = Vec::new();
                        let doc = listable(doc, None, &mut left_out);
                        for warning in &left_out {
                            tracing::warn!("{}", warning);
                        }
                        // What the listing leaves out, every reader of it misses without a word
                        // anywhere but this log.
                        unread.extend(left_out);
                        // Read back as the listing reads it, so whatever the sync stores the
                        // listing can read: YAML nested 127 deep is within serde_yaml's limit
                        // but past serde_json's, and every read of a row it could not read
                        // would fail. `doc` itself is what is stored, not what was read back:
                        // serde_json reads some floats back a digit off what it wrote.
                        match serde_json::to_string(&doc).and_then(|text| serde_json::from_str::<serde_yaml::Value>(&text)) {
                            Ok(_) => Some(doc),
                            Err(err) => error_metadata(format!("The frontmatter cannot be listed: {}", err)),
                        }
                    },
                    Err(err) => {
                        tracing::debug!("failed to parse YAML metadata: {:?}", &err);
                        error_metadata(format!("{}", err))
                    },
                }
            }
            else {
                None
            };
            let title = get_first_toplevel_rank1_heading(&node).map(|heading_node| heading_node.to_string());
            (metadata, title, unread)
        }
        else {
            (None, None, unread)
        }
    }
    else {
        (None, None, Vec::new())
    }
}

/// The name the listing gives a frontmatter key (`listable`), which the web app and list_events
/// name an event by, or what the key is where it can give none, for the warning about it.
pub(crate) fn listed_key(key: &serde_yaml::Value) -> Result<String, String> {
    use serde_yaml::Value;

    match key {
        Value::String(name) => Ok(name.clone()),
        Value::Bool(flag) => Ok(flag.to_string()),
        // Not as `Number` displays itself, which is not always serde_json's spelling: `1e16` is
        // `1e+16` to serde_json.
        Value::Number(number) if number.is_finite() => {
            serde_json::to_string(number).map_err(|_| format!("`{number}`"))
        },
        Value::Number(number) => Err(format!("`{number}`")),
        Value::Null => Err("a null key".to_owned()),
        Value::Sequence(_) => Err("a list key".to_owned()),
        Value::Mapping(_) => Err("a mapping key".to_owned()),
        Value::Tagged(tagged) => Err(format!("a key tagged `{}`", tagged.tag)),
    }
}

/// `value` as the listing can hold it: the cache stores metadata as JSON, whose keys are strings.
///
/// A key is named as serde_json writes it, so frontmatter the cache could already hold is listed
/// as it was. A key it cannot name -- null (`~:`), a list or mapping, a tagged one, `.nan` -- is
/// left out with its value, rather than taking the rest with it: the note's task, tags and other
/// events stay in the listing, as the web app, which reads them from the note itself, still shows
/// them. Of two keys named alike, such as `1` and `"1"`, the later value is kept, as JavaScript
/// keeps it. Each key left out adds the warning to give about it to `left_out`, saying where it
/// was: `at` is where `value` is, `None` at the top level.
fn listable(value: serde_yaml::Value, at: Option<&str>, left_out: &mut Vec<String>) -> serde_yaml::Value {
    use serde_yaml::Value;

    let within = |name: &str| match at {
        None => name.to_owned(),
        Some(at) => format!("{at}.{name}"),
    };
    let place = match at {
        None => "at the top level".to_owned(),
        Some(at) => format!("in `{at}`"),
    };
    match value {
        Value::Mapping(mapping) => {
            let mut listed = serde_yaml::Mapping::with_capacity(mapping.len());
            for (key, value) in mapping {
                match listed_key(&key) {
                    Ok(name) => {
                        let value = listable(value, Some(&within(&name)), left_out);
                        if listed.insert(Value::String(name.clone()), value).is_some() {
                            left_out.push(format!(
                                "The listing keeps only the later of two frontmatter keys named \
                                 `{name}` {place}, as JSON holds one: rename one to keep both",
                            ));
                        }
                    },
                    Err(key) => left_out.push(format!(
                        "The listing leaves out {key} {place}, a frontmatter key JSON cannot hold, \
                         with its value: quote or rename the key to keep it",
                    )),
                }
            }
            Value::Mapping(listed)
        },
        Value::Sequence(sequence) => Value::Sequence(
            sequence
                .into_iter()
                .enumerate()
                .map(|(index, item)| listable(item, Some(&within(&index.to_string())), left_out))
                .collect(),
        ),
        Value::Tagged(tagged) => {
            let serde_yaml::value::TaggedValue { tag, value } = *tagged;
            Value::Tagged(Box::new(serde_yaml::value::TaggedValue { tag, value: listable(value, at, left_out) }))
        },
        scalar => scalar,
    }
}

/// Search notes for a given query with `git grep`.
pub async fn post_notes(
    extract::State(state): extract::State<AppState>,
    Json(query): Json<GrepQuery>,
) -> impl IntoResponse {
    if query.pattern.trim().is_empty() || query.pattern.len() > 2048 {
        return (
            StatusCode::BAD_REQUEST,
            "Query must contain 1–2,048 UTF-8 bytes.",
        ).into_response();
    }
    let git_dir = env::var("MORIED_GIT_DIR").unwrap();
    let revision = match state.head_commit_id() {
        Ok(revision) => revision.to_string(),
        Err(err) => {
            tracing::error!("Could not resolve the Grep snapshot: {:?}", err);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Search is temporarily unavailable.",
            ).into_response();
        },
    };
    match grep_bare_repo(&git_dir, &query.pattern, &revision).await {
        Ok(matches) => Json(matches).into_response(),
        Err(GrepBareError::Invalid) => (
            StatusCode::BAD_REQUEST,
            "The Grep pattern is invalid.",
        ).into_response(),
        Err(GrepBareError::Internal(err)) => {
            tracing::error!("git grep failed: {:?}", err);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Grep could not be completed.",
            ).into_response()
        },
    }
}

enum GrepBareError {
    Invalid,
    Internal(anyhow::Error),
}

async fn grep_bare_repo(
    git_dir: &str,
    pattern: &str,
    revision: &str,
) -> Result<Vec<models::GrepMatch>, GrepBareError> {
    let output = git::command(git_dir)
        .arg("grep")
        .arg("--line-number")
        .arg("--null")
        .arg("-I")  // Don’t match the pattern in binary files
        .arg("-e")
        .arg(pattern)
        .arg(revision)
        .arg("--")
        // As grep mode runs it, or this route would still match a byte where the pattern says a
        // character, and report a malformed pattern as a failure of its own.
        .env("LC_ALL", search::GREP_LOCALE)
        .output()
        .await
        .map_err(|err| GrepBareError::Internal(err.into()))?;

    if output.status.code() == Some(1) {
        return Ok(Vec::new());
    }
    if !output.status.success() {
        if search::is_invalid_pattern(&String::from_utf8_lossy(&output.stderr)) {
            return Err(GrepBareError::Invalid);
        }
        return Err(GrepBareError::Internal(anyhow::anyhow!(
            "git grep exited {:?}",
            output.status.code(),
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut results = Vec::new();

    for line in stdout.lines() {
        let mut parts = line.split('\0');

        let file = match parts.next() {
            Some(f) => f.strip_prefix(&format!("{revision}:")).unwrap_or(f),
            None => continue,
        };

        let line_no = match parts.next().and_then(|s| s.parse::<usize>().ok()) {
            Some(n) => n,
            None => continue,
        };

        let content = match parts.next() {
            Some(c) => c.to_string(),
            None => continue,
        };

        results.push(GrepMatch {
            file: file.to_string(),
            line: line_no,
            content,
        });
    }

    Ok(results)
}

mod v2 {
    use super::*;
    use anyhow::bail;
    use std::env;

    #[derive(Deserialize, Serialize)]
    pub struct AssessmentRequest {
        /// What to look for and how to word the answer. Sent with each request rather than kept
        /// here, so the web app holds the only copy of the default and can let the user word
        /// their own. Empty from a client that sends none.
        #[serde(default)]
        pub instructions: String,
        #[serde(flatten)]
        pub task: AssessedTask,
    }

    /// The task as the model is shown it.
    #[derive(Deserialize, Serialize)]
    pub struct AssessedTask {
        pub ancestor_titles: Option<Vec<String>>,
        pub title: String,
        pub tags: Option<Vec<String>>,
        pub status: Option<serde_json::Value>,
        pub importance: Option<String>,
        pub available_from: Option<String>,
        pub due_by: Option<String>,
        pub deadline: Option<String>,
        pub note: Option<String>,
    }

    #[derive(Serialize, Deserialize)]
    pub struct AssessmentResponse {
        pub quality_score: f32,
        pub suggestions: Vec<String>,
        pub feedback: String,
        pub note_suggestions: Vec<String>,
    }

    #[derive(Deserialize)]
    struct OpenAIResponse {
        choices: Vec<OpenAIChoice>,
    }

    #[derive(Deserialize)]
    struct OpenAIChoice {
        message: OpenAIMessage,
    }

    #[derive(Deserialize)]
    struct OpenAIMessage {
        content: String,
    }

    #[derive(Serialize)]
    struct OpenAIRequest {
        model: String,
        messages: Vec<ChatMessage>,
        #[serde(skip_serializing_if = "Option::is_none")]
        response_format: Option<serde_json::Value>,
    }

    #[derive(Serialize)]
    pub struct ChatMessage {
        pub role: String,
        pub content: String,
    }

    /// Send a chat completion request to the provider and return the assistant's
    /// message content verbatim, in `response_format` where one is given.
    async fn chat_completion(
        client: &reqwest::Client,
        messages: Vec<ChatMessage>,
        response_format: Option<serde_json::Value>,
    ) -> Result<String> {
        let openai_api_key = env::var("MORIED_OPENAI_API_KEY")
            .context("MORIED_OPENAI_API_KEY environment variable not set")?;
        let model = env::var("MORIED_OPENAI_MODEL")
            .context("MORIED_OPENAI_MODEL environment variable not set")?;

        let openai_request = OpenAIRequest {
            model,
            messages,
            response_format,
        };

        let response = client
            .post("https://api.openai.com/v1/chat/completions")
            .header("Authorization", format!("Bearer {}", openai_api_key))
            .header("Content-Type", "application/json")
            // The shared client has no timeout, so bound this request only: a hung
            // provider call must not pin a connection forever.
            .timeout(time::Duration::from_secs(120))
            .json(&openai_request)
            .send()
            .await
            .context("Failed to send request to OpenAI")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("OpenAI API error {}: {}", status, error_text));
        }

        let openai_response: OpenAIResponse = response
            .json()
            .await
            .context("Failed to parse OpenAI response")?;

        let content = openai_response
            .choices
            .into_iter()
            .next()
            .map(|choice| choice.message.content)
            .ok_or_else(|| anyhow::anyhow!("No response from OpenAI"))?;

        Ok(content)
    }

    /// The messages that ask for an assessment. The instructions come from the web app, so the
    /// shape of the answer, which moried parses, is set here rather than among them, and held to
    /// by `assessment_response_format`.
    pub(crate) fn assessment_messages(request: &AssessmentRequest, today: &str) -> Result<Vec<ChatMessage>> {
        let context_part = match request.task.ancestor_titles.as_deref() {
            Some(ancestors) if !ancestors.is_empty() => format!(
                "\n\nTask hierarchy context (from top-level to immediate parent):\n{}",
                ancestors.iter().enumerate()
                    .map(|(i, title)| format!("{}. <task-title>{}</task-title>", i + 1, title))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
            _ => String::new(),
        };

        // Build complete task information as JSON for the prompt
        let task_information = serde_json::to_string_pretty(&request.task)
            .context("Failed to serialize task information to JSON")?;

        let instructions = request.instructions.trim();
        let prompt = format!(
            "{}{}Today's date: {}\n\nTask Information (JSON):\n{}{}",
            instructions,
            if instructions.is_empty() { "" } else { "\n\n" },
            today,
            task_information,
            context_part
        );

        Ok(vec![
            ChatMessage {
                role: "developer".to_string(),
                content: r#"You assess a task in the user's task manager and suggest how to improve it. Any instructions before the task say what to look for.

The task is given as JSON containing:
- title: The main task description
- tags: Categories/labels associated with the task
- status: Current state of the task (todo, in_progress, waiting, etc.)
- importance: Optional judgement: low, medium or high; null or absent means unrated
- available_from: Earliest date/time work can begin
- due_by: Preferred completion date/time
- deadline: Hard deadline
- note: Any current notes about the task
- ancestor_titles: Hierarchical context (parent tasks)

Always respond with valid JSON of this shape, and nothing else:
{
  "quality_score": <real number between 0 and 10, where 10 is best>,
  "suggestions": ["improvement to the task 1", "suggestion 2", ...],
  "feedback": "overall assessment of the task",
  "note_suggestions": ["content to add to the task's note 1", "suggestion 2", ...]
}

Write note suggestions in GitHub Flavored Markdown, ready to add to the task's note."#.to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: prompt,
            },
        ])
    }

    /// The shape of an assessment, as Structured Outputs enforces it. Asked for in the prompt
    /// alone, the shape is the model's to keep or not: an answer in a code fence, or with a word
    /// before it, fails to parse, and the editor shows no assessment at all.
    pub(crate) fn assessment_response_format() -> serde_json::Value {
        let strings = serde_json::json!({ "type": "array", "items": { "type": "string" } });
        serde_json::json!({
            "type": "json_schema",
            "json_schema": {
                "name": "task_assessment",
                "strict": true,
                "schema": {
                    "type": "object",
                    "properties": {
                        "quality_score": { "type": "number" },
                        "suggestions": strings,
                        "feedback": { "type": "string" },
                        "note_suggestions": strings,
                    },
                    "required": ["quality_score", "suggestions", "feedback", "note_suggestions"],
                    "additionalProperties": false,
                },
            },
        })
    }

    /// The key an assessment is cached under: the whole request. The instructions are part of it,
    /// so an edited prompt is not answered with what the previous one produced.
    pub(crate) fn assessment_cache_key(request: &AssessmentRequest) -> Result<String> {
        let request_json = serde_json::to_string(request)
            .context("Failed to serialize request")?;
        let mut hasher = Sha1::new();
        hasher.update(request_json.as_bytes());
        Ok(format!("{:x}", hasher.finalize()))
    }

    pub async fn post_assess_task(
        extract::State(state): extract::State<AppState>,
        Json(request): Json<AssessmentRequest>,
    ) -> Result<Json<AssessmentResponse>, AppError> {
        let request_json = serde_json::to_string(&request)
            .context("Failed to serialize request")?;
        let request_hash = assessment_cache_key(&request)?;

        // Check cache first (cache entries older than 24 hours are considered stale)
        let cache_expiry_hours = env::var("MORIED_OPENAI_CACHE_HOURS")
            .unwrap_or_else(|_| "24".to_string())
            .parse::<i64>()
            .unwrap_or(24);
        let cache_expiry_seconds = cache_expiry_hours * 3600;
        let now = chrono::Utc::now().timestamp();

        if let Ok(cached_response) = sqlx::query(
            "SELECT response_data FROM openai_cache WHERE request_hash = ? AND created_at > ?;"
        )
        .bind(&request_hash)
        .bind(now - cache_expiry_seconds)
        .map(|row: sqlx::sqlite::SqliteRow| -> String {
            row.get("response_data")
        })
        .fetch_one(&state.cache_db)
        .await
        {
            tracing::debug!("Returning cached OpenAI response for hash: {}", request_hash);
            let assessment: AssessmentResponse = serde_json::from_str(&cached_response)
                .context("Failed to parse cached response")?;
            return Ok(Json(assessment));
        }

        // Cache miss or expired - make API call
        let client = &state.http_client;

        // Get today's date for context
        let today = Utc::now().format("%Y-%m-%d").to_string();

        let content = chat_completion(
            client,
            assessment_messages(&request, &today)?,
            Some(assessment_response_format()),
        ).await?;

        // Parse the JSON content from OpenAI response
        let assessment: AssessmentResponse = serde_json::from_str(&content)
            .context("Failed to parse OpenAI JSON response")?;

        // Cache the response
        let response_json = serde_json::to_string(&assessment)
            .context("Failed to serialize response for caching")?;

        if let Err(e) = sqlx::query(
            "INSERT INTO openai_cache (request_hash, request_data, response_data, created_at) VALUES (?, ?, ?, ?)
             ON CONFLICT(request_hash) DO UPDATE SET
                 response_data = excluded.response_data,
                 created_at = excluded.created_at;"
        )
        .bind(&request_hash)
        .bind(&request_json)
        .bind(&response_json)
        .bind(now)
        .execute(&state.cache_db_writer)
        .await
        {
            tracing::debug!("Failed to cache OpenAI response: {}", e);
            // Don't fail the request if caching fails, just log it
        } else {
            tracing::debug!("Cached OpenAI response with hash: {}", request_hash);
        }

        tracing::debug!("Task assessment: {:?}", assessment.feedback);
        Ok(Json(assessment))
    }

    #[derive(Deserialize)]
    pub struct AiActionRequest {
        pub prompt: String,
    }

    #[derive(Serialize)]
    pub struct AiActionResponse {
        pub text: String,
    }

    /// Run a user-defined prompt through the provider and return the result as-is.
    ///
    /// Deliberately uncached: re-running an action on the same input is allowed to
    /// produce a different result.
    pub async fn post_ai_action(
        extract::State(state): extract::State<AppState>,
        Json(request): Json<AiActionRequest>,
    ) -> Result<Json<AiActionResponse>, AppError> {
        let text = chat_completion(&state.http_client, vec![
            ChatMessage {
                role: "developer".to_string(),
                content: "You are a text-processing assistant embedded in a Markdown note editor. \
                          Output only the resulting text: no preamble, no explanation, no commentary, \
                          and no surrounding code fences unless the result is itself meant to be a code block. \
                          Format the output as GitHub Flavored Markdown. \
                          Reply in the same language as the input unless the instruction says otherwise.".to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: request.prompt,
            },
        ], None).await?;

        Ok(Json(AiActionResponse { text }))
    }

    #[derive(serde::Deserialize)]
    pub struct ImportedEventsQuery {
        pub start: String,
        pub end: String,
    }

    /// `.mory/calendars.yaml`, as far as the backend reads it.
    #[derive(Default)]
    pub(crate) struct CalendarConfig {
        /// The subscriptions as declared, each read on its own by `subscriptions`: a hand-written
        /// mistake in one must not cost the others, nor the categories and alarms set beside them.
        calendars: serde_yaml::Value,
        /// The event categories, keyed by id. Only the web app draws with them, so they are
        /// taken as whatever the file holds: a malformed block must not stop the imported events
        /// from loading.
        categories: serde_yaml::Value,
        /// When alarms ring where a note does not say: `timed`, `all_day`, and later the task
        /// dates. As lenient as `categories`, and for the same reason: an unusable value is no
        /// setting, and never a reason to lose the imported events.
        alarms: serde_yaml::Value,
    }

    impl CalendarConfig {
        /// What the configuration says alarms ring at where a note does not.
        pub(crate) fn alarm_defaults(&self) -> crate::alarms::Defaults {
            crate::alarms::Defaults::read(crate::alarms::Blocks {
                alarms: self.alarms.as_mapping(),
                categories: self.categories(),
            })
        }

        /// The `categories:` block as declared, or `None` when there is no usable one.
        pub(crate) fn categories(&self) -> Option<&serde_yaml::Mapping> {
            self.categories.as_mapping()
        }

        /// The `alarms:` block as declared, or `None` when there is no usable one.
        pub(crate) fn alarms(&self) -> Option<&serde_yaml::Mapping> {
            self.alarms.as_mapping()
        }

        /// The subscriptions moried can read, in the file's order, and one line for each it cannot,
        /// which is left out on its own. `calendarSubscriptionOf` in
        /// `frontend/src/calendar-configuration.ts` takes and leaves out the same ones, and
        /// `fixtures/calendar/configurations.yaml` holds the two to each other.
        pub(crate) fn subscriptions(&self) -> (Vec<CalendarSubscription>, Vec<String>) {
            let mut problems = Vec::new();
            let entries = match &self.calendars {
                serde_yaml::Value::Null => &[][..],
                serde_yaml::Value::Sequence(entries) => &entries[..],
                _ => {
                    problems.push("calendars: is not a list of subscriptions".to_owned());
                    &[][..]
                },
            };
            let mut subscriptions = Vec::new();
            for (index, entry) in entries.iter().enumerate() {
                match read_subscription(entry) {
                    Ok(subscription) => subscriptions.push(subscription),
                    Err(reason) => problems.push(format!("calendars[{index}]: {reason}")),
                }
            }
            (subscriptions, problems)
        }

        /// Each subscription as `imported_events` reports it, in the file's order, as if every
        /// feed had been read.
        #[cfg(test)]
        pub(crate) fn reports(self) -> Vec<CalendarReport> {
            self.subscriptions().0.into_iter().map(|subscription| subscription.report(None)).collect()
        }

        /// The ids of the configured event categories, in the file's order, as the web app reads
        /// them.
        pub(crate) fn category_ids(&self) -> Vec<String> {
            crate::alarms::configured_categories(self.categories()).map(|(id, _)| id).collect()
        }
    }

    /// One entry of `calendars:`, or why it is not a subscription: not a mapping, an `id` or a
    /// `url` that is not text, a `name` or a `color` that is neither text nor empty, or an
    /// `enabled` that is not `true` or `false`. Nothing else is read as a flag, `off` and `yes`
    /// included, since YAML reads those as text.
    pub(crate) fn read_subscription(entry: &serde_yaml::Value) -> Result<CalendarSubscription, String> {
        // Checked first: the derived reader would take a list positionally, as `[id, name, url]`,
        // which the web app does not.
        let Some(mapping) = entry.as_mapping() else {
            return Err("is not a mapping with an id and a url".to_owned());
        };
        // Nor would it read past a key that is not text, such as `2024:`, which names no field: it
        // fails the entry over one, where the web app reads the rest and reports the key as unread.
        let fields: serde_yaml::Mapping =
            mapping.iter().filter(|(key, _)| key.is_string()).map(|(key, value)| (key.clone(), value.clone())).collect();
        serde_yaml::from_value(serde_yaml::Value::Mapping(fields)).map_err(|e| {
            match entry.get("id").and_then(serde_yaml::Value::as_str) {
                Some(id) => format!("{id}: {e}"),
                None => e.to_string(),
            }
        })
    }

    #[derive(serde::Deserialize)]
    pub(crate) struct CalendarSubscription {
        id: String,
        #[serde(default)]
        name: Option<String>,
        url: String,
        #[serde(default)]
        color: Option<String>,
        #[serde(default = "default_true")]
        enabled: bool,
        /// What the calendar holds, in the user's words, for the MCP tools to hand on. Taken as
        /// whatever the file holds, as the categories are: a value that is not text describes
        /// nothing, and must not stop the calendar's events from loading.
        #[serde(default)]
        description: serde_yaml::Value,
    }

    impl CalendarSubscription {
        /// The calendar as a response reports it, with the error it was read with, if any.
        fn report(self, error: Option<String>) -> CalendarReport {
            let description =
                self.description.as_str().filter(|text| !text.trim().is_empty()).map(str::to_owned);
            CalendarReport {
                name: self.name.unwrap_or_else(|| self.id.clone()),
                id: self.id,
                color: self.color,
                description,
                error,
            }
        }
    }

    fn default_true() -> bool {
        true
    }

    #[derive(Serialize)]
    pub struct CalendarReport {
        pub id: String,
        pub name: String,
        pub color: Option<String>,
        /// What the calendar holds, as `.mory/calendars.yaml` describes it.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub description: Option<String>,
        /// `None` when the feed was read. A calendar that fails is reported here rather than
        /// failing the request, so one dead feed cannot blank the whole view.
        pub error: Option<String>,
    }

    #[derive(Serialize)]
    pub struct ImportedEventsResponse {
        pub calendars: Vec<CalendarReport>,
        pub events: Vec<crate::ical::ImportedEvent>,
        pub series: std::collections::BTreeMap<String, crate::ical::SeriesDefinition>,
        /// Set when some series hit the per-series occurrence cap, so the client can say the view
        /// is incomplete rather than quietly showing less than exists.
        pub truncated: bool,
        /// One line for each subscription in `.mory/calendars.yaml` that could not be read, and so
        /// was not asked for, as `CalendarConfig::subscriptions` words it. The web app reads the
        /// file itself and says the same; this is for the MCP tools, which do not.
        pub configuration_errors: Vec<String>,
    }

    /// Where the subscription list lives, alongside the app's other repository-held config.
    pub(crate) const CALENDARS_PATH: &str = ".mory/calendars.yaml";

    /// How long a fetched feed is served from the cache before it is revalidated.
    fn ical_cache_seconds() -> i64 {
        env::var("MORIED_ICAL_CACHE_MINUTES")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(60)
            * 60
    }

    /// The largest feed we will read into memory.
    const MAX_FEED_BYTES: usize = 8 * 1024 * 1024;

    /// At most this many hops, which is more than any calendar host needs.
    const MAX_FEED_REDIRECTS: usize = 5;

    /// Whether a URL is one a feed may be fetched from, or redirected to.
    ///
    /// Declaring a URL in the repository is not on its own a defence: a declared address can
    /// redirect somewhere else, and the body would come back to the caller. Redirects must still be
    /// followed -- Google hands out `www.google.com/calendar/ical/...` links that 302 to
    /// `calendar.google.com` -- so each hop is checked instead of refused.
    ///
    /// This is a hostname check, so it stops the obvious cases and not a host that resolves to a
    /// private address anyway. Blocking that needs the resolved IP, which means a custom connector;
    /// for a single-user app fetching calendars it names itself, this is the proportionate guard.
    pub fn is_fetchable_feed_url(url: &reqwest::Url) -> bool {
        if url.scheme() != "https" {
            return false;
        }
        let Some(host) = url.host_str() else {
            return false;
        };
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        // `host_str` keeps the brackets on an IPv6 literal, which `IpAddr` will not parse.
        let literal = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(&host);

        if let Ok(ip) = literal.parse::<std::net::IpAddr>() {
            // An IPv4-mapped address is the same host wearing a v6 spelling, and `is_loopback` is
            // false for `::ffff:127.0.0.1`, so unwrap it before judging.
            let ip = match ip {
                std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
                    Some(v4) => std::net::IpAddr::V4(v4),
                    None => ip,
                },
                _ => ip,
            };
            return !(ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || match ip {
                    std::net::IpAddr::V4(v4) => {
                        v4.is_private()
                            || v4.is_link_local()
                            || v4.is_broadcast()
                            // Carrier-grade NAT, 100.64.0.0/10.
                            || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 0x40)
                    }
                    // Unique-local (fc00::/7) and link-local (fe80::/10).
                    std::net::IpAddr::V6(v6) => {
                        let segments = v6.segments();
                        (segments[0] & 0xfe00) == 0xfc00 || (segments[0] & 0xffc0) == 0xfe80
                    }
                });
        }

        host != "localhost"
            && !host.ends_with(".localhost")
            && !host.ends_with(".local")
            && !host.ends_with(".internal")
    }

    /// A client that checks every redirect as `is_fetchable_feed_url` checked the first URL, for a
    /// URL someone else chose: a calendar feed, and an OAuth client's metadata document.
    pub(crate) fn feed_client() -> reqwest::Client {
        let redirect = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= MAX_FEED_REDIRECTS {
                return attempt.error("too many redirects");
            }
            if is_fetchable_feed_url(attempt.url()) {
                attempt.follow()
            }
            else {
                attempt.error("redirected somewhere a calendar may not be fetched from")
            }
        });
        reqwest::Client::builder()
            .gzip(true)
            .brotli(true)
            .redirect(redirect)
            .timeout(time::Duration::from_secs(20))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    }

    struct CachedFeed {
        body: String,
        etag: Option<String>,
        last_modified: Option<String>,
        age: i64,
    }

    async fn read_cached_feed(state: &AppState, url: &str) -> Option<CachedFeed> {
        let now = chrono::Utc::now().timestamp();
        let row = sqlx::query(
            "SELECT body, etag, last_modified, created_at FROM ical_cache WHERE url = ?",
        )
        .bind(url)
        .fetch_optional(&state.cache_db)
        .await
        .ok()??;
        let created_at: i64 = row.get("created_at");
        Some(CachedFeed {
            body: row.get("body"),
            etag: row.get("etag"),
            last_modified: row.get("last_modified"),
            age: now - created_at,
        })
    }

    async fn write_cached_feed(
        state: &AppState,
        url: &str,
        body: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) {
        let now = chrono::Utc::now().timestamp();
        if let Err(e) = sqlx::query(
            "INSERT INTO ical_cache (url, body, etag, last_modified, created_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(url) DO UPDATE SET
                 body = excluded.body,
                 etag = excluded.etag,
                 last_modified = excluded.last_modified,
                 created_at = excluded.created_at;",
        )
        .bind(url)
        .bind(body)
        .bind(etag)
        .bind(last_modified)
        .bind(now)
        .execute(&state.cache_db_writer)
        .await
        {
            tracing::debug!("Failed to cache the feed {}: {}", url, e);
        }
        // Bounded so `cache.sqlite` cannot grow without limit; a dropped row simply refetches.
        let cutoff = now - 30 * 24 * 3600;
        let _ = sqlx::query("DELETE FROM ical_cache WHERE created_at < ?")
            .bind(cutoff)
            .execute(&state.cache_db_writer)
            .await;
    }

    /// The feed body, from the cache when it is still fresh and from the network otherwise.
    ///
    /// A revalidation answered with 304 refreshes the row's age, so a feed that rarely changes
    /// costs one conditional request rather than a full download.
    async fn fetch_feed(state: &AppState, url: &str) -> Result<String> {
        let parsed = reqwest::Url::parse(url).context("the calendar URL is not a URL")?;
        if !is_fetchable_feed_url(&parsed) {
            bail!("a calendar must be an https:// URL on a public host");
        }

        let cached = read_cached_feed(state, url).await;
        if let Some(cached) = &cached {
            if cached.age < ical_cache_seconds() {
                return Ok(cached.body.clone());
            }
        }

        let client = feed_client();
        let mut request = client.get(url);
        if let Some(cached) = &cached {
            if let Some(etag) = &cached.etag {
                request = request.header(header::IF_NONE_MATCH, etag);
            }
            else if let Some(modified) = &cached.last_modified {
                request = request.header(header::IF_MODIFIED_SINCE, modified);
            }
        }

        let response = match request.send().await {
            Ok(response) => response,
            Err(e) => {
                // Serving a stale feed beats blanking the calendar because a network blipped.
                if let Some(cached) = cached {
                    tracing::debug!("Serving a stale feed for {}: {}", url, e);
                    return Ok(cached.body);
                }
                return Err(e.into());
            }
        };

        if response.status() == StatusCode::NOT_MODIFIED {
            if let Some(cached) = cached {
                write_cached_feed(
                    state, url, &cached.body, cached.etag.as_deref(),
                    cached.last_modified.as_deref(),
                ).await;
                return Ok(cached.body);
            }
        }
        if !response.status().is_success() {
            bail!("the calendar responded {}", response.status());
        }

        let etag = response
            .headers()
            .get(header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let last_modified = response
            .headers()
            .get(header::LAST_MODIFIED)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        if let Some(length) = response.content_length() {
            if length as usize > MAX_FEED_BYTES {
                bail!("the calendar is larger than {} bytes", MAX_FEED_BYTES);
            }
        }
        let body = response.text().await?;
        if body.len() > MAX_FEED_BYTES {
            bail!("the calendar is larger than {} bytes", MAX_FEED_BYTES);
        }

        write_cached_feed(state, url, &body, etag.as_deref(), last_modified.as_deref()).await;
        Ok(body)
    }

    /// The calendar configuration at HEAD, read once for every caller so the imported events and
    /// the MCP tools cannot read the file two different ways.
    pub(crate) async fn read_calendar_config(state: &AppState) -> Result<CalendarConfig> {
        let Some((_, content)) = find_entry_blob(state, CALENDARS_PATH).await else {
            // No file means no calendars, which is the normal state before any are added.
            return Ok(CalendarConfig::default());
        };
        let text = String::from_utf8(content.to_vec())
            .context("the calendar list is not UTF-8")?;
        parse_calendar_config(&text)
    }

    /// The file read as far as it can be: only one that is not YAML, or not a mapping, fails whole,
    /// since nothing in it can then be told from anything else.
    pub(crate) fn parse_calendar_config(text: &str) -> Result<CalendarConfig> {
        if text.trim().is_empty() {
            return Ok(CalendarConfig::default());
        }
        let document: serde_yaml::Value =
            serde_yaml::from_str(text).context("the calendar list is not valid YAML")?;
        match document {
            serde_yaml::Value::Null => Ok(CalendarConfig::default()),
            // Each block taken by its name rather than by a derived reader, which fails the whole
            // file over a key that is not text, such as a stray `2024:` that names no block.
            serde_yaml::Value::Mapping(mut document) => {
                let mut block = |key: &str| document.remove(key).unwrap_or_default();
                Ok(CalendarConfig {
                    calendars: block("calendars"),
                    categories: block("categories"),
                    alarms: block("alarms"),
                })
            },
            _ => bail!("the calendar list is not a mapping of calendars:, categories: and the rest"),
        }
    }

    /// Events from every subscribed calendar that fall inside the requested window.
    pub async fn get_imported_events(
        extract::Query(query): extract::Query<ImportedEventsQuery>,
        extract::State(state): extract::State<AppState>,
    ) -> Result<Json<ImportedEventsResponse>, AppError> {
        tracing::debug!("v2::get_imported_events");

        let (from, to) = crate::ical::parse_window(&query.start, &query.end)?;
        Ok(Json(imported_events(&state, from, to).await?))
    }

    /// The same expansion, without any HTTP in sight, so the MCP tool and the endpoint cannot
    /// drift apart.
    ///
    /// A calendar that fails is reported in `calendars` rather than failing the call: one dead
    /// feed must not blank the whole view.
    pub(crate) async fn imported_events(
        state: &AppState,
        from: DateTime<chrono::FixedOffset>,
        to: DateTime<chrono::FixedOffset>,
    ) -> Result<ImportedEventsResponse> {
        let (subscriptions, configuration_errors) = read_calendar_config(state).await?.subscriptions();
        for problem in &configuration_errors {
            tracing::warn!("{CALENDARS_PATH}: {problem}; that calendar is left out");
        }

        let mut response = ImportedEventsResponse {
            calendars: Vec::new(),
            events: Vec::new(),
            series: std::collections::BTreeMap::new(),
            truncated: false,
            configuration_errors,
        };

        for subscription in subscriptions {
            if !subscription.enabled {
                continue;
            }

            let outcome = async {
                let body = fetch_feed(state, &subscription.url).await?;
                let calendar = crate::ical::parse_calendar(&body)?;
                Ok::<_, anyhow::Error>(crate::ical::expand(
                    &calendar, &subscription.id, from, to,
                ))
            }
            .await;

            match outcome {
                Ok(expansion) => {
                    response.truncated |= expansion.limited;
                    response.events.extend(expansion.events);
                    response.series.extend(expansion.series);
                    let error = if expansion.warnings.is_empty() {
                        None
                    }
                    else {
                        Some(expansion.warnings.join("; "))
                    };
                    response.calendars.push(subscription.report(error));
                }
                Err(e) => {
                    tracing::debug!("Calendar {} failed: {:#}", subscription.id, e);
                    response.calendars.push(subscription.report(Some(format!("{e:#}"))));
                }
            }
        }

        response.events.sort_by(|a, b| a.start.cmp(&b.start));
        Ok(response)
    }

    pub async fn get_commits_head(
        extract::State(state): extract::State<AppState>,
    ) -> Result<Json<String>, AppError> {
        let repo = state.repo.lock().unwrap();
        let head = repo.head()?;
        let commit = head.peel_to_commit()?;
        let commit_id = commit.id();
        Ok(Json(commit_id.to_string()))
    }

    /// `GET /v2/zone`: the zone moried reads a time written without an offset in, as an IANA
    /// name. The web app reads such a time in it too, so that a note means the same moments in
    /// every browser, wherever it is.
    pub async fn get_zone() -> Json<&'static str> {
        Json(crate::urgency::local_zone().name())
    }

    /// Whether the client holds the version `etag` names already: one of the tags `If-None-Match`
    /// lists, by the weak comparison RFC 9110 has for that header. Behind a proxy that gzips the
    /// response, the client only ever has the weak tag the proxy passed on.
    pub(crate) fn holds_version(headers: &HeaderMap, etag: &str) -> bool {
        headers
            .get(header::IF_NONE_MATCH)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.split(',').any(|tag| same_version(tag.trim(), etag)))
    }

    pub(crate) fn attach_oid(mut res: Response, oid: git2::Oid) -> Response {
        // ETag values should be quoted
        let etag_value = format!("\"{}\"", oid);
        res.headers_mut().insert(
            header::ETAG,
            HeaderValue::from_str(&etag_value).unwrap(),
        );
        res.headers_mut().insert(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_str("ETag").unwrap(),
        );
        res
    }

    async fn make_files_path_response(
        path: String,
        state: AppState,
        headers: HeaderMap,
    ) -> Response {
        if let Some((oid, content)) = find_entry_blob(&state, &path).await {
            // Check If-None-Match header, and shortcut to 304
            let etag_value = format!("\"{}\"", oid);
            if holds_version(&headers, &etag_value) {
                return Response::builder()
                    .status(StatusCode::NOT_MODIFIED)
                    .header(header::ETAG, etag_value.clone())
                    .header(header::ACCESS_CONTROL_EXPOSE_HEADERS, "ETag")
                    .body(Body::empty())
                    .unwrap();
            }

            let res = match mime_guess::from_path::<&Path>(path.as_ref()).first() {
                Some(mime) if mime.type_() == "image" => {
                    serve_image_content(content, path.as_ref()).await
                },
                _ => content_response(content, path.as_ref()),
            };
            attach_oid(res, oid)
        }
        else {
            StatusCode::NOT_FOUND.into_response()
        }
    }

    fn head_from_full(full: Response) -> Response {
        let (parts, _) = full.into_parts();
        Response::from_parts(parts, Body::empty())
    }

    pub async fn get_files_path(
        extract::Path(path): extract::Path<String>,
        extract::State(state): extract::State<AppState>,
        headers: HeaderMap,
    ) -> Response {
        tracing::debug!("v2::get_files_path");
        make_files_path_response(path, state, headers).await
    }

    pub async fn head_files_path(
        extract::Path(path): extract::Path<String>,
        extract::State(state): extract::State<AppState>,
        headers: HeaderMap,
    ) -> Response {
        tracing::debug!("v2::head_files_path");
        head_from_full(make_files_path_response(path, state, headers).await)
    }

    #[derive(Debug, Deserialize)]
    pub struct NoteMove {
        /// The note to move.
        pub path: String,
        /// The note to put it under. Nothing, and no `folder`, for the top level.
        #[serde(default)]
        pub parent: Option<String>,
        /// The folder to put it in instead, whether a note covers it or not and whether anything
        /// is in it yet: a note's alone, as a task's place is named by its parent.
        #[serde(default)]
        pub folder: Option<String>,
        /// Only say what the move would rename, or why it would be refused.
        #[serde(default)]
        pub dry_run: bool,
    }

    impl NoteMove {
        /// Where the move puts the note: under `parent`, into `folder`, or at the top level for
        /// neither. Both is refused, as it says two places.
        fn destination(&self) -> Result<note_moves::Destination<'_>, &'static str> {
            match (&self.parent, &self.folder) {
                (Some(_), Some(_)) => Err("Give the note to put it under, or the folder to put it in, not both."),
                (Some(parent), None) => Ok(note_moves::Destination::Under(parent)),
                (None, folder) => Ok(note_moves::Destination::Into(folder.as_deref().unwrap_or(""))),
            }
        }
    }

    #[derive(Debug, Serialize)]
    pub struct Renamed {
        pub from: String,
        pub to: String,
    }

    #[derive(Debug, Serialize)]
    pub struct NoteMoved {
        /// What the move renamed, the note first: empty for a note already there.
        pub renames: Vec<Renamed>,
        /// The commit that made it, when one was made.
        pub commit: Option<String>,
    }

    /// Move a note under another, into a folder, or to the top level, with the files under it,
    /// in one commit: what the Move dialog asks for, and the same move the `move_note` tool
    /// makes. 404 when the note is not there, and 409 with the reason for a move that is refused;
    /// nothing is renamed either way.
    pub async fn post_note_moves(
        extract::State(state): extract::State<AppState>,
        Json(body): Json<NoteMove>,
    ) -> Response {
        tracing::debug!("v2::post_note_moves");
        let destination = match body.destination() {
            Ok(destination) => destination,
            Err(why) => return (StatusCode::BAD_REQUEST, why).into_response(),
        };
        let moved = state
            .move_in_tree(models::Tree::Notes, &body.path, destination, None, body.dry_run)
            .await;
        moved_response(&body.path, moved)
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Rename {
        /// The file to rename.
        pub path: String,
        /// Its new name, in the directory it is in: a name alone, without a slash.
        pub name: String,
        /// Only say what the rename would rename, or why it would be refused.
        #[serde(default)]
        pub dry_run: bool,
    }

    /// Give a file another name where it stands, with the files under it, in one commit: what
    /// the note view's Rename asks for, and the same rename the `rename_note` tool makes.
    /// Answers as `post_note_moves` does.
    pub async fn post_renames(
        extract::State(state): extract::State<AppState>,
        Json(body): Json<Rename>,
    ) -> Response {
        tracing::debug!("v2::post_renames");
        let renamed = state.rename_in_place(&body.path, &body.name, None, body.dry_run).await;
        moved_response(&body.path, renamed)
    }

    /// Move a task under another, or to the top of the task tree, with its subtasks, in one
    /// commit: what the task tree asks for, and the same move the `move_task` tool makes.
    /// Answers as `post_note_moves` does.
    pub async fn post_task_moves(
        extract::State(state): extract::State<AppState>,
        Json(body): Json<NoteMove>,
    ) -> Response {
        tracing::debug!("v2::post_task_moves");
        let destination = match body.destination() {
            Ok(destination) => destination,
            Err(why) => return (StatusCode::BAD_REQUEST, why).into_response(),
        };
        let moved = state
            .move_in_tree(models::Tree::Tasks, &body.path, destination, None, body.dry_run)
            .await;
        moved_response(&body.path, moved)
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct TaskChange {
        /// The task to change.
        pub path: String,
        /// The version of the note the change was made of, as the files API's ETag or the
        /// listing gave it: the change is made only while what it sets reads as it did there.
        /// Required, as the task tools require one: a change of whatever the note holds by the
        /// time it arrives would undo, unseen, what was changed there since the reader looked.
        /// A blank one names none, and is not read either.
        #[serde(deserialize_with = "named_version")]
        pub version: String,
        pub change: crate::task_changes::TaskBody,
    }

    /// A version a request cannot be read without: a blank one names none (`version_named`), so
    /// it is refused as one left out is, with 422, as the tools refuse it, rather than as a
    /// version the note is not at.
    fn named_version<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
        let version = String::deserialize(deserializer)?;
        if models::version_named(&version).is_none() {
            return Err(serde::de::Error::custom(
                "blank, which names no version: a change names the version of the note it was made of",
            ));
        }
        Ok(version)
    }

    /// How a refusal of a task's change or creation is answered: 404 for no such note, 412 for
    /// one changed since it was read, as the files API answers a stale write, and 409 with why
    /// for what cannot be.
    fn task_refused(what: &str, refusal: crate::task_changes::Refusal) -> Response {
        use crate::task_changes::Refusal;
        match refusal {
            Refusal::Missing => StatusCode::NOT_FOUND.into_response(),
            Refusal::Stale => StatusCode::PRECONDITION_FAILED.into_response(),
            Refusal::Refused(why) => {
                tracing::info!("Refused to {}: {}", what, why);
                (StatusCode::CONFLICT, why).into_response()
            },
            Refusal::Failed(e) => {
                tracing::error!("Failed to {}: {:?}", what, e);
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            },
        }
    }

    /// Change a task: what the task editor and the boards ask for, and the change `update_task`
    /// and `set_task_dates` make (`task_changes::change`). Answers with the note as it was left
    /// and its version, and a `commit` of `null` for a task that already said all of it.
    pub async fn post_task_changes(
        extract::State(state): extract::State<AppState>,
        Json(body): Json<TaskChange>,
    ) -> Response {
        tracing::debug!("v2::post_task_changes");
        match crate::task_changes::change(&state, &body.path, &body.version, &body.change).await {
            Ok((commit, written)) => Json(serde_json::json!({
                "commit": commit.map(|commit| commit.to_string()),
                "task": written,
            })).into_response(),
            Err(refusal) => task_refused(&format!("change {}", body.path), refusal),
        }
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct NewTask {
        /// Where it goes, in the task tree. Left out for a task at the top, under a name made
        /// for it.
        #[serde(default)]
        pub path: Option<String>,
        pub task: crate::task_changes::TaskBody,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct NewTasks {
        pub tasks: Vec<NewTask>,
    }

    /// Make tasks, all of them in one commit or none: what the task editor asks for with one and
    /// the quick add with a task and what is under it, and what `create_task` makes
    /// (`task_changes::create`). Answers with each note as written, in the order asked.
    pub async fn post_tasks(
        extract::State(state): extract::State<AppState>,
        Json(body): Json<NewTasks>,
    ) -> Response {
        tracing::debug!("v2::post_tasks");
        let tasks: Vec<_> = body.tasks.into_iter().map(|task| (task.path, task.task)).collect();
        match crate::task_changes::create(&state, &tasks).await {
            Ok((commit, written)) => Json(serde_json::json!({
                "commit": commit.to_string(),
                "tasks": written,
            })).into_response(),
            Err(refusal) => task_refused("create tasks", refusal),
        }
    }

    #[derive(Debug, Deserialize)]
    pub struct TaskDeletion {
        /// The task to delete.
        pub path: String,
        /// The version to delete, however it is spelt (`models::version_named`): a task at another
        /// is left.
        pub version: Option<String>,
    }

    /// Delete a task: what the task views ask for, and the same deletion the `delete_task` tool
    /// makes. 409 says why one was refused, as while it has subtasks, 404 that there is no such
    /// file, and 412 that it is not at the version named.
    pub async fn post_task_deletions(
        extract::State(state): extract::State<AppState>,
        Json(body): Json<TaskDeletion>,
    ) -> Response {
        tracing::debug!("v2::post_task_deletions");
        match state.delete_task(&body.path, &format!("Delete {}", body.path), body.version.as_deref()).await {
            Ok(Some(commit)) => Json(serde_json::json!({ "commit": commit.to_string() })).into_response(),
            Ok(None) => StatusCode::NOT_FOUND.into_response(),
            Err(e) if e.downcast_ref::<models::Stale>().is_some() => StatusCode::PRECONDITION_FAILED.into_response(),
            Err(e) if e.downcast_ref::<note_moves::Refused>().is_some() => {
                tracing::info!("Refused to delete {}: {:#}", body.path, e);
                (StatusCode::CONFLICT, e.to_string()).into_response()
            },
            Err(e) => {
                tracing::error!("Failed to delete {}: {:?}", body.path, e);
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            },
        }
    }

    #[derive(Debug, Deserialize)]
    pub struct PlanChanges {
        /// The changes, each made to what the one before left, and all in one commit.
        pub changes: Vec<plans::Change>,
    }

    #[derive(Debug, Serialize)]
    pub struct PlansChanged {
        /// The commit made, or nothing when the plans already said all of it.
        pub commit: Option<String>,
        /// The months written, as `YYYY-MM`.
        pub months: Vec<String>,
        /// The months before today's that collecting passed over, since they do not read.
        pub left_out: Vec<String>,
    }

    /// Change the day plans: what the Plan and Schedule views ask for, and the same changes the
    /// plan tools make. 409 says why a change was refused, and none of them is made then.
    pub async fn post_plan_changes(
        extract::State(state): extract::State<AppState>,
        Json(body): Json<PlanChanges>,
    ) -> Response {
        tracing::debug!("v2::post_plan_changes");
        match state.change_plans(&body.changes).await {
            Ok(changed) => Json(&PlansChanged {
                commit: changed.commit.map(|commit| commit.to_string()),
                months: changed.months.into_keys().collect(),
                left_out: changed.left_out,
            }).into_response(),
            Err(e) if e.downcast_ref::<models::PlanRefused>().is_some()
                || e.downcast_ref::<models::PathConflict>().is_some() =>
            {
                tracing::info!("Refused to change the day plans: {:#}", e);
                (StatusCode::CONFLICT, e.to_string()).into_response()
            },
            Err(e) => {
                tracing::error!("Failed to change the day plans: {:?}", e);
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            },
        }
    }

    fn moved_response(path: &str, moved: Result<Option<models::NoteMoved>>) -> Response {
        match moved {
            Ok(Some(moved)) => Json(&NoteMoved {
                renames: moved.renames
                    .into_iter()
                    .map(|(from, to)| Renamed { from, to })
                    .collect(),
                commit: moved.commit.map(|commit| commit.to_string()),
            }).into_response(),
            Ok(None) => StatusCode::NOT_FOUND.into_response(),
            Err(e) if e.downcast_ref::<models::PathConflict>().is_some()
                || e.downcast_ref::<note_moves::Refused>().is_some()
                || e.downcast_ref::<creation::Refused>().is_some() =>
            {
                tracing::info!("Refused to move {}: {:#}", path, e);
                (StatusCode::CONFLICT, e.to_string()).into_response()
            },
            Err(e) if e.downcast_ref::<models::BadPath>().is_some() => {
                tracing::info!("Refused to move {}: {:#}", path, e);
                (StatusCode::BAD_REQUEST, e.to_string()).into_response()
            },
            Err(e) => {
                tracing::error!("Failed to move {}: {:?}", path, e);
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            },
        }
    }

    #[derive(Deserialize)]
    pub struct TaskQuery {
        format: Option<String>,
    }

    #[derive(Deserialize)]
    pub struct EntriesQuery {
        /// The commit the client's cached listing describes, if it has one.
        pub since: Option<String>,
        /// The `schema` of the response that listing came from, if it said one.
        pub schema: Option<i64>,
    }

    /// The commit to serve a delta from, if the client's listing can take one.
    ///
    /// A delta names only the files whose content changed since `since`, so it can bring a
    /// listing up to date only if that listing says what this moried would have said of every
    /// other file. A listing taken under another `ENTRY_SCHEMA_VERSION` may not: the version moves
    /// when a row says something new of the same blob, and then the client must start again from a
    /// full listing. So must one from a moried too old to say its version, as a page loaded while a
    /// deploy is still replacing it may hold, which would otherwise keep that moried's rows for
    /// good.
    pub fn delta_base(query: &EntriesQuery) -> Option<Oid> {
        if query.schema != Some(ENTRY_SCHEMA_VERSION) {
            return None;
        }
        query.since.as_deref().and_then(|since| Oid::from_str(since).ok())
    }

    /// The file listing, or just what changed since a commit the client already has.
    ///
    /// One tagged shape so a client handles either uniformly.
    ///
    /// `schema` is `ENTRY_SCHEMA_VERSION`, which a client keeps with the listing and sends back
    /// beside `since`: see `delta_base`.
    #[derive(Serialize)]
    #[serde(tag = "kind", rename_all = "lowercase")]
    pub enum EntriesResponse {
        Full {
            commit: String,
            head: String,
            schema: i64,
            entries: Vec<ListEntry>,
        },
        Delta {
            commit: String,
            head: String,
            schema: i64,
            base: String,
            changed: Vec<ListEntry>,
            deleted: Vec<PathBuf>,
        },
    }

    /// `GET /v2/entries[?since=<oid>&schema=<n>]`
    ///
    /// `commit` is the commit the returned rows actually describe; `head` is where the repository
    /// actually is. They differ only while a sync is still running, and reporting both means the
    /// client can tell without spending a second request on `/v2/commits/head`.
    pub async fn get_entries(
        extract::Query(query): extract::Query<EntriesQuery>,
        extract::State(state): extract::State<AppState>,
    ) -> Result<Json<EntriesResponse>, AppError> {
        tracing::debug!("v2::get_entries");

        state.ensure_cache().await?;
        let head = state.head_commit_id()?.to_string();

        // Serve a delta when the client names a commit still present in the object database.
        // Ancestry is deliberately not required: a client whose commit was force-pushed away
        // still gets a delta rather than a refetch of the whole listing, because a tree diff is
        // valid between any two commits.
        if let Some(since) = delta_base(&query) {
            if let Some((base, changed_paths, deleted)) = state.entry_delta_since(since)? {
                let (commit, changed) = state.read_entries_at(&changed_paths).await?;
                // Past roughly a quarter of the listing a full response is cheaper than a large
                // `changed` array plus the client's merge, so fall through to it.
                let total = state.entry_count().await?;
                if total == 0 || changed.len() * 4 < total {
                    return Ok(Json(EntriesResponse::Delta {
                        commit: commit.to_string(),
                        head,
                        schema: ENTRY_SCHEMA_VERSION,
                        base: base.to_string(),
                        changed,
                        deleted,
                    }));
                }
            }
        }

        let (commit, entries) = state.read_entries(None).await?;
        Ok(Json(EntriesResponse::Full {
            commit: commit.to_string(),
            head,
            schema: ENTRY_SCHEMA_VERSION,
            entries,
        }))
    }

    pub async fn get_tasks(
        extract::Query(query): extract::Query<TaskQuery>,
        extract::State(state): extract::State<AppState>,
        headers: HeaderMap,
    ) -> Response {
        tracing::debug!("v2::get_tasks");

        // Load task entries
        let (head_commit_id, entries) = state.get_entries(Some(".tasks/*")).await.unwrap();

        // Check If-None-Match header, and shortcut to 304
        let etag_value = format!("\"{}\"", head_commit_id);
        if holds_version(&headers, &etag_value) {
            return Response::builder()
                .status(StatusCode::NOT_MODIFIED)
                .header(header::ETAG, etag_value.clone())
                .header(header::ACCESS_CONTROL_EXPOSE_HEADERS, "ETag")
                .body(Body::empty())
                .unwrap();
        }

        match query.format.as_deref() {
            Some("tree") => {
                // The tree is derived from the paths, so one file named outside the convention --
                // a directory that is not a UUIDv4, a stem that does not end in one, a parent
                // UUID with no file of its own -- makes the whole forest unbuildable. Reporting
                // that is the honest answer; panicking the request task was not.
                match entries_to_tree(&entries, Some(".tasks")) {
                    Ok(roots) => attach_oid(Json(roots).into_response(), head_commit_id),
                    Err(e) => {
                        tracing::error!("The task tree could not be built: {:?}", e);
                        (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!("The task tree could not be built: {:#}", e),
                        )
                            .into_response()
                    },
                }
            },
            _ => {
                // List structure response
                let response = Json(entries).into_response();
                attach_oid(response, head_commit_id)
            },
        }
    }

    pub async fn get_events(
        extract::State(state): extract::State<AppState>,
        headers: HeaderMap,
    ) -> Response {
        tracing::debug!("v2::get_events");

        // Load event entries
        let (head_commit_id, entries) = state.get_entries(Some(".events/*")).await.unwrap();

        // Check If-None-Match header, and shortcut to 304
        let etag_value = format!("\"{}\"", head_commit_id);
        if holds_version(&headers, &etag_value) {
            return Response::builder()
                .status(StatusCode::NOT_MODIFIED)
                .header(header::ETAG, etag_value.clone())
                .header(header::ACCESS_CONTROL_EXPOSE_HEADERS, "ETag")
                .body(Body::empty())
                .unwrap();
        }

        // Normal response
        let response = Json(entries).into_response();
        attach_oid(response, head_commit_id)
    }
}

mod models {
    use std::borrow::Cow;
    use std::collections::HashMap;
    use std::path::{Component, Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::option::Option;

    use anyhow::{bail, ensure, Context, Result};
    use axum::{
        extract,
        http::StatusCode,
        response::{IntoResponse, Response},
    };
    use chrono::{DateTime, FixedOffset, offset::TimeZone};
    use git2::{Index, IndexEntry, IndexTime, Repository, Oid};
    use serde::{Deserialize, Serialize};
    use serde_yaml;
    use sqlx::{Row, SqlitePool, sqlite::SqliteRow};
    use tokio::{
        sync::watch,
    };
    use uuid::Uuid;

    use crate::search::SearchManager;

    pub type Metadata = serde_yaml::Value;

    #[derive(Debug, Deserialize, Serialize, Clone)]
    pub struct ListEntry {
        pub path: PathBuf,
        pub size: usize,
        pub mime_type: String,
        pub metadata: Option<Metadata>,
        pub title: Option<String>,
        pub time: DateTime<FixedOffset>,
        /// Whether the file is anything but UTF-8 text, which its name does not say: no extension
        /// tells an archive from a note, and `mime_guess` takes `.org` for Lotus Organizer. Left
        /// out for text, the most of the listing.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub binary: bool,
        /// What some reader does not take of the file's frontmatter, one sentence each, for the
        /// health page: fences the readers find in different places, and keys the listing leaves
        /// out. Left out when there is nothing, as it is for nearly every file.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub unread: Vec<String>,
        /// The file's version, as the files API's ETag gives it: its blob's ID. A view changing
        /// what it lists rather than a note it read, such as a board moving a task, names this
        /// one, so moried can tell what changed since the view was drawn.
        #[serde(default)]
        pub version: String,
    }

    #[cfg(test)]
    impl ListEntry {
        /// A markdown note as the listing holds it, its frontmatter given as YAML and nothing else
        /// about it mattering, which is all a test of how notes are read needs of one.
        pub(crate) fn note(path: &str, frontmatter: &str) -> ListEntry {
            ListEntry {
                path: path.into(),
                size: 1,
                mime_type: "text/markdown".to_owned(),
                metadata: Some(serde_yaml::from_str(frontmatter).expect("valid YAML")),
                title: None,
                time: "2024-01-01T00:00:00+00:00".parse().expect("a valid time"),
                binary: false,
                unread: Vec::new(),
                version: String::new(),
            }
        }
    }

    #[derive(Debug, Serialize, Clone)]
    pub struct TreeNode {
        pub uuid: Uuid,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        pub path: PathBuf,
        pub size: usize,
        pub mime_type: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub metadata: Option<Metadata>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub title: Option<String>,
        pub mtime: DateTime<FixedOffset>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub children: Vec<TreeNode>,
    }

    pub fn entries_to_tree(entries: &[ListEntry], special_dir: Option<&str>) -> Result<Vec<TreeNode>> {
        let mut nodes_by_uuid: HashMap<Uuid, TreeNode> = HashMap::with_capacity(entries.len());
        let mut parent_of: HashMap<Uuid, Option<Uuid>> = HashMap::with_capacity(entries.len());

        for e in entries {
            let logical = strip_special_dir(&e.path, special_dir)
                .with_context(|| format!("While handling {}", e.path.display()))?;

            validate_path_constraints(&logical)
                .with_context(|| format!("Path constraints violation: {}", e.path.display()))?;

            // Extract UUID and optional name portions from filename stem
            let stem = logical.file_stem().context("Missing filename stem")?
                .to_str().context("Filename stem is not UTF-8")?;
            let (file_uuid, name) = parse_file_uuid(stem)
                .with_context(|| format!("While handling {}", e.path.display()))?;

            let parent_uuid = logical.parent()
                .and_then(|p| p.file_name())
                .map(|os_str| -> Result<Uuid> {
                    let s = os_str.to_str().context("Non-UTF-8 directory name")?;
                    parse_uuid_v4(s)
                })
                .transpose()?;

            let node = TreeNode {
                uuid: file_uuid,
                name,
                path: e.path.clone(),
                size: e.size,
                mime_type: e.mime_type.clone(),
                metadata: e.metadata.clone(),
                title: e.title.clone(),
                mtime: e.time,
                children: Vec::new(),
            };

            ensure!(
                nodes_by_uuid.insert(file_uuid, node).is_none(),
                "Duplicate file UUID in entries: {}",
                file_uuid
            );
            parent_of.insert(file_uuid, parent_uuid);
        }

        let mut children_of: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for (child, maybe_parent) in &parent_of {
            if let Some(p) = maybe_parent {
                ensure!(
                    nodes_by_uuid.contains_key(p),
                    "Parent directory UUID {} has no corresponding file entry",
                    p
                );
                children_of.entry(*p).or_default().push(*child);
            }
        }

        let mut roots: Vec<TreeNode> = Vec::new();
        let mut pool = nodes_by_uuid;
        for (uuid, parent) in parent_of {
            if parent.is_none() {
                roots.push(assemble_tree(uuid, &mut pool, &children_of)?);
            }
        }

        sort_forest(&mut roots);

        Ok(roots)
    }

    fn strip_special_dir<'a>(path: &'a Path, special: Option<&str>) -> Result<Cow<'a, Path>> {
        if let Some(sd) = special {
            if let Some(Component::Normal(first)) = path.components().next() {
                if first == sd {
                    let stripped = path.strip_prefix(sd)
                        .with_context(|| format!("Failed to strip special dir '{}' from {}", sd, path.display()))?;
                    ensure!(stripped.components().next().is_some(), "Path becomes empty after stripping '{}'", sd);
                    return Ok(Cow::Owned(stripped.to_path_buf()));
                }
            }
        }
        Ok(Cow::Borrowed(path))
    }

    fn validate_path_constraints(path: &Path) -> Result<()> {
        for comp in path.components() {
            match comp {
                Component::CurDir | Component::ParentDir => {
                    bail!("Path contains '.' or '..': {}", path.display());
                }
                Component::Normal(os_str) => {
                    // Skip filename
                    if Some(os_str) == path.file_name() {
                        break;
                    }
                    let s = os_str.to_str().context("Non-UTF-8 directory component")?;
                    parse_uuid_v4(s)
                        .with_context(|| format!("Directory component must be UUIDv4 (got '{}')", s))?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn assemble_tree(id: Uuid, pool: &mut HashMap<Uuid, TreeNode>, children_of: &HashMap<Uuid, Vec<Uuid>>) -> Result<TreeNode> {
        let mut me = pool.remove(&id)
            .context("Specified node must exist in `pool`")?;
        if let Some(kids) = children_of.get(&id) {
            for &kid in kids {
                let child_node = assemble_tree(kid, pool, children_of)?;
                me.children.push(child_node);
            }
        }
        Ok(me)
    }

    fn parse_file_uuid(stem: &str) -> Result<(Uuid, Option<String>)> {
        ensure!(stem.len() >= 36, "stem too short for UUID");
        let cand = &stem[stem.len() - 36..];
        let uuid = parse_uuid_v4(cand)
            .with_context(|| format!("Filename stem must end with UUIDv4: {}", stem))?;

        let leading = &stem[..stem.len() - 36];
        let leading = leading.strip_suffix('-').unwrap_or(leading);
        let name = if leading.is_empty() { None } else { Some(leading.to_string()) };

        Ok((uuid, name))
    }

    fn parse_uuid_v4(s: &str) -> Result<Uuid> {
        let u = Uuid::parse_str(s)
            .with_context(|| format!("'{}' is not a UUID", s))?;
        ensure!(u.get_version() == Some(uuid::Version::Random), "UUID is not v4");
        Ok(u)
    }

    fn sort_forest(nodes: &mut [TreeNode]) {
        nodes.sort_by(|a, b| {
            b.mtime.cmp(&a.mtime)
        });
        for n in nodes.iter_mut() {
            sort_forest(&mut n.children);
        }
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub struct Claims {
        pub sub: String,
        pub exp: usize,
        pub email: String,
    }

    /// How the cache stands relative to HEAD.
    ///
    /// Ancestry deliberately plays no part in classification. Syncing is a tree comparison, which
    /// is valid between any two commits, so "the cache is behind" and "the history was rewritten"
    /// are the same case and cost the same. What matters here is only whether the cached commit is
    /// still *reachable in the object database*, since that is what a tree diff needs.
    ///
    /// (The sync itself does ask whether HEAD descends from the cached commit, to decide how to
    /// treat content reverted within the window -- but via merge-base machinery, not the linear
    /// revwalk this classification used to run on every request.)
    #[derive(Debug, Clone, Copy)]
    pub enum CacheState {
        Fresh(Oid),
        /// The cached commit differs from HEAD but its object is still present, so HEAD can be
        /// reached by diffing two trees.
        Behind { base: Oid, head: Oid },
        /// No cached commit, or its object is gone -- typically a force-push followed by a gc.
        Cold(Oid),
    }

    impl CacheState {
        /// The commit the cache should end up describing.
        pub fn head(&self) -> Oid {
            match *self {
                CacheState::Fresh(head) => head,
                CacheState::Behind { head, .. } => head,
                CacheState::Cold(head) => head,
            }
        }
    }

    pub struct AppError(anyhow::Error);

    impl IntoResponse for AppError {
        fn into_response(self) -> Response {
            tracing::error!("AppError: {:?}", self.0);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("AppError: {}", self.0),
            )
                .into_response()
        }
    }

    impl<E> From<E> for AppError
    where
        E: Into<anyhow::Error>,
    {
        fn from(err: E) -> Self {
            Self(err.into())
        }
    }

    pub(crate) fn row_to_list_entry(row: SqliteRow) -> ListEntry {
        let tz = FixedOffset::east_opt(row.get("tz_offset")).unwrap();
        let time = tz.timestamp_opt(row.get("time"), 0).unwrap();
        let path: PathBuf = row.get::<String, _>("path").into();
        // A row outlives the moried that wrote it, as long as its blob is unchanged and
        // `ENTRY_SCHEMA_VERSION` stays, and one an older moried wrote may not read: one holding
        // keys named alike, such as `1` and `"1"`, which serde_yaml refuses. A panic here would
        // fail every read of the whole listing.
        let metadata = match serde_json::from_str(&row.get::<String, _>("metadata")) {
            Ok(metadata) => metadata,
            Err(e) => {
                tracing::warn!(
                    "Cannot read the cached metadata of {}, listed as an error until the note \
                     changes or cache.sqlite is deleted: {}",
                    path.display(),
                    e,
                );
                let mut mapping = serde_yaml::Mapping::new();
                mapping.insert("error".into(), format!("The cached metadata cannot be read: {}", e).into());
                Some(serde_yaml::Value::Mapping(mapping))
            },
        };
        ListEntry {
            path,
            size: row.get::<i64, _>("size") as usize,
            mime_type: row.get("mime_type"),
            metadata,
            title: row.get("title"),
            time: time,
            binary: row.get("binary"),
            // Only this moried writes the column, and a row it cannot read has nothing to say.
            unread: serde_json::from_str(&row.get::<String, _>("unread")).unwrap_or_default(),
            version: format!("\"{}\"", row.get::<String, _>("blob_id")),
        }
    }

    /// Requests cache syncs and lets a reader wait for one to land.
    ///
    /// `request` collapses a burst of nudges to the latest state; `done` carries the commit the
    /// cache describes after each attempt -- published even when the sync failed, so a waiter
    /// always wakes rather than sitting out its whole deadline.
    pub struct CacheSync {
        pub request: watch::Sender<CacheState>,
        pub done: watch::Receiver<Option<Oid>>,
    }

    #[derive(Clone, extract::FromRef)]
    pub struct AppState {
        pub repo: Arc<Mutex<Repository>>,
        pub cache_db: SqlitePool,
        /// Writes to the disposable caches a handler owns, such as `openai_cache`.
        ///
        /// `cache_db` is opened read-only, so a handler cannot write through it -- an INSERT there
        /// fails with "attempt to write a readonly database". The `entry` table is not affected,
        /// because its writes belong to `cache_manager_task`, which holds its own connection; this
        /// is for the caches that have no such task behind them. Single connection, because SQLite
        /// serialises writers anyway and a pool would only queue them in a second place.
        #[from_ref(skip)]
        pub cache_db_writer: SqlitePool,
        pub cache_sync: Arc<CacheSync>,
        pub http_client: reqwest::Client,
        pub search: Arc<SearchManager>,
        pub push: Arc<crate::push::Push>,
    }

    /// An in-memory index loaded from HEAD, with the commit to parent the next one on.
    pub(crate) fn head_index(repo: &Repository) -> Result<(Index, git2::Commit<'_>)> {
        let head = repo.head().context("the repository has no HEAD")?;
        let head_tree = head.peel_to_tree().context("HEAD does not peel to a tree")?;
        let head_commit = head.peel_to_commit().context("HEAD does not peel to a commit")?;
        let mut index = Index::new().context("failed to create an in-memory index")?;
        index.read_tree(&head_tree).context("failed to load the HEAD tree")?;
        Ok((index, head_commit))
    }

    /// A staged regular file. The times and ownership are zeroed because nothing here comes from
    /// a working tree -- the index exists only to produce a tree.
    pub(crate) fn blob_index_entry(path: &[u8], blob_oid: Oid) -> IndexEntry {
        IndexEntry {
            ctime: IndexTime::new(0, 0),
            mtime: IndexTime::new(0, 0),
            dev: 0,
            ino: 0,
            mode: 0o100644,
            uid: 0,
            gid: 0,
            file_size: 0,
            id: blob_oid,
            flags: 0,
            flags_extended: 0,
            path: path.into(),
        }
    }

    /// Compare on bytes rather than decoding: git paths need not be UTF-8, and a repository that
    /// happens to hold one must not take down a request that is about some other path.
    pub(crate) fn find_index_entry(index: &Index, path: &str) -> Option<IndexEntry> {
        index.iter().find(|entry| entry.path == path.as_bytes())
    }

    /// A write refused because it would replace or remove a file HEAD holds, which the handlers
    /// answer with 409 rather than 500.
    #[derive(Debug)]
    pub struct PathConflict(String);

    impl std::fmt::Display for PathConflict {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for PathConflict {}

    /// A write refused because its path does not name one file, which the handlers answer with
    /// 400.
    #[derive(Debug)]
    pub struct BadPath(String);

    impl std::fmt::Display for BadPath {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for BadPath {}

    /// Refuse a path the tree would store under another name.
    ///
    /// `write_tree` drops a leading `/`, so `/a` written beside `a` gives the tree two entries
    /// for one name and keeps only one: `path_taken`, comparing bytes, sees no collision, and a
    /// save or rename replaces or loses a file while reporting success. The other cases libgit2
    /// refuses only once the index is half staged, or not until the tree is written.
    pub(crate) fn check_path(path: &[u8]) -> std::result::Result<(), BadPath> {
        let shown = || String::from_utf8_lossy(path).into_owned();
        if path.is_empty() {
            return Err(BadPath("A path is required".to_owned()));
        }
        if path.contains(&0) {
            return Err(BadPath(format!("{} contains a null byte", shown())));
        }
        for component in path.split(|&byte| byte == b'/') {
            if component.is_empty() {
                return Err(BadPath(format!(
                    "{} has an empty component: a path is relative to the repository root, and \
                     names a file rather than a directory",
                    shown(),
                )));
            }
            if component == b"." || component == b".." || component.eq_ignore_ascii_case(b".git") {
                return Err(BadPath(format!("{} must not contain ., .. or .git", shown())));
            }
        }
        Ok(())
    }

    /// What already stands where a file at some path would go.
    pub(crate) enum Taken {
        /// A file at the path itself, with its blob.
        File(Oid),
        /// Files under it, as under a directory.
        Directory,
        /// A file at one of its ancestors.
        FileAbove(Vec<u8>),
    }

    /// What adding a file at `path` would take from `index`.
    ///
    /// libgit2's `git_index_add` makes room for the entry it is given: it removes a file at `a`
    /// when `a/b` is added, and every file under `a/` when `a` is. Nothing here asks it to, so
    /// every write looks first.
    pub(crate) fn path_taken(index: &Index, path: &[u8]) -> Option<Taken> {
        let below = |longer: &[u8], shorter: &[u8]| {
            longer.len() > shorter.len()
                && longer.starts_with(shorter)
                && longer[shorter.len()] == b'/'
        };
        index.iter().find_map(|entry| {
            if entry.path == path {
                Some(Taken::File(entry.id))
            }
            else if below(&entry.path, path) {
                Some(Taken::Directory)
            }
            else if below(path, &entry.path) {
                Some(Taken::FileAbove(entry.path))
            }
            else {
                None
            }
        })
    }

    pub(crate) fn conflict(path: &[u8], taken: &Taken) -> PathConflict {
        let path = String::from_utf8_lossy(path);
        PathConflict(match taken {
            Taken::File(_) => format!("{path} already exists"),
            Taken::Directory => format!("{path} is a directory"),
            Taken::FileAbove(file) => {
                format!("{} is a file, so {path} cannot be created under it", String::from_utf8_lossy(file))
            },
        })
    }

    /// How long a write that fails, or a change whose branch moved, is tried again for.
    const WRITE_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

    /// Write to the repository, and again where the file system refuses it, for up to
    /// `WRITE_WAIT`.
    ///
    /// Other programs run git in the repository, and what one does there is in the way for a
    /// moment: a push or a gc holds a branch locked, and a gc deletes the directory of the objects
    /// it packed as one is written into it. libgit2 fails at once on either, where git itself tries
    /// again, and a save would be refused with nothing wrong about it. A failure that lasts, as on
    /// a full disk or a lock left by a git that was killed, is returned as it is. A push that has
    /// moved the branch by the time it lets go of it is `changed`'s to deal with.
    pub(crate) fn write_past_git<T>(mut write: impl FnMut() -> Result<T, git2::Error>) -> Result<T, git2::Error> {
        let started = std::time::Instant::now();
        loop {
            match write() {
                Err(e) if e.class() == git2::ErrorClass::Os && started.elapsed() < WRITE_WAIT => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                },
                written => return written,
            }
        }
    }

    /// Make `change` of the repository under its lock, and again where the branch moved meanwhile,
    /// for up to `WRITE_WAIT`.
    ///
    /// The lock keeps out moried's own changes and not a push, and one that lands after a change has
    /// read HEAD leaves it a commit libgit2 refuses, since its parent is the branch no more. Made
    /// again, the change is of what was pushed, and what it checks, such as the version of the file
    /// it replaces, is checked against that.
    pub(crate) fn changed<T>(repo: &Mutex<Repository>, change: impl Fn(&Repository) -> Result<T>) -> Result<T> {
        let repo = repo.lock().unwrap();
        let started = std::time::Instant::now();
        loop {
            match change(&repo) {
                Err(e) if is_of_moved_branch(&e) && started.elapsed() < WRITE_WAIT => {},
                made => return made,
            }
        }
    }

    fn is_of_moved_branch(error: &anyhow::Error) -> bool {
        error.chain()
            .filter_map(|cause| cause.downcast_ref::<git2::Error>())
            .any(|cause| cause.code() == git2::ErrorCode::Modified)
    }

    /// Write `content` as a blob, which nothing names until it is committed.
    pub(crate) fn write_blob(repo: &Repository, content: &[u8]) -> Result<Oid> {
        write_past_git(|| repo.blob(content)).context("failed to write the blob")
    }

    /// Write `index` out as a tree and commit it onto `parent`, moving HEAD.
    pub(crate) fn commit_index(
        repo: &Repository,
        index: &mut Index,
        parent: &git2::Commit,
        message: &str,
    ) -> Result<Oid> {
        let tree_oid = write_past_git(|| index.write_tree_to(repo)).context("failed to write the tree")?;
        let tree = repo.find_tree(tree_oid).context("the written tree is missing")?;
        let signature = repo.signature().context("the repository has no usable signature")?;
        write_past_git(|| repo.commit(Some("HEAD"), &signature, &signature, message, &tree, &[parent]))
            .context("failed to commit")
    }

    /// Commit one blob at `path`, replacing the file HEAD held there. A path that is a directory,
    /// or lies under a file, is refused with a `PathConflict`.
    ///
    /// Nothing is made in the task tree, which only the task tools and the web app's new task do,
    /// as they check what a task holds: a `note_moves::Refused` from `task_moves::saving`. One is
    /// given for a note that would take another table's rows too, or give its own up to one
    /// (`tables::keeping`).
    ///
    /// What is written is what `creation::held` makes of `content`: a note being made is given
    /// its `created_at`, and one being replaced keeps the one it has, or the save is refused with
    /// a `creation::Refused`. It is applied here, under the lock and against the blob being
    /// replaced, so that no save reaches a note around it; `written_in` gives a caller what the
    /// commit holds, where it has to say.
    ///
    /// The four `commit_*` functions take `&Repository` rather than `&AppState` so the git
    /// logic can be exercised against a fixture repository on its own; the `AppState` methods
    /// add only the lock and the cache nudge.
    pub(crate) fn commit_save(
        repo: &Repository,
        path: &str,
        content: &[u8],
        message: &str,
    ) -> Result<Oid> {
        check_path(path.as_bytes())?;
        let (mut index, head_commit) = head_index(repo)?;
        let content = match path_taken(&index, path.as_bytes()) {
            None => {
                crate::task_moves::saving(path)?;
                crate::creation::held(path, content, None)?
            },
            // Anything at the path that is not a blob, such as a submodule, is no note to keep
            // the time of.
            Some(Taken::File(existing)) => match repo.find_blob(existing) {
                Ok(blob) => crate::creation::held(path, content, Some(blob.content()))?,
                Err(_) => std::borrow::Cow::Borrowed(content),
            },
            Some(taken) => return Err(conflict(path.as_bytes(), &taken).into()),
        };
        crate::tables::keeping(repo, &index, path, Some(&content))?;
        let blob_oid = write_blob(repo, &content)?;
        index
            .add(&blob_index_entry(path.as_bytes(), blob_oid))
            .with_context(|| format!("failed to stage {}", path))?;
        commit_index(repo, &mut index, &head_commit, message)
    }

    /// The blob `commit` holds at `path`, and its content: what a save wrote, which is not always
    /// what it was given, read from the commit it made rather than from HEAD, which may have
    /// moved on.
    pub(crate) fn written_in(repo: &Repository, commit: Oid, path: &str) -> Result<(Oid, Vec<u8>)> {
        let entry = repo.find_commit(commit)?.tree()?.get_path(std::path::Path::new(path))?;
        let blob = repo.find_blob(entry.id())?;
        Ok((blob.id(), blob.content().to_vec()))
    }

    /// The version `version` names, spelt as moried's ETags spell one: the ID in quotes, in the
    /// lower case Git writes it in. `None` for a blank one, which names none.
    ///
    /// What a version names is a blob or a commit, by the hash of its content, so every door reads
    /// one through this, and a version names its blob however it is spelt: marked weak or not, as
    /// a proxy that compresses a response on its way marks its ETag, as nginx does whenever it
    /// gzips one, and quoted or bare, in either case, as a model copies the ID it was given. A
    /// word such as `absent` names no blob, and is read where a door gives it a meaning of its own.
    pub(crate) fn version_named(version: &str) -> Option<String> {
        let id = version.trim();
        let id = id.strip_prefix("W/").unwrap_or(id).trim_matches('"').trim();
        (!id.is_empty()).then(|| format!("\"{}\"", id.to_ascii_lowercase()))
    }

    /// What the blob `version` names holds, however it is spelt (`version_named`): the
    /// repository keeps one once a commit has written it. `None` for a version naming no blob.
    pub(crate) fn content_named(repo: &Repository, version: &str) -> Option<Vec<u8>> {
        let id = version_named(version)?;
        let oid = Oid::from_str(id.trim_matches('"')).ok()?;
        Some(repo.find_blob(oid).ok()?.content().to_vec())
    }

    /// Whether two versions name the same blob or commit, however each is spelt (`version_named`):
    /// RFC 9110's weak comparison of entity tags, and an ID given bare or in capitals too. A blank
    /// one names none, so matches nothing, not even another blank one.
    pub(crate) fn same_version(a: &str, b: &str) -> bool {
        version_named(a).is_some_and(|a| version_named(b) == Some(a))
    }

    /// Check the file version and commit under the caller's repository lock.
    pub(crate) fn commit_save_checked(
        repo: &Repository,
        path: &str,
        content: &[u8],
        message: &str,
        expected: &str,
    ) -> Result<Option<Oid>> {
        // Before the version is looked up: `get_path` finds nothing at a malformed path, which
        // would answer it as a stale version rather than as what it is.
        check_path(path.as_bytes())?;
        let tree = repo.head()?.peel_to_tree()?;
        // A directory at the path is no version to check against, and goes on to `commit_save`
        // to be refused as what it is, rather than as a stale version. Anything else is one: a
        // submodule taken for no file would pass `absent` and be replaced.
        let current = tree
            .get_path(std::path::Path::new(path))
            .ok()
            .filter(|entry| entry.kind() != Some(git2::ObjectType::Tree))
            .map(|entry| entry.id());
        // However it is spelt, the version names the blob read, whose ID is the hash of its
        // content, so it is still known exactly. `absent`, spelt so and no other way, is what a
        // save of a new file names.
        let matches = match current {
            Some(oid) => same_version(expected, &format!("\"{oid}\"")),
            None => expected == "absent",
        };
        if !matches {
            return Ok(None);
        }
        commit_save(repo, path, content, message).map(Some)
    }

    /// Move each blob in one commit, all of them or none: a note moved with the notes under it is
    /// one change, and a commit a file would leave it half made for whatever reads in between,
    /// or for good where a later rename is refused.
    ///
    /// The renames are made in order, each against what the ones before it leave, so a file may
    /// go where an earlier one was. `None` when one names a file that is not there by its turn,
    /// and a `PathConflict` when anything is at a file's new path or above it; nothing is
    /// committed either way, nor for a list that is empty.
    ///
    /// The bare form of what a move and a rename make through `make_renames`, from the renames
    /// their plans lay out: kept for the tests, which hold `stage_renames` to this with any list.
    #[cfg(test)]
    pub(crate) fn commit_renames(
        repo: &Repository,
        renames: &[(String, String)],
        message: &str,
    ) -> Result<Option<Oid>> {
        let (mut index, head_commit) = head_index(repo)?;
        if renames.is_empty() || !stage_renames(&mut index, renames)? {
            return Ok(None);
        }
        Ok(Some(commit_index(repo, &mut index, &head_commit, message)?))
    }

    /// Make `renames` in `index`, in order. `false` when one names a file that is not there by its
    /// turn.
    fn stage_renames(index: &mut Index, renames: &[(String, String)]) -> Result<bool> {
        for (_, to) in renames {
            check_path(to.as_bytes())?;
        }
        for (from, to) in renames {
            let Some(mut entry) = find_index_entry(index, from) else {
                return Ok(false);
            };
            index
                .remove(Path::new(from), 0)
                .with_context(|| format!("failed to unstage {}", from))?;
            if let Some(taken) = path_taken(index, to.as_bytes()) {
                return Err(conflict(to.as_bytes(), &taken).into());
            }
            entry.path = to.as_bytes().into();
            index
                .add(&entry)
                .with_context(|| format!("failed to stage {}", to))?;
        }
        Ok(true)
    }

    /// What a move of a note renamed, the note first, and the commit that made it: none for a
    /// note already where it was asked to go, and none for a move only tried.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct NoteMoved {
        pub renames: Vec<(String, String)>,
        pub commit: Option<Oid>,
        pub message: Option<String>,
    }

    /// The trees a file has a place in by its path, each with its own rule for where a move puts
    /// it and what goes with it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Tree {
        Notes,
        Tasks,
    }

    /// Move the note at `path` where `destination` says, under a note or into a folder, with the
    /// files under it, as `note_moves::plan` lays the move out over what HEAD holds, in one
    /// commit.
    ///
    /// Planned and committed under the one lock on the repository, so it is the files there as it
    /// is made that move, whatever listing the one asking held. `None` when there is no file at
    /// `path`; a `note_moves::Refused` or a `PathConflict` for a move that is not made. With
    /// `dry_run` the renames are tried against HEAD and nothing is committed, for the Move dialog
    /// to say why a place cannot be chosen before it is.
    pub(crate) fn commit_note_move(
        repo: &Repository,
        path: &str,
        destination: crate::note_moves::Destination,
        message: Option<&str>,
        dry_run: bool,
    ) -> Result<Option<NoteMoved>> {
        commit_move(repo, Tree::Notes, path, destination, message, dry_run)
    }

    /// A move in either tree, as `commit_note_move` makes a note's: a task's is laid out by
    /// `task_moves::plan`, and made the same way. A task goes under a task, or to the top of the
    /// task tree for the top level, and into no folder: its place is named by its parent's UUID.
    pub(crate) fn commit_move(
        repo: &Repository,
        tree: Tree,
        path: &str,
        destination: crate::note_moves::Destination,
        message: Option<&str>,
        dry_run: bool,
    ) -> Result<Option<NoteMoved>> {
        use crate::note_moves::{Destination, Refused};
        let (index, head_commit) = head_index(repo)?;
        // A path that is not UTF-8 is no note's, and is in nobody's way: the renames are checked
        // against the index itself.
        let files: std::collections::BTreeSet<String> = index
            .iter()
            .filter_map(|entry| String::from_utf8(entry.path).ok())
            .collect();
        let planned = match (tree, destination) {
            (Tree::Notes, destination) => crate::note_moves::plan(&files, path, destination)?,
            (Tree::Tasks, Destination::Under(parent)) => crate::task_moves::plan(&files, path, Some(parent))?,
            (Tree::Tasks, Destination::Into(folder)) if folder.trim_matches('/').is_empty() => {
                crate::task_moves::plan(&files, path, None)?
            },
            (Tree::Tasks, Destination::Into(folder)) => {
                return Err(Refused(format!(
                    "A task goes under another task, or to the top of the task tree, and into no \
                     folder such as {folder}: its place is named by its parent's UUID.",
                )).into());
            },
        };
        let Some(renames) = planned else {
            return Ok(None);
        };
        make_renames(repo, index, &head_commit, renames, message, "Move", dry_run)
    }

    /// Give the file at `path` the name `name` where it stands, with the files under it, as
    /// `note_moves::rename` lays the renames out over what HEAD holds, in one commit: the one
    /// rename the note view and the `rename_note` tool both make. Answers as `commit_move` does.
    ///
    /// A rename writes nothing, so a file arrives as it was, and one that would arrive as what it
    /// was not is refused: a `creation::Refused` for a note made of a file carrying a time
    /// (`creation::moved`), and a `note_moves::Refused` for calendar settings holding a value
    /// moried or the web app leaves out (`calendar_config::unread`), which `create_note` and
    /// `update_note` refuse to write there too.
    pub(crate) fn commit_rename_in_place(
        repo: &Repository,
        path: &str,
        name: &str,
        message: Option<&str>,
        dry_run: bool,
    ) -> Result<Option<NoteMoved>> {
        let (index, head_commit) = head_index(repo)?;
        let files: std::collections::BTreeSet<String> = index
            .iter()
            .filter_map(|entry| String::from_utf8(entry.path).ok())
            .collect();
        let Some(renames) = crate::note_moves::rename(&files, path, name)? else {
            return Ok(None);
        };
        if let (Some((from, to)), Some(entry)) = (renames.first(), find_index_entry(&index, path)) {
            if let Ok(blob) = repo.find_blob(entry.id) {
                crate::creation::moved(from, to, blob.content())?;
                crate::tables::keeping(repo, &index, to, Some(blob.content()))?;
                if to == crate::v2::CALENDARS_PATH {
                    unread_settings(to, blob.content())?;
                }
            }
        }
        make_renames(repo, index, &head_commit, renames, message, "Rename", dry_run)
    }

    /// Why calendar settings holding `content` are not put at `path` by a rename, if they are not:
    /// a value moried or the web app leaves out would look set there and do nothing.
    fn unread_settings(path: &str, content: &[u8]) -> std::result::Result<(), crate::note_moves::Refused> {
        use crate::note_moves::Refused;
        let text = std::str::from_utf8(content).map_err(|_| Refused(format!("{path} would not be read: it is not UTF-8 text.")))?;
        let unread = crate::calendar_config::unread(text).map_err(|reason| Refused(format!("{path} would not be read: {reason}.")))?;
        if unread.is_empty() {
            return Ok(());
        }
        let lines: Vec<_> = unread.iter().map(|unread| format!("- {}: {}", unread.at, unread.message)).collect();
        Err(Refused(format!(
            "As {path}, the file would hold values moried or the web app does not read, so it was \
             not renamed:\n{}\nA subscription has a text id and url, a text name and color if any, \
             and enabled true or false; alarms follow the alarm grammar; colours and names are text.",
            lines.join("\n"),
        )))
    }

    /// Make `renames` onto `head_commit` in one commit, as `commit_move` and
    /// `commit_rename_in_place` lay them out, with `message` or one that names them after `verb`:
    /// tried, and nothing committed, for `dry_run`, and nothing for none.
    fn make_renames(
        repo: &Repository,
        mut index: Index,
        head_commit: &git2::Commit,
        mut renames: Vec<(String, String)>,
        message: Option<&str>,
        verb: &str,
        dry_run: bool,
    ) -> Result<Option<NoteMoved>> {
        if renames.is_empty() {
            return Ok(Some(NoteMoved { renames, commit: None, message: None }));
        }
        crate::tables::carried(repo, &index, &mut renames)?;
        if !stage_renames(&mut index, &renames)? {
            return Ok(None);
        }
        if dry_run {
            return Ok(Some(NoteMoved { renames, commit: None, message: None }));
        }
        let message = message.map_or_else(|| crate::note_moves::message(verb, &renames), str::to_owned);
        crate::tables::follow(repo, &mut index, &renames)?;
        let commit = commit_index(repo, &mut index, head_commit, &message)?;
        Ok(Some(NoteMoved { renames, commit: Some(commit), message: Some(message) }))
    }

    /// What some changes to the day plans came to.
    #[derive(Debug, Clone, PartialEq)]
    pub struct PlansChanged {
        /// The commit made, or nothing when the plans already said all of it.
        pub commit: Option<Oid>,
        /// Each month written, as it was left.
        pub months: std::collections::BTreeMap<String, crate::plans::Month>,
        /// The months before today's that collecting passed over, since they do not read.
        pub left_out: Vec<String>,
        /// What each day the changes name holds once they are made, written or not: collecting
        /// onto a day that already holds a task missed in another month leaves the day's own
        /// month as it was. A day holding nothing is left out.
        pub days: std::collections::BTreeMap<String, Vec<crate::plans::Entry>>,
    }

    /// A change to the day plans that was not made, and why: a day that is no date, a task not
    /// planned where it was said to be, a month that does not read.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct PlanRefused(pub String);

    impl std::fmt::Display for PlanRefused {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for PlanRefused {}

    /// Make `changes` to the day plans in one commit, each to what the one before left, or none
    /// of them: the one way a plan is changed, for the web app and the plan tools alike.
    ///
    /// The months are read from HEAD and written under the one lock the caller holds, so nothing
    /// lands in between, and a change that reaches two months, as a move across a month's end
    /// does, is made whole or not at all. A month the changes leave saying what it said is not
    /// written, so one written by hand keeps its comments and layout until something in it changes.
    pub(crate) fn commit_plan_changes(
        repo: &Repository,
        changes: &[crate::plans::Change],
        status_of: &dyn Fn(&str) -> Option<String>,
    ) -> Result<PlansChanged> {
        use crate::plans;
        let (mut index, head_commit) = head_index(repo)?;
        let listed = |index: &Index| -> Vec<String> {
            index
                .iter()
                .filter_map(|entry| String::from_utf8(entry.path).ok())
                .filter_map(|path| plans::month_of(&path).map(str::to_owned))
                .collect()
        };
        let mut wanted = std::collections::BTreeSet::new();
        for change in changes {
            for day in change.days() {
                plans::date(day).map_err(PlanRefused)?;
                wanted.insert(day[..7].to_owned());
            }
            if change.reads_every_month() {
                wanted.extend(listed(&index));
            }
        }
        let mut months = plans::Months::new();
        for month in wanted {
            let read = match find_index_entry(&index, &plans::path_of(&month)) {
                Some(entry) => {
                    let blob = repo.find_blob(entry.id).context("a day plan's blob is missing")?;
                    std::str::from_utf8(blob.content())
                        .map_err(|error| error.to_string())
                        .and_then(|text| plans::read(text, &month))
                },
                None => Ok(plans::Month::new()),
            };
            months.insert(month, read);
        }
        let before = months.clone();
        for change in changes {
            plans::apply(&mut months, change, status_of).map_err(PlanRefused)?;
        }
        let today = changes.iter().find(|change| change.reads_every_month()).and_then(|change| change.days().first().copied());
        let left_out = months
            .iter()
            .filter(|(month, read)| read.is_err() && today.is_some_and(|today| month.as_str() < &today[..7]))
            .map(|(month, _)| month.clone())
            .collect();
        // Every day named was checked to be a date before any month was read.
        let days = changes
            .iter()
            .flat_map(plans::Change::days)
            .filter_map(|day| Some((day.to_owned(), months.get(&day[..7])?.as_ref().ok()?.get(day)?.clone())))
            .collect();
        let mut written = std::collections::BTreeMap::new();
        for (month, plan) in &months {
            let Ok(plan) = plan else { continue; };
            // A month `apply` reached for without one being read is new, and empty unless changed.
            let unchanged = match before.get(month) {
                Some(read) => read.as_ref() == Ok(plan),
                None => plan.is_empty(),
            };
            if unchanged {
                continue;
            }
            let path = plans::path_of(month);
            check_path(path.as_bytes())?;
            match path_taken(&index, path.as_bytes()) {
                None | Some(Taken::File(_)) => (),
                Some(taken) => return Err(conflict(path.as_bytes(), &taken).into()),
            }
            let blob = write_blob(repo, plans::write(plan).as_bytes())?;
            index
                .add(&blob_index_entry(path.as_bytes(), blob))
                .with_context(|| format!("failed to stage {path}"))?;
            written.insert(month.clone(), plan.clone());
        }
        let commit = if written.is_empty() {
            None
        }
        else {
            Some(commit_index(repo, &mut index, &head_commit, &plans::message(changes))?)
        };
        Ok(PlansChanged { commit, months: written, left_out, days })
    }

    /// Write every one of `files` where nothing is, in one commit, or none of them: what several
    /// new notes made together, as a task and its subtasks are, come to. A `PathConflict` names
    /// the first whose path is taken, by a file of HEAD or by one before it in `files`, and a
    /// `note_moves::Refused` the first task under one that is neither (`task_moves::making`).
    pub(crate) fn commit_new_files(
        repo: &Repository,
        files: &[(String, Vec<u8>)],
        message: &str,
    ) -> Result<Oid> {
        let (mut index, head_commit) = head_index(repo)?;
        let mut there: std::collections::BTreeSet<String> = index
            .iter()
            .filter_map(|entry| String::from_utf8(entry.path).ok())
            .collect();
        for (path, content) in files {
            check_path(path.as_bytes())?;
            if let Some(taken) = path_taken(&index, path.as_bytes()) {
                return Err(conflict(path.as_bytes(), &taken).into());
            }
            crate::task_moves::making(&there, path)?;
            there.insert(path.clone());
            let blob_oid = write_blob(repo, content)?;
            index
                .add(&blob_index_entry(path.as_bytes(), blob_oid))
                .with_context(|| format!("failed to stage {path}"))?;
        }
        commit_index(repo, &mut index, &head_commit, message)
    }

    /// A deletion not made because the file is no longer the version it was asked to delete:
    /// changed since it was read, in the web app, by a tool or on another device, so deleting it
    /// would take with it a change whoever asked has not seen. The handlers answer it with 412.
    #[derive(Debug)]
    pub struct Stale;

    impl std::fmt::Display for Stale {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("it has changed since it was read")
        }
    }

    impl std::error::Error for Stale {}

    /// Whether the file `entry` is the version `expected` names, however it is spelt
    /// (`version_named`). Anything passes where no version is named: a deletion may be of a path
    /// alone, as from a listing. A blank one is not the same as none, and names no version a file
    /// is at: read as none, a request whose version came out blank would delete unchecked.
    fn at_version(entry: &IndexEntry, expected: Option<&str>) -> Result<(), Stale> {
        match expected {
            Some(expected) if !same_version(expected, &format!("\"{}\"", entry.id)) => Err(Stale),
            _ => Ok(()),
        }
    }

    /// Delete the task at `path`, unless `task_moves::removal` refuses: the one deletion the web
    /// app's task views and the `delete_task` tool both make. `None` when it is not in HEAD, and
    /// a `Stale` when it is not at the version `expected` names.
    ///
    /// The checks and the commit are of one index, under the lock the caller holds, so no subtask
    /// can be put under the task in between, and no save can land.
    pub(crate) fn commit_task_delete(
        repo: &Repository,
        path: &str,
        message: &str,
        expected: Option<&str>,
    ) -> Result<Option<Oid>> {
        let (mut index, head_commit) = head_index(repo)?;
        let files: std::collections::BTreeSet<String> = index
            .iter()
            .filter_map(|entry| String::from_utf8(entry.path).ok())
            .collect();
        if !crate::task_moves::removal(&files, path)? {
            return Ok(None);
        }
        if let Some(entry) = find_index_entry(&index, path) {
            at_version(&entry, expected)?;
        }
        index
            .remove(Path::new(path), 0)
            .with_context(|| format!("failed to unstage {}", path))?;
        Ok(Some(commit_index(repo, &mut index, &head_commit, message)?))
    }

    /// Remove the blob at `path`. `None` when it is not in HEAD, and a `Stale` when it is not at
    /// the version `expected` names, checked under the lock the caller holds. A
    /// `note_moves::Refused` for a note whose table another would take (`tables::keeping`).
    pub(crate) fn commit_delete(
        repo: &Repository,
        path: &str,
        message: &str,
        expected: Option<&str>,
    ) -> Result<Option<Oid>> {
        let (mut index, head_commit) = head_index(repo)?;
        let Some(entry) = find_index_entry(&index, path) else {
            return Ok(None);
        };
        at_version(&entry, expected)?;
        crate::tables::keeping(repo, &index, path, None)?;
        index
            .remove(Path::new(path), 0)
            .with_context(|| format!("failed to unstage {}", path))?;
        Ok(Some(commit_index(repo, &mut index, &head_commit, message)?))
    }

    /// What became of one file of an upload.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Uploaded {
        Written,
        /// HEAD already held the same content there, so there was nothing to write.
        Unchanged,
        /// Why it was not written, and what to do instead: something else was there, or above it,
        /// and would have been replaced or removed, or the path names no file.
        Refused(String),
    }

    impl Uploaded {
        /// As the upload menu shows it: an unchanged file is uploaded all the same.
        pub fn status(&self) -> &'static str {
            match self {
                Uploaded::Written | Uploaded::Unchanged => "success",
                Uploaded::Refused(_) => "error",
            }
        }

        /// Why it was not written and what to do instead, for the upload menu and `upload_file`
        /// to say as it is: a red mark alone cannot tell a name already taken, which renaming the
        /// file mends, from a failure, and the way out is not the same for every refusal.
        pub fn reason(&self) -> Option<&str> {
            match self {
                Uploaded::Refused(reason) => Some(reason),
                Uploaded::Written | Uploaded::Unchanged => None,
            }
        }
    }

    /// Commit the files of an upload in one commit, each only where it takes nothing away.
    ///
    /// A browser names an upload, and every upload lands at the root, so a second `image.png`
    /// is as likely to be another picture as a new version of the first; replacing it would
    /// change every note that shows it. A file is refused where HEAD, or an earlier file of the
    /// same upload, holds different content, and where `path_taken` finds anything else. `None`
    /// when nothing was written.
    ///
    /// A note is held to `creation::held` as a save of a new one is: written with the time it is
    /// uploaded as its `created_at`, and refused where it carries one of its own, or frontmatter
    /// that does not read. The rule is the note's, whatever door it came in by. Nothing is made
    /// in `.tasks/`, as a save makes nothing there (`task_moves::saving`).
    ///
    /// Paths are bytes because they come from a multipart filename, which git stores verbatim
    /// and which need not be UTF-8.
    pub(crate) fn commit_files(
        repo: &Repository,
        files: &[(Vec<u8>, Vec<u8>)],
        message: Option<&str>,
    ) -> Result<(Option<Oid>, Vec<Uploaded>)> {
        let (mut index, head_commit) = head_index(repo)?;
        // What was there before any of these: a note and the CSV file of its rows come together, in
        // whichever order.
        let (before, _) = head_index(repo)?;
        let mut outcomes = Vec::with_capacity(files.len());
        for (path, content) in files {
            let blob_oid = Oid::hash_object(git2::ObjectType::Blob, content)
                .context("failed to hash the blob")?;
            // One bad name refuses its own file, not the whole upload.
            if let Err(bad) = check_path(path) {
                outcomes.push(Uploaded::Refused(format!("{bad}. Upload it under another name.")));
                continue;
            }
            // The browser sends a base name, but a request names its file as it likes: nothing
            // is made in the task tree by an upload either.
            let name = String::from_utf8_lossy(path);
            if let Err(refused) = crate::task_moves::saving(&name).and_then(|()| crate::tables::keeping(repo, &before, &name, Some(content))) {
                outcomes.push(Uploaded::Refused(refused.to_string()));
                continue;
            }
            let outcome = match path_taken(&index, path) {
                // A note is made as one is made any other way: given its `created_at`, or refused,
                // that file alone, where it carries one of its own.
                None => match crate::creation::held(&String::from_utf8_lossy(path), content, None) {
                    Ok(written) => {
                        let blob = write_blob(repo, &written)?;
                        index
                            .add(&blob_index_entry(path, blob))
                            .with_context(|| format!("failed to stage {}", String::from_utf8_lossy(path)))?;
                        Uploaded::Written
                    },
                    Err(refused) => Uploaded::Refused(refused.to_string()),
                },
                Some(Taken::File(existing)) if existing == blob_oid => Uploaded::Unchanged,
                Some(taken) => {
                    // Replacing the file there is a way out only where one is there: a file above
                    // the path is no file in the way to delete.
                    let instead = match &taken {
                        Taken::File(_) => "A file is uploaded only where there is none: upload it \
                                           under another name, or delete the one there first if it \
                                           is meant to be replaced.",
                        Taken::Directory => "Upload it under another name.",
                        Taken::FileAbove(_) => "Upload it under another path.",
                    };
                    Uploaded::Refused(format!("{}. {instead}", conflict(path, &taken)))
                },
            };
            outcomes.push(outcome);
        }
        let written = outcomes.iter().filter(|&outcome| *outcome == Uploaded::Written).count();
        if written == 0 {
            return Ok((None, outcomes));
        }
        let counted = format!("Upload {written} files");
        let message = message.unwrap_or(&counted);
        Ok((Some(commit_index(repo, &mut index, &head_commit, message)?), outcomes))
    }

    impl AppState {
        /// Ask for a sync to HEAD and wait for it, up to a deadline.
        ///
        /// Expiry is not an error. The caller then serves whatever the cache holds, labelled with
        /// the commit that content actually describes -- which is honest, and lets the client
        /// converge on its next read. Blocking until a cold rebuild finishes would be worse for
        /// everyone, and lying about the commit is what this whole change exists to stop.
        pub async fn ensure_cache(&self) -> Result<()> {
            let cache_state = self.check_cache_state().await?;
            if let CacheState::Fresh(_) = cache_state {
                return Ok(());
            }
            let head = cache_state.head();

            // Subscribe before requesting, so a sync that finishes immediately is not missed.
            let mut done = self.cache_sync.done.clone();
            done.mark_unchanged();
            let _ = self.cache_sync.request.send(cache_state);

            let _ = tokio::time::timeout(super::cache_sync_deadline(), async {
                loop {
                    if *done.borrow_and_update() == Some(head) {
                        return;
                    }
                    if done.changed().await.is_err() {
                        return;
                    }
                }
            })
            .await;
            Ok(())
        }

        /// Nudge the writer without waiting, after a mutation has moved HEAD.
        pub async fn nudge_cache(&self) {
            match self.check_cache_state().await {
                Ok(cache_state) => {
                    let _ = self.cache_sync.request.send(cache_state);
                },
                Err(e) => {
                    tracing::warn!("Failed to inspect the cache state after a mutation: {:?}", e);
                },
            }
        }

        pub async fn get_entries(&self, pattern_opt: Option<&str>) -> Result<(Oid, Vec<ListEntry>)> {
            self.ensure_cache().await?;
            self.read_entries(pattern_opt).await
        }

        /// Read the cache as it stands, without waiting for a sync.
        pub async fn read_entries(&self, pattern_opt: Option<&str>) -> Result<(Oid, Vec<ListEntry>)> {
            // Read the rows and the commit they describe in one transaction. Under WAL that is a
            // single snapshot, so the label can never belong to a different generation than the
            // rows -- the bug this replaces, where the listing was served at the *old* commit
            // while `/v2/commits/head` already reported the new one.
            let mut txn = self.cache_db.begin().await?;
            let cache_commit_id = sqlx::query_scalar::<_, String>(
                    "SELECT value FROM cache_state WHERE key = 'commit_id';",
                )
                .fetch_optional(&mut *txn)
                .await?
                .and_then(|value| Oid::from_str(&value).ok())
                .unwrap_or(Oid::ZERO_SHA1);

            // Return the latest version of cached entries
            let query = if let Some(pattern) = pattern_opt {
                sqlx::query("SELECT * FROM entry WHERE path GLOB ?;")
                    .bind(pattern)
            }
            else {
                sqlx::query("SELECT * FROM entry;")
            };
            let entries = query
                .map(row_to_list_entry)
                .fetch_all(&mut *txn)
                .await?;

            Ok((cache_commit_id, entries))
        }

        /// Where the repository actually is.
        pub fn head_commit_id(&self) -> Result<Oid> {
            Ok(self.repo.lock().unwrap().head()?.peel_to_commit()?.id())
        }

        /// How many rows the cache holds.
        pub async fn entry_count(&self) -> Result<usize> {
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM entry;")
                .fetch_one(&self.cache_db)
                .await?;
            Ok(count as usize)
        }

        /// What changed between `since` and the commit the cache currently describes.
        ///
        /// `None` when no delta can be computed -- either commit missing from the object
        /// database, or the cache has no commit at all -- in which case the caller serves a full
        /// listing rather than an error.
        pub fn entry_delta_since(
            &self,
            since: Oid,
        ) -> Result<Option<(Oid, Vec<PathBuf>, Vec<PathBuf>)>> {
            let repo = self.repo.lock().unwrap();
            let Ok(since_tree) = repo.find_commit(since).and_then(|c| c.tree()) else {
                return Ok(None);
            };
            let head = match repo.head().and_then(|h| h.peel_to_commit()) {
                Ok(commit) => commit,
                Err(_) => return Ok(None),
            };
            let head_tree = head.tree()?;

            let diff = repo.diff_tree_to_tree(Some(&since_tree), Some(&head_tree), None)?;
            let mut changed = Vec::new();
            let mut deleted = Vec::new();
            for delta in diff.deltas() {
                use git2::Delta;
                match delta.status() {
                    Delta::Added | Delta::Modified | Delta::Copied => {
                        changed.push(delta.new_file().path().unwrap().to_owned());
                    },
                    Delta::Renamed => {
                        changed.push(delta.new_file().path().unwrap().to_owned());
                        deleted.push(delta.old_file().path().unwrap().to_owned());
                    },
                    Delta::Deleted => {
                        deleted.push(delta.old_file().path().unwrap().to_owned());
                    },
                    _ => (),
                }
            }
            Ok(Some((since, changed, deleted)))
        }

        /// The rows for `paths` only, with the commit the cache describes.
        ///
        /// Used to answer a delta without materialising -- or JSON-encoding -- the other 2,100
        /// entries. Reads in one transaction for the same reason `get_entries` does.
        pub async fn read_entries_at(
            &self,
            paths: &[PathBuf],
        ) -> Result<(Oid, Vec<ListEntry>)> {
            let mut txn = self.cache_db.begin().await?;
            let cache_commit_id = sqlx::query_scalar::<_, String>(
                    "SELECT value FROM cache_state WHERE key = 'commit_id';",
                )
                .fetch_optional(&mut *txn)
                .await?
                .and_then(|value| Oid::from_str(&value).ok())
                .unwrap_or(Oid::ZERO_SHA1);

            let mut entries = Vec::with_capacity(paths.len());
            for path in paths {
                let entry = sqlx::query("SELECT * FROM entry WHERE path = ?;")
                    .bind(path.to_str())
                    .map(row_to_list_entry)
                    .fetch_optional(&mut *txn)
                    .await?;
                // A path can be absent when the cache is behind the commit the delta was computed
                // against; the client simply does not learn about it this round.
                if let Some(entry) = entry {
                    entries.push(entry);
                }
            }
            Ok((cache_commit_id, entries))
        }

        /// Commit `content` at `path`, as `commit_save` does: replacing the file HEAD held there,
        /// and refusing a directory or a path under a file.
        pub async fn save_note(
            &self,
            path: &str,
            content: &[u8],
            message: &str,
        ) -> Result<Oid> {
            // Scoped so the repository guard is released before `nudge_cache` re-locks it, and
            // so no guard is ever held across the await.
            let commit_id = changed(&self.repo, |repo| commit_save(repo, path, content, message))?;
            self.nudge_cache().await;
            Ok(commit_id)
        }

        /// What a file held at `version`, however it is spelt (`content_named`).
        pub fn content_at_version(&self, version: &str) -> Option<Vec<u8>> {
            content_named(&self.repo.lock().unwrap(), version)
        }

        /// Refuse a stale plan edit while holding the same repository lock as its commit.
        /// `absent` means this operation expects to create a file.
        pub async fn save_note_checked(&self, path: &str, content: &[u8], message: &str, expected: &str) -> Result<Option<Oid>> {
            let committed = changed(&self.repo, |repo| commit_save_checked(repo, path, content, message, expected))?;
            if committed.is_some() {
                self.nudge_cache().await;
            }
            Ok(committed)
        }

        /// Give a file another name where it stands, with what is under it, as
        /// `commit_rename_in_place` does: the one rename the web app and the MCP tools both make.
        pub async fn rename_in_place(
            &self,
            path: &str,
            name: &str,
            message: Option<&str>,
            dry_run: bool,
        ) -> Result<Option<NoteMoved>> {
            let renamed = changed(&self.repo, |repo| commit_rename_in_place(repo, path, name, message, dry_run))?;
            if renamed.as_ref().is_some_and(|renamed| renamed.commit.is_some()) {
                self.nudge_cache().await;
            }
            Ok(renamed)
        }

        /// Move a note in the note tree, or a task in the task tree, as `commit_move` does: the
        /// one move the web app and the MCP tools both make.
        pub async fn move_in_tree(
            &self,
            tree: Tree,
            path: &str,
            destination: crate::note_moves::Destination<'_>,
            message: Option<&str>,
            dry_run: bool,
        ) -> Result<Option<NoteMoved>> {
            let moved = changed(&self.repo, |repo| commit_move(repo, tree, path, destination, message, dry_run))?;
            if moved.as_ref().is_some_and(|moved| moved.commit.is_some()) {
                self.nudge_cache().await;
            }
            Ok(moved)
        }

        /// Change the day plans as `commit_plan_changes` does: the one change the web app and
        /// the plan tools both make.
        pub async fn change_plans(&self, changes: &[crate::plans::Change]) -> Result<PlansChanged> {
            // Only collecting asks what a task's status is. A task in the tree without one is
            // drawn as Backlog, and is as open as one that says so.
            let mut statuses = std::collections::BTreeMap::new();
            if changes.iter().any(crate::plans::Change::reads_every_month) {
                let (_, entries) = self.get_entries(Some(".tasks/*")).await?;
                statuses = crate::tasks::by_uuid(&entries)
                    .into_iter()
                    .map(|(uuid, entry)| {
                        let status = crate::tasks::task_status_of(entry.metadata.as_ref());
                        (uuid, status.unwrap_or_else(|| "backlog".to_owned()))
                    })
                    .collect();
            }
            let changed = changed(&self.repo, |repo| {
                commit_plan_changes(repo, changes, &|uuid| statuses.get(uuid).cloned())
            })?;
            if changed.commit.is_some() {
                self.nudge_cache().await;
            }
            Ok(changed)
        }

        /// Write new files together as `commit_new_files` does: all of them, or none.
        pub async fn save_new_files(&self, files: &[(String, Vec<u8>)], message: &str) -> Result<Oid> {
            let commit_id = changed(&self.repo, |repo| commit_new_files(repo, files, message))?;
            self.nudge_cache().await;
            Ok(commit_id)
        }

        /// Delete a task as `commit_task_delete` does: only one with nothing under it, and only
        /// at the version `expected` names, where it names one.
        pub async fn delete_task(&self, path: &str, message: &str, expected: Option<&str>) -> Result<Option<Oid>> {
            let commit_id = changed(&self.repo, |repo| commit_task_delete(repo, path, message, expected))?;
            if commit_id.is_some() {
                self.nudge_cache().await;
            }
            Ok(commit_id)
        }

        /// What the save that made `commit` wrote at `path`, as `written_in` reads it.
        pub fn written(&self, commit: Oid, path: &str) -> Result<(Oid, Vec<u8>)> {
            written_in(&self.repo.lock().unwrap(), commit, path)
        }

        /// Remove the blob at `path`, as `commit_delete` does. `None` when it is not in HEAD.
        pub async fn delete_note(&self, path: &str, message: &str, expected: Option<&str>) -> Result<Option<Oid>> {
            let commit_id = changed(&self.repo, |repo| commit_delete(repo, path, message, expected))?;
            self.nudge_cache().await;
            Ok(commit_id)
        }

        /// Commit several blobs at once, as an upload of many files is, as `commit_files` does,
        /// under `message` or, without one, a message counting them. The commit is `None` when
        /// nothing was written.
        pub async fn save_files(
            &self,
            files: &[(Vec<u8>, Vec<u8>)],
            message: Option<&str>,
        ) -> Result<(Option<Oid>, Vec<Uploaded>)> {
            let (commit_id, outcomes) = changed(&self.repo, |repo| commit_files(repo, files, message))?;
            if commit_id.is_some() {
                self.nudge_cache().await;
            }
            Ok((commit_id, outcomes))
        }

        pub async fn check_cache_state(
            &self,
        ) -> Result<CacheState> {
            let head_commit_id = self.repo.lock().unwrap().head()?.peel_to_commit()?.id();

            let cache_commit_id_opt = sqlx::query(
                    "SELECT value FROM cache_state WHERE key = 'commit_id';",
                )
                .map(|row: SqliteRow| {
                    Oid::from_str(row.get("value")).unwrap()
                })
                .fetch_optional(&self.cache_db)
                .await?;

            match cache_commit_id_opt {
                Some(cache_commit_id) if cache_commit_id == head_commit_id => {
                    Ok(CacheState::Fresh(head_commit_id))
                },
                // Two hash lookups, where the old ancestry probe was a linear revwalk that, in
                // exactly the rewritten-history case, walked the entire history to completion
                // before returning false -- on the request path.
                Some(cache_commit_id)
                    if self.repo.lock().unwrap().find_commit(cache_commit_id).is_ok() =>
                {
                    Ok(CacheState::Behind { base: cache_commit_id, head: head_commit_id })
                },
                _ => {
                    Ok(CacheState::Cold(head_commit_id))
                },
            }
        }
    }

    #[derive(Debug, Deserialize, Serialize, Clone)]
    pub struct Login {
        pub user: String,
        pub password: String,
    }

    #[derive(Debug, Deserialize, Serialize, Clone)]
    pub enum NoteSave {
        Save {
            content: String,
            message: String,
            #[serde(default)]
            expected_etag: Option<String>,
        },
    }

    #[derive(Debug, Deserialize, Serialize, Clone)]
    pub struct GrepQuery {
        pub pattern: String,
    }

    #[derive(Serialize)]
    pub struct GrepMatch {
        pub file: String,
        pub line: usize,
        pub content: String,
    }
}
