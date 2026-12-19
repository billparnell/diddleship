import { io, Socket } from 'socket.io-client';
import {
	cellsOf,
	clampToBoard,
	emptyGrid,
	fits,
	fleetFromGrid,
	gridOf,
	randomFleet,
	type CellType,
	type Grid,
	type Ship
} from './fleet';

export type Phase = 'placement' | 'waiting' | 'selfturn' | 'otherturn' | 'gameover';
export type { CellType } from './fleet';

const TOUCH = "Ships can't touch — try another square.";
const EDGE = "That ship won't fit there — try another square.";

export class State {
	phase: Phase = $state('placement');
	playerBoard = $state(new Board(false));
	opponentBoard = $state(new Board(true));
	users = $state(0);
	room = $state('');
	turn = $state(-1); // -1 not my turn, 0 might be, 1 is
	ready = $state(false); // our ships are locked in
	opponentReady = $state(false);
	selected = $state(-1); // index into playerBoard.ships while placing, -1 = none
	message = $state(''); // plain-words feedback under the placement buttons
	socket: Socket;

	constructor() {
		// In production the Rust server serves this page and the socket from the same origin.
		const url = import.meta.env.DEV ? 'ws://localhost:3000' : window.location.origin;
		this.socket = io(url, {
			transports: ['websocket'],
			// A function, so automatic reconnects send the latest token.
			auth: (cb) => cb({ session: sessionStorage.getItem('session') })
		});

		// Secret token for our seat, sent only to us; proves it's us on reconnect.
		this.socket.on('session', (token: string) => {
			sessionStorage.setItem('session', token);
		});

		this.socket.on('update-room', ({ room, users }) => {
			if (this.phase == 'placement') this.phase = 'waiting';
			this.room = room;
			this.users = users;
		});
		this.socket.on('ready-state', ({ you, opponent }: { you: boolean; opponent: boolean }) => {
			// A rematch (either of us rejoined the finished room) clears our ready flag:
			// start again from the layout we just played with.
			if (this.phase == 'gameover' && !you) {
				this.playerBoard.draw();
				this.opponentBoard = new Board(true);
				this.turn = -1;
				this.phase = 'waiting';
			}
			this.ready = you;
			this.opponentReady = opponent;
			if (you) this.selected = -1;
		});
		// Refreshed before the game started: the server gives back our layout.
		this.socket.on(
			'placement-restore',
			({ board, ready }: { board: string[] | null; ready: boolean }) => {
				// Locked in: the server's board is the one that counts. Not locked in:
				// the layout saved in this tab is newer (edits since Change ships).
				if (board && ready) this.playerBoard.setFromGrid(toGrid(board));
				this.ready = ready;
			}
		);
		this.socket.on('turnover', (id) => {
			this.turn = id == this.socket.id ? 1 : -1;
			this.phase = this.turn == 1 ? 'selfturn' : 'otherturn';
			this.selected = -1;
			this.message = '';
		});
		this.socket.on('attacked', ({ by, at, hit, sunk, game_over }) => {
			const [i, j]: [number, number] = at;
			const board = by == this.socket.id ? this.opponentBoard : this.playerBoard;
			if (by == this.socket.id) {
				this.turn = hit ? 1 : -1;
			} else {
				this.turn = !hit ? 1 : -1;
			}
			if (hit) {
				board.board[i][j] = 'h';
				for (const [x, y] of [
					[-1, -1],
					[1, 1],
					[1, -1],
					[-1, 1]
				]) {
					const [tx, ty] = [i + x, j + y];
					if (tx < 0 || tx >= 10 || ty < 0 || ty >= 10) continue;
					if (board.board[tx][ty] == 'e') board.board[tx][ty] = 'm';
				}
			} else {
				board.board[i][j] = 'm';
			}
			if (sunk) {
				const [[minx, miny], [maxx, maxy]] = sunk;
				const x1 = Math.max(0, minx - 1);
				const y1 = Math.max(0, miny - 1);
				const x2 = Math.min(9, maxx + 1);
				const y2 = Math.min(9, maxy + 1);
				for (let x = x1; x <= x2; x++) {
					for (let y = y1; y <= y2; y++) {
						if (board.board[x][y] == 'e') {
							board.board[x][y] = 'm';
						}
					}
				}
			}
			this.phase = game_over ? 'gameover' : this.turn == 1 ? 'selfturn' : 'otherturn';
		});

		this.socket.on(
			'restore',
			({
				turn,
				player,
				opponent,
				gameover
			}: {
				turn: boolean;
				player: string[];
				opponent: string[];
				gameover: boolean;
			}) => {
				this.turn = turn ? 1 : -1;
				this.phase = this.turn == 1 ? 'selfturn' : 'otherturn';
				// Keep the hits and misses on show, but remember the layout for a rematch.
				this.playerBoard.setFromGrid(toGrid(player), false);
				this.opponentBoard.board = toGrid(opponent);
				if (gameover) {
					this.phase = 'gameover';
				}
			}
		);
	}

	/** Ships can be moved until you tap Ready or the game starts. */
	canEdit() {
		return this.hasNotStarted() && !this.ready;
	}

	/** Tap on your own board while placing: pick up a ship, or put the picked-up one here. */
	tapOwnBoard(row: number, col: number) {
		if (!this.canEdit()) return;
		const b = this.playerBoard;
		const hit = b.shipAt(row, col);
		if (hit >= 0) {
			this.selected = hit == this.selected ? -1 : hit;
			this.message = this.selected >= 0 ? 'Now tap a square to move it there, or tap Turn.' : '';
			return;
		}
		if (this.selected < 0) {
			this.message = 'Tap one of your ships first.';
			return;
		}
		this.moveSelected({ ...b.ships[this.selected], row, col });
	}

	turnSelected() {
		if (!this.canEdit()) return;
		if (this.selected < 0) {
			this.message = 'Tap one of your ships first, then tap Turn.';
			return;
		}
		const s = this.playerBoard.ships[this.selected];
		this.moveSelected(clampToBoard({ ...s, horizontal: !s.horizontal }));
	}

	private moveSelected(to: Ship) {
		const b = this.playerBoard;
		const ok = fits(b.ships, to, this.selected);
		if (ok != 'ok') {
			this.message = ok == 'edge' ? EDGE : TOUCH;
			return;
		}
		b.ships[this.selected] = to;
		b.draw();
		this.message = '';
	}

	shuffle() {
		if (!this.canEdit()) return;
		this.playerBoard.randomize();
		this.selected = -1;
		this.message = '';
	}

	lockIn() {
		if (!this.canEdit() || !this.room) return;
		this.selected = -1;
		this.message = '';
		this.socket.emit('ready', this.playerBoard.board, (res: { ok: boolean; error?: string }) => {
			if (!res.ok) this.message = res.error ?? 'Something went wrong — try again.';
		});
	}

	changeShips() {
		if (!this.ready || !this.hasNotStarted()) return;
		this.socket.emit('unready', (res: { ok: boolean; error?: string }) => {
			if (!res.ok) this.message = res.error ?? 'Something went wrong — try again.';
		});
	}

	/** The one-line status at the top of the page. */
	status(): string {
		switch (this.phase) {
			case 'selfturn':
				return 'Your turn — tap a square to fire';
			case 'otherturn':
				return 'Their turn';
			case 'gameover':
				return 'Game over';
		}
		if (!this.room) return 'Place your ships, then create or join a room';
		if (!this.ready) return 'Place your ships, then tap Ready';
		if (this.users < 2) return 'Waiting for your friend to join';
		if (!this.opponentReady) return 'Waiting for your friend to get ready';
		return 'Starting…';
	}

	attack(i: number, j: number) {
		if (this.turn != 1) return;
		if (this.opponentBoard.board[i][j] != 'e') return;
		this.turn = 0;

		this.socket.emit('attack', [i, j]);
	}

	createRoom() {
		this.socket.emit('create');
	}

	joinRoom(code: string) {
		code = code.toUpperCase();
		if (code.length != 4 || (code == this.room && this.phase !== 'gameover')) return;
		this.socket.emit('join', code);
	}

	hasNotStarted() {
		return this.phase == 'placement' || this.phase == 'waiting';
	}

	playAgain() {
		this.joinRoom(this.room);
	}
}

export class Board {
	board: Grid = $state(emptyGrid());
	ships: Ship[] = $state([]); // own board only: the fleet the grid is drawn from
	isOpponent: boolean = false;

	constructor(isOpponent: boolean) {
		this.isOpponent = isOpponent;
		if (isOpponent) return;
		// The layout survives a refresh even if it wasn't locked in with Ready.
		const saved = fleetFromGrid(loadLayout() ?? emptyGrid());
		if (saved) {
			this.ships = saved;
			this.draw();
		} else this.randomize();
	}

	randomize() {
		this.ships = randomFleet();
		this.draw();
	}

	/** Redraw the grid from the ships (clears hits and misses), and remember the layout. */
	draw() {
		this.board = gridOf(this.ships);
		saveLayout(this.board);
	}

	/** Take the ships from a grid the server sent; `redraw` false keeps that grid's hits/misses on show. */
	setFromGrid(grid: Grid, redraw = true) {
		const ships = fleetFromGrid(grid);
		if (ships) this.ships = ships;
		if (redraw && ships) this.draw();
		else this.board = grid;
	}

	/** Index of the ship covering (row, col), or -1. */
	shipAt(row: number, col: number): number {
		return this.ships.findIndex((s) => cellsOf(s).some(([r, c]) => r == row && c == col));
	}
}

// Kept per tab in sessionStorage (like the seat token), as 10 strings of 'e'/'s'.
function saveLayout(grid: Grid) {
	sessionStorage.setItem('layout', JSON.stringify(grid.map((r) => r.join(''))));
}

function loadLayout(): Grid | null {
	try {
		const rows = JSON.parse(sessionStorage.getItem('layout') ?? 'null');
		return Array.isArray(rows) && rows.length == 10 ? toGrid(rows) : null;
	} catch {
		return null;
	}
}

function toGrid(rows: string[]): Grid {
	return rows.map((s) => s.split('').map((c) => c as CellType));
}
