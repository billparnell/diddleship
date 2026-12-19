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
    #[error("Room full")]
    RoomFull,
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
    #[error("Board is not a valid fleet")]
    InvalidBoard,
    #[error("Game not started")]
    NotStarted,
    #[error("Game already started")]
    AlreadyStarted,
    #[error("Invalid Move")]
    InvalidMove,
    #[error("Code Generation Limit Reached")]
    CodeGenerationLimitReached,
    #[error("Too many rooms")]
    TooManyRooms,
}

impl Error {
    /// What to tell the player, in plain words.
    pub fn plain(&self) -> &'static str {
        match self {
            Error::InvalidBoard => "Ships must be in a straight line and can't touch — try again.",
            Error::NotInRoom | Error::NoSuchRoom => "Start or join a game first.",
            Error::AlreadyStarted => "The game has already started.",
            _ => "Something went wrong — please try again.",
        }
    }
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
    /// Secret reconnect token, sent only to this player. Socket ids are
    /// broadcast to the room, so they must never be accepted as credentials.
    token: String,
    board: Option<Board>,
    /// Ships locked in; the game starts when both seated players are ready.
    ready: bool,
    /// Set when the socket disconnects; cleared when the player reconnects.
    abandoned_at: Option<Instant>,
}

impl Player {
    fn new(room: &str) -> Self {
        Player {
            room: room.to_string(),
            token: format!("{:032x}", rand::thread_rng().gen::<u128>()),
            board: None,
            ready: false,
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

/// (am I ready?, is my opponent ready?) — the opponent counts as not ready
/// when their seat is empty or they've disconnected (the game can't start).
pub type ReadyState = (bool, bool);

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

    /// The player's secret reconnect token, to send to that socket only.
    pub fn token_of(&self, sid: &str) -> Option<String> {
        self.players.get(sid).map(|p| p.token.clone())
    }

    /// Moves the seat holding `token` to socket `new_sid`. Returns its room.
    pub fn reconnect(&mut self, token: &str, new_sid: &str) -> Option<String> {
        let old = self
            .players
            .iter()
            .find(|(_, p)| constant_time_eq(p.token.as_bytes(), token.as_bytes()))
            .map(|(id, _)| id.clone())?;
        self.update_sid(&old, new_sid);
        self.room_of(new_sid)
    }

    pub fn add_room(&mut self, sid: &str) -> Result<String> {
        self.delete_sid(sid);
        if self.rooms.len() >= MAX_ROOMS {
            self.evict_abandoned_rooms();
        }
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
                // Both players lock in fresh boards with `ready`; drop the old
                // ones so a game can't start on a finished board.
                for id in room.players.clone().iter().flatten() {
                    if let Some(p) = self.players.get_mut(id) {
                        p.board = None;
                        p.ready = false;
                    }
                }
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
        // A disconnected player's seat stays theirs: only their token gets it back.
        if room.players.iter().all(Option::is_some) {
            return Err(Error::RoomFull);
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

    /// Removes rooms in which every seated player has disconnected. Used when
    /// the room cap is reached, so dropped connections can't hold it full.
    fn evict_abandoned_rooms(&mut self) {
        let stale: Vec<String> = self
            .rooms
            .values()
            .filter(|r| r.players.iter().flatten().all(|p| self.is_abandoned(p)))
            .flat_map(|r| r.players.iter().flatten().cloned())
            .collect();
        for id in &stale {
            self.delete_sid(id);
        }
    }

    /// The player's room, if it exists and no game is under way in it.
    fn waiting_room_of(&self, sid: &str) -> Result<&Room> {
        let code = self.room_of(sid).ok_or(Error::NotInRoom)?;
        let room = self.rooms.get(&code).ok_or(Error::NoSuchRoom)?;
        if room.stat != Status::Waiting {
            return Err(Error::AlreadyStarted);
        }
        Ok(room)
    }

    /// Locks in the player's ships. Only before the game starts.
    pub fn set_ready(&mut self, sid: &str, board: Board) -> Result<()> {
        self.waiting_room_of(sid)?;
        if !board.is_valid_fleet() {
            return Err(Error::InvalidBoard);
        }
        let p = self.players.get_mut(sid).ok_or(Error::NotInRoom)?;
        p.board = Some(board);
        p.ready = true;
        Ok(())
    }

    /// Unlocks the player's ships so they can move them. Keeps the board so a
    /// refresh still restores the layout. Only before the game starts.
    pub fn set_unready(&mut self, sid: &str) -> Result<()> {
        self.waiting_room_of(sid)?;
        self.players.get_mut(sid).ok_or(Error::NotInRoom)?.ready = false;
        Ok(())
    }

    fn opponent_of(&self, sid: &str) -> Option<&String> {
        let room = self.rooms.get(&self.room_of(sid)?)?;
        room.players.iter().flatten().find(|p| *p != sid)
    }

    pub fn ready_state(&self, sid: &str) -> Option<ReadyState> {
        let me = self.players.get(sid)?;
        // Same test as try_start: a dropped player isn't ready to play.
        let opponent = self
            .opponent_of(sid)
            .and_then(|o| self.players.get(o))
            .is_some_and(|p| p.ready && p.abandoned_at.is_none());
        Some((me.ready, opponent))
    }

    /// Before the game starts: the player's stored board (if they've sent one)
    /// and whether they're ready, so a refresh keeps their layout.
    pub fn placement_of(&self, sid: &str) -> Option<(Option<Vec<String>>, bool)> {
        self.waiting_room_of(sid).ok()?;
        let p = self.players.get(sid)?;
        Some((p.board.clone().map(Into::into), p.ready))
    }

    /// Starts the game in `code` if both seats are filled, both players are
    /// connected and ready, and no game is under way. The player in seat 2
    /// (who joined) moves first; returns their id.
    pub fn try_start(&mut self, code: &str) -> Option<String> {
        let room = self.rooms.get(code)?;
        let [Some(p1), Some(p2)] = &room.players else {
            return None;
        };
        let set = |id: &str| {
            self.players
                .get(id)
                .is_some_and(|p| p.ready && p.board.is_some() && p.abandoned_at.is_none())
        };
        if room.stat != Status::Waiting || !set(p1) || !set(p2) {
            return None;
        }
        let first = p2.clone();
        self.rooms.get_mut(code)?.stat = Status::P2Turn;
        Some(first)
    }

    pub fn get_game_state(&self, sid: &str, code: &str) -> Result<GameState> {
        let room = self.rooms.get(code).ok_or(Error::NoSuchRoom)?;
        if room.stat == Status::Waiting {
            return Err(Error::NotStarted);
        }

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

    /// Moves a player record to a new socket id and marks it active again.
    fn update_sid(&mut self, old: &str, new: &str) {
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

/// Compares secrets without exiting early on the first differing byte.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ship cells of a legal fleet: 5, 4, 3, 3, 2 on rows 0, 2, 4, 6, 8.
    fn fleet_cells() -> Vec<(usize, usize)> {
        [(0, 5), (2, 4), (4, 3), (6, 3), (8, 2)]
            .iter()
            .flat_map(|&(row, len)| (0..len).map(move |col| (row, col)))
            .collect()
    }

    fn fleet() -> Board {
        let mut b = Board([['e'; 10]; 10]);
        for (i, j) in fleet_cells() {
            b[i][j] = 's';
        }
        b
    }

    /// A store with a started game in which "a" (seat 2, the joiner) moves first.
    fn started() -> (Store, String) {
        let mut s = Store::default();
        let code = s.add_room("b").unwrap();
        s.join_room("a", &code).unwrap();
        s.set_ready("a", fleet()).unwrap();
        s.set_ready("b", fleet()).unwrap();
        assert_eq!(s.try_start(&code), Some("a".to_string()));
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
        assert_eq!(s.join_room("c", &code), Err(Error::RoomFull));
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
        assert_eq!(s.attack("a", (9, 9)), Ok((false, None, false)));
        assert_eq!(s.rooms[&code].stat, Status::P1Turn); // b sits in seat 1
        assert!(s.attack("b", (9, 9)).is_ok());
        assert_eq!(s.attack("a", (10, 0)), Err(Error::InvalidMove));
    }

    #[test]
    fn sinking_last_ship_ends_game_and_rematch_clears_boards() {
        let (mut s, code) = started();
        let cells = fleet_cells();
        let (last, rest) = cells.split_last().unwrap();
        for &cell in rest {
            assert!(matches!(s.attack("a", cell), Ok((true, _, false))));
        }
        let (hit, sunk, over) = s.attack("a", *last).unwrap();
        assert!(hit && over);
        assert_eq!(sunk, Some([(8, 0), (8, 1)]));
        assert_eq!(s.rooms[&code].stat, Status::GameOver);
        assert_eq!(s.join_room("c", &code), Err(Error::GameOverRoom));

        assert_eq!(s.join_room("a", &code), Ok(())); // rematch
        assert_eq!(s.rooms[&code].stat, Status::Waiting);
        // Old boards and ready flags are dropped: both must lock in again.
        assert_eq!(s.ready_state("a"), Some((false, false)));
        assert_eq!(s.placement_of("b"), Some((None, false)));
        assert_eq!(s.try_start(&code), None);
        s.set_ready("a", fleet()).unwrap();
        assert_eq!(s.try_start(&code), None);
        s.set_ready("b", fleet()).unwrap();
        assert_eq!(s.try_start(&code), Some("a".to_string()));
    }

    #[test]
    fn start_needs_both_ready_with_valid_boards() {
        let mut s = Store::default();
        assert_eq!(s.set_ready("a", fleet()), Err(Error::NotInRoom));
        let code = s.add_room("a").unwrap();
        s.set_ready("a", fleet()).unwrap(); // can be ready while waiting for a friend
        assert_eq!(s.ready_state("a"), Some((true, false)));
        assert_eq!(s.try_start(&code), None); // no opponent yet
        s.join_room("b", &code).unwrap();
        assert_eq!(s.ready_state("b"), Some((false, true)));
        assert_eq!(s.try_start(&code), None);
        assert_eq!(
            s.set_ready("b", Board([['e'; 10]; 10])),
            Err(Error::InvalidBoard)
        );
        assert_eq!(s.ready_state("b"), Some((false, true)));
        assert_eq!(s.try_start(&code), None);
        s.set_ready("b", fleet()).unwrap();
        assert_eq!(s.ready_state("a"), Some((true, true)));
        assert_eq!(s.try_start(&code), Some("b".to_string())); // joiner first
        assert_eq!(s.try_start(&code), None); // already started
        assert_eq!(s.set_ready("a", fleet()), Err(Error::AlreadyStarted));
    }

    #[test]
    fn unready_unlocks_until_the_game_starts() {
        let mut s = Store::default();
        let code = s.add_room("a").unwrap();
        s.join_room("b", &code).unwrap();
        s.set_ready("a", fleet()).unwrap();
        s.set_unready("a").unwrap();
        assert_eq!(s.ready_state("a"), Some((false, false)));
        s.set_ready("b", fleet()).unwrap();
        assert_eq!(s.try_start(&code), None); // a is no longer ready
        s.set_ready("a", fleet()).unwrap();
        assert!(s.try_start(&code).is_some());
        assert_eq!(s.set_unready("a"), Err(Error::AlreadyStarted));
        assert_eq!(s.set_unready("nobody"), Err(Error::NotInRoom));
        assert_eq!(s.placement_of("a"), None); // only before the start
    }

    #[test]
    fn no_start_while_a_ready_player_is_disconnected() {
        let mut s = Store::default();
        let code = s.add_room("a").unwrap();
        s.join_room("b", &code).unwrap();
        s.set_ready("a", fleet()).unwrap();
        assert_eq!(s.ready_state("b"), Some((false, true)));
        s.mark_abandoned("a");
        assert_eq!(s.ready_state("b"), Some((false, false))); // dropped = not ready
        s.set_ready("b", fleet()).unwrap();
        assert_eq!(s.try_start(&code), None);
        let token = s.token_of("a").unwrap();
        s.reconnect(&token, "a2").unwrap();
        assert_eq!(s.ready_state("b"), Some((true, true))); // back = ready again
        assert_eq!(s.try_start(&code), Some("b".to_string()));
    }

    #[test]
    fn reconnect_before_start_keeps_board_and_ready() {
        let mut s = Store::default();
        let code = s.add_room("a").unwrap();
        s.set_ready("a", fleet()).unwrap();
        let token = s.token_of("a").unwrap();
        s.mark_abandoned("a");
        assert_eq!(s.reconnect(&token, "a2"), Some(code));
        let (board, ready) = s.placement_of("a2").unwrap();
        assert!(ready);
        assert_eq!(board.unwrap()[0], "ssssseeeee");
        assert_eq!(s.ready_state("a2"), Some((true, false)));

        // Unready keeps the layout, so a refresh while editing restores it too.
        s.set_unready("a2").unwrap();
        assert!(matches!(s.placement_of("a2"), Some((Some(_), false))));
    }

    #[test]
    fn opponent_leaving_keeps_my_ready() {
        let mut s = Store::default();
        let code = s.add_room("a").unwrap();
        s.join_room("b", &code).unwrap();
        s.set_ready("a", fleet()).unwrap();
        s.set_ready("b", fleet()).unwrap();
        s.delete_sid("b"); // left before anyone started (no try_start yet)
        assert_eq!(s.ready_state("a"), Some((true, false)));
        s.join_room("c", &code).unwrap();
        assert_eq!(s.try_start(&code), None); // newcomer must get ready
        s.set_ready("c", fleet()).unwrap();
        assert_eq!(s.try_start(&code), Some("c".to_string()));
    }

    #[test]
    fn fleet_validation() {
        assert!(fleet().is_valid_fleet());
        let mut extra = fleet();
        extra[9][9] = 's'; // a sixth ship
        assert!(!extra.is_valid_fleet());
        let mut touching = fleet();
        touching[1][5] = 's'; // diagonal to the end of the 5-ship
        assert!(!touching.is_valid_fleet());
        let mut bent = fleet();
        bent[4] = ['e'; 10]; // move the row-4 3-ship to the right side as an L
        bent[4][7] = 's';
        bent[4][8] = 's';
        bent[5][8] = 's';
        assert!(!bent.is_valid_fleet());
        let mut junk = fleet();
        junk[9][9] = 'h'; // pre-hit cell
        assert!(!junk.is_valid_fleet());
        let mut vertical = fleet();
        vertical[8][0] = 'e';
        vertical[8][1] = 'e';
        vertical[0][9] = 's';
        vertical[1][9] = 's';
        assert!(vertical.is_valid_fleet());
    }

    #[test]
    fn client_style_random_placement_always_passes() {
        // Board::randomize mirrors the client's placement algorithm (state.svelte.ts).
        for _ in 0..1000 {
            assert!(Board::randomize().is_valid_fleet());
        }
    }

    #[test]
    fn game_state_hides_opponent_ships() {
        let (mut s, code) = started();
        s.attack("a", (0, 0)).unwrap();
        let (turn, mine, theirs, over) = s.get_game_state("a", &code).unwrap();
        assert!(turn && !over);
        assert!(mine[0].starts_with("sssss"));
        assert!(theirs[0].starts_with('h'));
        assert!(!theirs.iter().any(|row| row.contains('s')));
        let (turn_b, ..) = s.get_game_state("b", &code).unwrap();
        assert!(!turn_b);
    }

    #[test]
    fn no_game_state_before_start() {
        let mut s = Store::default();
        let code = s.add_room("a").unwrap();
        assert_eq!(s.get_game_state("a", &code), Err(Error::NotStarted));
        s.join_room("b", &code).unwrap();
        assert_eq!(s.get_game_state("a", &code), Err(Error::NotStarted));
    }

    #[test]
    fn reconnect_needs_the_secret_token() {
        let (mut s, code) = started();
        let token = s.token_of("a").unwrap();
        assert_eq!(token.len(), 32);
        assert_ne!(token, s.token_of("b").unwrap());
        s.mark_abandoned("a");

        // The socket id is not a credential; nor is the opponent's token.
        assert_eq!(s.reconnect("a", "evil"), None);
        let b_token = s.token_of("b").unwrap();
        assert_eq!(s.reconnect(&b_token, "b"), Some(code.clone())); // b's own, harmless
        assert_eq!(s.room_of("a"), Some(code.clone()));

        assert_eq!(s.reconnect(&token, "a2"), Some(code.clone()));
        assert_eq!(s.room_of("a"), None);
        assert!(!s.is_abandoned("a2"));
        assert_eq!(s.token_of("a2"), Some(token)); // token survives the move
        assert!(s.attack("a2", (0, 0)).is_ok()); // keeps the turn
    }

    #[test]
    fn abandoned_seat_cannot_be_taken_with_room_code() {
        let (mut s, code) = started();
        s.mark_abandoned("b");
        assert_eq!(s.join_room("c", &code), Err(Error::RoomFull));
        assert_eq!(s.room_of("c"), None);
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
    fn room_cap_evicts_fully_abandoned_rooms() {
        let mut s = Store::default();
        for i in 0..MAX_ROOMS {
            s.add_room(&format!("p{i}")).unwrap();
        }
        assert_eq!(s.add_room("one-too-many"), Err(Error::TooManyRooms));
        // An existing creator re-creating doesn't count against the cap.
        assert!(s.add_room("p0").is_ok());

        // Disconnected bots' rooms are cleared to make space; live ones stay.
        for i in 1..MAX_ROOMS {
            s.mark_abandoned(&format!("p{i}"));
        }
        assert!(s.add_room("newcomer").is_ok());
        assert_eq!(s.rooms.len(), 2);
        assert!(s.room_of("p0").is_some());
    }
}
