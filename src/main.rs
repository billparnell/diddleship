mod board;
mod game;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use axum::{
    http::{header, StatusCode, Uri},
    response::{IntoResponse, Response},
    Router,
};
use board::Board;
use futures_util::stream::StreamExt;
use game::{Db, Error, GameState, Store, ROOM_CODE_LENGTH};
use serde::Deserialize;
use socketioxide::{
    extract::{Data, SocketRef, State},
    SocketIo,
};
use tokio::net::TcpListener;
use tracing_subscriber::FmtSubscriber;

/// Locks the store. Recovers from a poisoned lock rather than taking the server down.
/// Keep the guard to one statement: never hold it across an `.await`.
fn store(db: &Db) -> MutexGuard<'_, Store> {
    db.lock().unwrap_or_else(|e| e.into_inner())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing::subscriber::set_global_default(
        FmtSubscriber::builder()
            .with_max_level(tracing::Level::INFO)
            .finish(),
    )?;

    let db: Db = Arc::new(Mutex::new(Store::default()));

    // Free seats abandoned for longer than game::ABANDONED_TTL.
    let pruner = db.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(10 * 60));
        loop {
            tick.tick().await;
            let pruned = store(&pruner).prune(Instant::now());
            if pruned > 0 {
                tracing::info!("Pruned {pruned} abandoned players");
            }
        }
    });

    let (layer, io) = SocketIo::builder().with_state(db).build_layer();
    io.ns("/", on_connect);

    let app = Router::new().fallback(static_files).layer(layer);

    // Railway injects PORT; default to 3000 for local dev.
    let port = std::env::var("PORT").unwrap_or_else(|_| "3000".to_string());
    let listener = TcpListener::bind(format!("0.0.0.0:{port}")).await?;
    println!("listening on {}", listener.local_addr()?);
    axum::serve(listener, app).await?;
    Ok(())
}

/// Serves the prebuilt SvelteKit app (adapter-static output) from STATIC_DIR.
/// The socket.io layer handles /socket.io/ before requests reach this fallback.
async fn static_files(uri: Uri) -> Response {
    let dir = std::env::var("STATIC_DIR").unwrap_or_else(|_| "app/build".to_string());
    let path = uri.path().trim_start_matches('/');
    if path.split('/').any(|seg| seg == ".." || seg.contains('\\')) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mut file = PathBuf::from(dir);
    file.push(if path.is_empty() { "index.html" } else { path });
    if file.is_dir() {
        file.push("index.html");
    }
    let Ok(bytes) = tokio::fs::read(&file).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = match file.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "webmanifest" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    };
    // SvelteKit fingerprints everything under _app/immutable, so it can be cached forever.
    let cache = if path.starts_with("_app/immutable/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (
        [(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache)],
        bytes,
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
struct AuthPayload {
    pub session: Option<String>,
}

fn emit_restore(socket: &SocketRef, (turn, player, opponent, gameover): GameState) {
    let _ = socket.emit(
        "restore",
        serde_json::json!({"turn": turn, "player": player, "opponent": opponent, "gameover": gameover}),
    );
}

async fn on_connect(socket: SocketRef, Data(auth): Data<AuthPayload>, State(db): State<Db>) {
    tracing::info!("Connected: {:?} (session {:?})", socket.id, auth.session);

    // A returning player (same tab, new socket) gets their seat back.
    if let Some(old_sid) = auth.session {
        let sid = socket.id.as_str();
        let restored = {
            let mut s = store(&db);
            s.update_sid(&old_sid, sid);
            s.room_of(sid)
                .map(|room| (s.get_game_state(sid, &room), room))
        };
        if let Some((state, room)) = restored {
            // No game state yet (e.g. still waiting for an opponent) is fine:
            // rejoining the room below puts them back on the waiting screen.
            match state {
                Ok(state) => emit_restore(&socket, state),
                Err(e) => tracing::info!("No state to restore: {e}"),
            }
            let _ = socket.join(room.clone());
            emit_update_room(&socket, &room);
        }
    }

    socket.on(
        "create",
        |socket: SocketRef, State(db): State<Db>| async move {
            if let Some(room) = socket.rooms().unwrap_or_default().first() {
                let _ = socket.emit("created-room", room);
                tracing::info!("{} already in a room", socket.id);
                return;
            }
            let room = match store(&db).add_room(socket.id.as_str()) {
                Ok(code) => code,
                Err(e) => {
                    tracing::error!("Create failed: {e}");
                    return;
                }
            };
            tracing::info!("Creating room: {room}");
            let _ = socket.leave_all();
            let _ = socket.join(room.clone());
            emit_update_room(&socket, &room);
        },
    );

    socket.on(
        "join",
        |socket: SocketRef, Data::<String>(room), State(db): State<Db>| async move {
            if room.len() != ROOM_CODE_LENGTH {
                return;
            }
            let room = room.to_uppercase();
            tracing::info!("Joining room: {room}");
            let sid = socket.id.as_str();
            let joined = store(&db).join_room(sid, &room);
            if let Err(e) = &joined {
                if let Error::RoomFull(Some(player)) = e {
                    // Take over a seat whose player disconnected.
                    tracing::warn!("{e}");
                    let state = {
                        let mut s = store(&db);
                        s.update_sid(player, sid);
                        s.get_game_state(sid, &room)
                    };
                    match state {
                        Ok(state) => emit_restore(&socket, state),
                        Err(e) => tracing::warn!("Takeover without state: {e}"),
                    }
                } else {
                    tracing::error!("Join failed: {e}");
                    return;
                }
            }
            let _ = socket.leave_all();
            let _ = socket.join(room.clone());
            let users = emit_update_room(&socket, &room);

            if users != 2 || joined.is_err() {
                return;
            }
            let Ok(ack_stream) = socket
                .within(room.clone())
                .emit_with_ack::<Vec<Board>>("upload", ())
            else {
                tracing::error!("Could not request boards");
                return;
            };
            ack_stream
                .for_each(|(id, ack)| {
                    let db = db.clone();
                    async move {
                        match ack {
                            Ok(mut ack) => match ack.data.pop() {
                                Some(board) => {
                                    if let Err(e) = store(&db).add_board(id.as_str(), board) {
                                        tracing::error!("{e}");
                                    }
                                }
                                None => tracing::error!("Empty board upload from {id}"),
                            },
                            Err(err) => tracing::error!("Ack error, {err}"),
                        }
                    }
                })
                .await;
            if let Err(e) = store(&db).start(sid, &room) {
                tracing::error!("Start failed: {e}");
                return;
            }
            tracing::info!("Game started");
            let _ = socket.within(room).emit("turnover", socket.id);
        },
    );

    socket.on(
        "attack",
        |socket: SocketRef, Data::<[usize; 2]>([i, j]), State(db): State<Db>| async move {
            let (hit, sunk, game_over) = match store(&db).attack(socket.id.as_str(), (i, j)) {
                Ok(res) => res,
                Err(e) => {
                    tracing::error!("Attack failed: {e}");
                    return;
                }
            };
            tracing::info!("Attacking at: ({i}, {j}), hit: {hit}");
            let Some(room) = socket.rooms().unwrap_or_default().first().cloned() else {
                return;
            };
            let _ = socket.within(room).emit(
                "attacked",
                serde_json::json!({"by": socket.id.as_str(), "at": [i, j], "hit": hit, "sunk": sunk, "game_over": game_over}),
            );
        },
    );

    socket.on(
        "leave",
        |socket: SocketRef, State(db): State<Db>| async move {
            tracing::info!("Leaving rooms: {:?}", socket.id);
            leave_and_inform(&socket, &db, true);
        },
    );

    socket.on_disconnect(|socket: SocketRef, State(db): State<Db>| async move {
        tracing::info!("Disconnecting: {:?}", socket.id);
        leave_and_inform(&socket, &db, false);
    });
}

/// `delete` = explicit leave (seat freed now); otherwise a disconnect, which
/// holds the seat for reconnecting.
fn leave_and_inform(socket: &SocketRef, db: &Db, delete: bool) {
    let sid = socket.id.as_str();
    let room = socket
        .rooms()
        .unwrap_or_default()
        .first()
        .map(|r| r.to_string())
        .or_else(|| store(db).room_of(sid));
    let Some(room) = room else {
        return;
    };
    let _ = socket.leave_all();
    emit_update_room(socket, &room);
    let mut s = store(db);
    if delete {
        s.delete_sid(sid);
    } else {
        s.mark_abandoned(sid);
    }
}

/// Tells everyone in the room how many players are connected; returns that count.
fn emit_update_room(socket: &SocketRef, room: &str) -> usize {
    let users = socket
        .within(room.to_string())
        .sockets()
        .map(|s| s.len())
        .unwrap_or(0);
    let _ = socket.within(room.to_string()).emit(
        "update-room",
        serde_json::json!({"room": room, "users": users}),
    );
    users
}
