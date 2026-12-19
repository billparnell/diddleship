//! In-memory game state: rooms and players live in one `Store` behind a mutex.
//! Nothing survives a restart, which matches the old Postgres version (it wiped
//! all players on boot). Every method is synchronous, so callers must never hold
//! the lock across an `.await`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rand::Rng;
use serde::Serialize;
use thiserror::Error;

use crate::board::Board;

pub const ROOM_CODE_LENGTH: usize = 4;
/// Most rooms that can exist at once, so a flood of bots can't exhaust memory.
pub const MAX_ROOMS: usize = 1000;
/// How long a disconnected player's seat is held for them to come back.
pub const ABANDONED_TTL: Duration = Duration::from_secs(3 * 60 * 60);

pub type Result<T> = std::result::Result<T, Error>;
pub type Db = Arc<Mutex<Store>>;

#[derive(Debug, Error, PartialEq)]
pub enum Error {
    #[error("Room full, potential replacement {0:?}")]
    RoomFull(Option<String>),
    #[error("Room not full")]
    RoomNotFull,
    #[error("GameOver room joined")]
    GameOverRoom,
    #[error("Already in room")]
    AlreadyInRoom,
    #[error("Not in room")]
    NotInRoom,
    #[error("No such room")]
    NoSuchRoom,
    #[error("Board not uploaded")]
    NoBoard,
    #[error("Invalid Move")]
    InvalidMove,
    #[error("Code Generation Limit Reached")]
    CodeGenerationLimitReached,
    #[error("Too many rooms")]
    TooManyRooms,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum Status {
    Waiting,
    P1Turn,
    P2Turn,
    GameOver,
}

#[derive(Debug)]
struct Player {
    room: String,
    board: Option<Board>,
    /// Set when the socket disconnects; cleared when the player reconnects.
    abandoned_at: Option<Instant>,
}

impl Player {
    fn new(room: &str) -> Self {
        Player {
            room: room.to_string(),
            board: None,
            abandoned_at: None,
        }
    }
}

#[derive(Debug)]
struct Room {
    players: [Option<String>; 2],
    stat: Status,
}

/// Invariant: a player id sits in a room's `players` slot exactly when that
/// player's `room` is that room's code. A room with both slots empty is removed.
#[derive(Debug, Default)]
pub struct Store {
    rooms: HashMap<String, Room>,
    players: HashMap<String, Player>,
}

/// (hit?, sunk ship bounds if it sank, game over?)
pub type AttackResult = (bool, Option<[(usize, usize); 2]>, bool);

/// (my turn?, my board, opponent board with ships hidden, game over?)
pub type GameState = (bool, Vec<String>, Vec<String>, bool);

impl Store {
    pub fn room_of(&self, sid: &str) -> Option<String> {
        self.players.get(sid).map(|p| p.room.clone())
    }

    fn generate_code(&self) -> Result<String> {
        for _ in 0..50 {
            let code: String = rand::thread_rng()
                .sample_iter(&rand::distributions::Alphanumeric)
                .take(ROOM_CODE_LENGTH)
                .map(|x| (x as char).to_ascii_uppercase())
                .collect();
            if !self.rooms.contains_key(&code) {
                return Ok(code);
            }
        }
        Err(Error::CodeGenerationLimitReached)
    }

    pub fn add_room(&mut self, sid: &str) -> Result<String> {
        self.delete_sid(sid);
        if self.rooms.len() >= MAX_ROOMS {
            return Err(Error::TooManyRooms);
        }
        let code = self.generate_code()?;
        self.players.insert(sid.to_string(), Player::new(&code));
        self.rooms.insert(
            code.clone(),
            Room {
                players: [Some(sid.to_string()), None],
                stat: Status::Waiting,
            },
        );
        Ok(code)
    }

    pub fn join_room(&mut self, sid: &str, code: &str) -> Result<()> {
        let code = code.to_uppercase();
        let room = self.rooms.get(&code).ok_or(Error::NoSuchRoom)?;

        if room.players.iter().flatten().any(|p| p == sid) {
            // Rejoining a finished game you were in resets it for a rematch.
            if room.stat == Status::GameOver {
                if let Some(room) = self.rooms.get_mut(&code) {
                    room.stat = Status::Waiting;
                }
                return Ok(());
            }
            return Err(Error::AlreadyInRoom);
        }
        if room.stat == Status::GameOver {
            return Err(Error::GameOverRoom);
        }
        if let [Some(p1), Some(p2)] = &room.players {
            for p in [p1, p2] {
                if self.is_abandoned(p) {
                    return Err(Error::RoomFull(Some(p.clone())));
                }
            }
            return Err(Error::RoomFull(None));
        }
        let slot = if room.players[0].is_none() { 0 } else { 1 };

        // Leave any other room first. This can't remove `code`: sid isn't in it.
        self.delete_sid(sid);
        self.players.insert(sid.to_string(), Player::new(&code));
        self.rooms.get_mut(&code).ok_or(Error::NoSuchRoom)?.players[slot] = Some(sid.to_string());
        Ok(())
    }

    fn is_abandoned(&self, sid: &str) -> bool {
        self.players
            .get(sid)
            .is_some_and(|p| p.abandoned_at.is_some())
    }

    pub fn add_board(&mut self, sid: &str, board: Board) -> Result<()> {
        self.players.get_mut(sid).ok_or(Error::NotInRoom)?.board = Some(board);
        Ok(())
    }

    pub fn get_game_state(&self, sid: &str, code: &str) -> Result<GameState> {
        let room = self.rooms.get(code).ok_or(Error::NoSuchRoom)?;

        let turn = match room.stat {
            Status::P1Turn => room.players[0].as_deref() == Some(sid),
            Status::P2Turn => room.players[1].as_deref() == Some(sid),
            _ => false,
        };
        let oid = match &room.players {
            [Some(p1), Some(p2)] if p1 == sid => p2,
            [Some(p1), Some(p2)] if p2 == sid => p1,
            _ => return Err(Error::NotInRoom),
        };
        let board_of = |id: &str| {
            self.players
                .get(id)
                .filter(|p| p.room == code)
                .and_then(|p| p.board.clone())
                .ok_or(Error::NoBoard)
        };
        let player_board = board_of(sid)?;
        let opponent_board = board_of(oid)?;

        let game_over = player_board.is_game_over() || opponent_board.is_game_over();
        let player_board: Vec<String> = player_board.mark_redundant().into();
        let opponent_board: Vec<String> = opponent_board.mark_redundant().into();
        let opponent_board = opponent_board
            .into_iter()
            .map(|row| {
                row.chars()
                    .map(|x| if x == 's' { 'e' } else { x })
                    .collect()
            })
            .collect();

        Ok((turn, player_board, opponent_board, game_over))
    }

    /// Starts the game in `code` with `sid` moving first.
    pub fn start(&mut self, sid: &str, code: &str) -> Result<()> {
        let room = self.rooms.get_mut(code).ok_or(Error::NoSuchRoom)?;
        let [Some(p1), Some(p2)] = &room.players else {
            return Err(Error::RoomNotFull);
        };
        room.stat = if p1 == sid {
            Status::P1Turn
        } else if p2 == sid {
            Status::P2Turn
        } else {
            return Err(Error::NotInRoom);
        };
        Ok(())
    }

    /// Returns (hit, sunk ship bounds, game over). A miss passes the turn.
    pub fn attack(&mut self, sid: &str, (i, j): (usize, usize)) -> Result<AttackResult> {
        if i >= 10 || j >= 10 {
            return Err(Error::InvalidMove);
        }
        let code = self.room_of(sid).ok_or(Error::NotInRoom)?;
        let room = self.rooms.get(&code).ok_or(Error::NoSuchRoom)?;
        let (other, to_status) = match &room.players {
            [Some(p1), Some(p2)] if p1 == sid && room.stat == Status::P1Turn => {
                (p2.clone(), Status::P2Turn)
            }
            [Some(p1), Some(p2)] if p2 == sid && room.stat == Status::P2Turn => {
                (p1.clone(), Status::P1Turn)
            }
            _ => return Err(Error::RoomNotFull),
        };

        let board = self
            .players
            .get_mut(&other)
            .and_then(|p| p.board.as_mut())
            .ok_or(Error::NoBoard)?;
        let hit = match board[i][j] {
            's' => true,
            'e' => false,
            _ => return Err(Error::InvalidMove),
        };
        board[i][j] = if hit { 'h' } else { 'm' };
        let sunk = if hit { board.has_sunk((i, j)) } else { None };
        let game_over = board.is_game_over();

        let room = self.rooms.get_mut(&code).ok_or(Error::NoSuchRoom)?;
        if !hit {
            room.stat = to_status;
        }
        if game_over {
            room.stat = Status::GameOver;
        }
        Ok((hit, sunk, game_over))
    }

    /// Moves a player record to a new socket id (reconnect, or taking over an
    /// abandoned seat) and marks it active again.
    pub fn update_sid(&mut self, old: &str, new: &str) {
        if old == new {
            if let Some(p) = self.players.get_mut(old) {
                p.abandoned_at = None;
            }
            return;
        }
        if !self.players.contains_key(old) {
            return;
        }
        // The new socket gives up whatever seat it held before.
        self.delete_sid(new);
        let Some(mut player) = self.players.remove(old) else {
            return;
        };
        player.abandoned_at = None;
        if let Some(room) = self.rooms.get_mut(&player.room) {
            for slot in room.players.iter_mut() {
                if slot.as_deref() == Some(old) {
                    *slot = Some(new.to_string());
                }
            }
        }
        self.players.insert(new.to_string(), player);
    }

    /// Removes a player, frees their seat, and removes the room if it's now empty.
    pub fn delete_sid(&mut self, sid: &str) {
        let Some(player) = self.players.remove(sid) else {
            return;
        };
        if let Some(room) = self.rooms.get_mut(&player.room) {
            for slot in room.players.iter_mut() {
                if slot.as_deref() == Some(sid) {
                    *slot = None;
                }
            }
            if room.players.iter().all(Option::is_none) {
                self.rooms.remove(&player.room);
            }
        }
    }

    /// Marks a disconnected player's seat as up for grabs (and for pruning).
    pub fn mark_abandoned(&mut self, sid: &str) {
        if let Some(p) = self.players.get_mut(sid) {
            p.abandoned_at = Some(Instant::now());
        }
    }

    /// Deletes players abandoned for longer than ABANDONED_TTL. Returns how many.
    pub fn prune(&mut self, now: Instant) -> usize {
        let stale: Vec<String> = self
            .players
            .iter()
            .filter(|(_, p)| {
                p.abandoned_at
                    .is_some_and(|t| now.duration_since(t) >= ABANDONED_TTL)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in &stale {
            self.delete_sid(id);
        }
        stale.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One ship of length 2 at (0,0)-(0,1); everything else empty.
    fn tiny_board() -> Board {
        let mut b = Board([['e'; 10]; 10]);
        b[0][0] = 's';
        b[0][1] = 's';
        b
    }

    /// A store with a started game in which "a" moves first.
    fn started() -> (Store, String) {
        let mut s = Store::default();
        let code = s.add_room("a").unwrap();
        s.join_room("b", &code).unwrap();
        s.add_board("a", tiny_board()).unwrap();
        s.add_board("b", tiny_board()).unwrap();
        s.start("a", &code).unwrap();
        (s, code)
    }

    #[test]
    fn create_and_join() {
        let mut s = Store::default();
        let code = s.add_room("a").unwrap();
        assert_eq!(code.len(), ROOM_CODE_LENGTH);
        assert_eq!(s.room_of("a"), Some(code.clone()));
        s.join_room("b", &code.to_lowercase()).unwrap();
        assert_eq!(s.room_of("b"), Some(code.clone()));
        assert_eq!(s.join_room("c", &code), Err(Error::RoomFull(None)));
        assert_eq!(s.join_room("a", &code), Err(Error::AlreadyInRoom));
        assert_eq!(s.join_room("c", "ZZZZ"), Err(Error::NoSuchRoom));
    }

    #[test]
    fn creating_again_leaves_old_room() {
        let mut s = Store::default();
        let first = s.add_room("a").unwrap();
        let second = s.add_room("a").unwrap();
        assert!(!s.rooms.contains_key(&first));
        assert_eq!(s.room_of("a"), Some(second));
    }

    #[test]
    fn hit_keeps_turn_miss_passes_it() {
        let (mut s, code) = started();
        assert_eq!(s.attack("b", (0, 0)), Err(Error::RoomNotFull)); // not b's turn
        assert_eq!(s.attack("a", (0, 0)), Ok((true, None, false)));
        assert_eq!(s.attack("a", (0, 0)), Err(Error::InvalidMove)); // already shot
        assert_eq!(s.attack("a", (5, 5)), Ok((false, None, false)));
        assert_eq!(s.rooms[&code].stat, Status::P2Turn);
        assert!(s.attack("b", (9, 9)).is_ok());
        assert_eq!(s.attack("a", (10, 0)), Err(Error::InvalidMove));
    }

    #[test]
    fn sinking_last_ship_ends_game() {
        let (mut s, code) = started();
        s.attack("a", (0, 0)).unwrap();
        let (hit, sunk, over) = s.attack("a", (0, 1)).unwrap();
        assert!(hit && over);
        assert_eq!(sunk, Some([(0, 0), (0, 1)]));
        assert_eq!(s.rooms[&code].stat, Status::GameOver);
        assert_eq!(s.join_room("c", &code), Err(Error::GameOverRoom));
        assert_eq!(s.join_room("a", &code), Ok(())); // rematch
        assert_eq!(s.rooms[&code].stat, Status::Waiting);
    }

    #[test]
    fn game_state_hides_opponent_ships() {
        let (mut s, code) = started();
        s.attack("a", (0, 0)).unwrap();
        let (turn, mine, theirs, over) = s.get_game_state("a", &code).unwrap();
        assert!(turn && !over);
        assert!(mine[0].starts_with("ss"));
        assert!(theirs[0].starts_with('h'));
        assert!(!theirs.iter().any(|row| row.contains('s')));
        let (turn_b, ..) = s.get_game_state("b", &code).unwrap();
        assert!(!turn_b);
    }

    #[test]
    fn waiting_room_has_no_game_state_but_does_not_panic() {
        let mut s = Store::default();
        let code = s.add_room("a").unwrap();
        assert_eq!(s.get_game_state("a", &code), Err(Error::NotInRoom));
    }

    #[test]
    fn reconnect_moves_seat_to_new_socket() {
        let (mut s, code) = started();
        s.mark_abandoned("a");
        s.update_sid("a", "a2");
        assert_eq!(s.room_of("a"), None);
        assert_eq!(s.room_of("a2"), Some(code.clone()));
        assert!(!s.is_abandoned("a2"));
        assert!(s.attack("a2", (0, 0)).is_ok()); // keeps the turn
    }

    #[test]
    fn abandoned_seat_can_be_taken_over() {
        let (mut s, code) = started();
        s.mark_abandoned("b");
        assert_eq!(
            s.join_room("c", &code),
            Err(Error::RoomFull(Some("b".into())))
        );
        s.update_sid("b", "c");
        assert_eq!(s.room_of("c"), Some(code.clone()));
        assert!(s.get_game_state("c", &code).is_ok());
    }

    #[test]
    fn leaving_empties_and_removes_room() {
        let mut s = Store::default();
        let code = s.add_room("a").unwrap();
        s.join_room("b", &code).unwrap();
        s.delete_sid("a");
        assert!(s.rooms.contains_key(&code));
        s.join_room("c", &code).unwrap(); // freed seat is reusable
        s.delete_sid("b");
        s.delete_sid("c");
        assert!(!s.rooms.contains_key(&code));
        assert!(s.players.is_empty());
    }

    #[test]
    fn prune_removes_only_stale_abandoned_players() {
        let mut s = Store::default();
        let code = s.add_room("a").unwrap();
        s.join_room("b", &code).unwrap();
        s.mark_abandoned("a");
        assert_eq!(s.prune(Instant::now()), 0);
        let later = Instant::now() + ABANDONED_TTL + Duration::from_secs(1);
        assert_eq!(s.prune(later), 1);
        assert_eq!(s.room_of("a"), None);
        assert_eq!(s.room_of("b"), Some(code.clone()));
        s.mark_abandoned("b");
        assert_eq!(s.prune(later + ABANDONED_TTL), 1);
        assert!(s.rooms.is_empty());
    }

    #[test]
    fn room_cap() {
        let mut s = Store::default();
        for i in 0..MAX_ROOMS {
            s.add_room(&format!("p{i}")).unwrap();
        }
        assert_eq!(s.add_room("one-too-many"), Err(Error::TooManyRooms));
        // An existing creator re-creating doesn't count against the cap.
        assert!(s.add_room("p0").is_ok());
    }
}
