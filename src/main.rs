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
use game::{Db, GameState, Store, ROOM_CODE_LENGTH};
use serde::Deserialize;
use socketioxide::{
    extract::{AckSender, Data, SocketRef, State, TryData},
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
    tracing::info!(
        "Connected: {:?} (reconnecting: {})",
        socket.id,
        auth.session.is_some()
    );

    // A returning player presents their secret seat token to get the seat back.
    if let Some(token) = auth.session {
        let sid = socket.id.as_str();
        let restored = {
            let mut s = store(&db);
            s.reconnect(&token, sid)
                .map(|room| (s.get_game_state(sid, &room), s.placement_of(sid), room))
        };
        if let Some((state, placement, room)) = restored {
            match (state, placement) {
                (Ok(state), _) => emit_restore(&socket, state),
                // Refreshed before the game started: give back their layout.
                (Err(_), Some((board, ready))) => {
                    let _ = socket.emit(
                        "placement-restore",
                        serde_json::json!({"board": board, "ready": ready}),
                    );
                }
                (Err(_), None) => {}
            }
            let _ = socket.join(room.clone());
            emit_update_room(&socket, &room);
            emit_ready_state(&socket, &db, &room);
            // Both were ready but this player had dropped: start now.
            maybe_start(&socket, &db, &room);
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
            send_token(&socket, &db);
            let _ = socket.leave_all();
            let _ = socket.join(room.clone());
            emit_update_room(&socket, &room);
            emit_ready_state(&socket, &db, &room);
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
            if let Err(e) = store(&db).join_room(socket.id.as_str(), &room) {
                tracing::error!("Join failed: {e}");
                return;
            }
            send_token(&socket, &db);
            let _ = socket.leave_all();
            let _ = socket.join(room.clone());
            emit_update_room(&socket, &room);
            emit_ready_state(&socket, &db, &room);
        },
    );

    // Locks in the player's ships. Ack: {ok: true} or {ok: false, error}.
    socket.on(
        "ready",
        |socket: SocketRef, TryData::<Board>(board), ack: AckSender, State(db): State<Db>| async move {
            let result = match board {
                Ok(board) => store(&db).set_ready(socket.id.as_str(), board),
                Err(_) => Err(game::Error::InvalidBoard),
            };
            after_ready_change(&socket, &db, ack, result);
        },
    );

    // Unlocks the player's ships for editing; refused once the game starts.
    socket.on(
        "unready",
        |socket: SocketRef, ack: AckSender, State(db): State<Db>| async move {
            let result = store(&db).set_unready(socket.id.as_str());
            after_ready_change(&socket, &db, ack, result);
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

/// Sends the player's secret reconnect token to their socket only.
fn send_token(socket: &SocketRef, db: &Db) {
    if let Some(token) = store(db).token_of(socket.id.as_str()) {
        let _ = socket.emit("session", token);
    }
}

/// Answers a `ready`/`unready` ack, then tells the room and starts the game
/// if both players are now ready.
fn after_ready_change(socket: &SocketRef, db: &Db, ack: AckSender, result: game::Result<()>) {
    let reply = match &result {
        Ok(()) => serde_json::json!({"ok": true}),
        Err(e) => {
            tracing::info!("Ready change refused for {}: {e}", socket.id);
            serde_json::json!({"ok": false, "error": e.plain()})
        }
    };
    let _ = ack.send(reply);
    if result.is_err() {
        return;
    }
    let Some(room) = store(db).room_of(socket.id.as_str()) else {
        return;
    };
    emit_ready_state(socket, db, &room);
    maybe_start(socket, db, &room);
}

/// Starts the game if both seated players are connected and ready.
/// The joiner (seat 2) moves first.
fn maybe_start(socket: &SocketRef, db: &Db, room: &str) {
    let Some(first) = store(db).try_start(room) else {
        return;
    };
    tracing::info!("Game started in {room}");
    let _ = socket.within(room.to_string()).emit("turnover", first);
}

/// Sends each connected player in the room their own `{room, you, opponent}`
/// ready flags.
fn emit_ready_state(socket: &SocketRef, db: &Db, room: &str) {
    let sockets = socket
        .within(room.to_string())
        .sockets()
        .unwrap_or_default();
    let states: Vec<_> = {
        let s = store(db);
        sockets
            .iter()
            .map(|sock| s.ready_state(sock.id.as_str()))
            .collect()
    };
    for (sock, state) in sockets.iter().zip(states) {
        if let Some((you, opponent)) = state {
            let _ = sock.emit(
                "ready-state",
                serde_json::json!({"room": room, "you": you, "opponent": opponent}),
            );
        }
    }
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
    {
        let mut s = store(db);
        if delete {
            s.delete_sid(sid);
        } else {
            s.mark_abandoned(sid);
        }
    }
    // The player who stayed sees their opponent as not ready: the seat is
    // empty (Leave) or its player has dropped (ready_state checks that).
    emit_ready_state(socket, db, &room);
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
