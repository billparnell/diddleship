// Ship placement rules, as pure functions. The player's fleet is a list of
// ships; the 10×10 grid is drawn from it. Same rule as the server
// (`Board::is_valid_fleet`): lengths 5,4,3,3,2, straight, no two ships
// touching — not even at a corner.

export type CellType = 'e' | 's' | 'h' | 'm'; // empty, ship, hit, miss
export type Grid = CellType[][];

/** `row` is A–J (0–9), `col` is 1–10 (0–9); (row, col) is the top/left end. */
export interface Ship {
	len: number;
	row: number;
	col: number;
	horizontal: boolean;
}

export const SIZE = 10;
export const SHIP_TYPES = [5, 4, 3, 3, 2];

export function emptyGrid(): Grid {
	return Array.from({ length: SIZE }, () => Array.from({ length: SIZE }, () => 'e' as CellType));
}

export function cellsOf(s: Ship): [number, number][] {
	return Array.from({ length: s.len }, (_, k) =>
		s.horizontal ? [s.row, s.col + k] : [s.row + k, s.col]
	);
}

export function gridOf(ships: Ship[]): Grid {
	const g = emptyGrid();
	for (const s of ships) for (const [r, c] of cellsOf(s)) g[r][c] = 's';
	return g;
}

export function onBoard(s: Ship): boolean {
	return cellsOf(s).every(([r, c]) => r >= 0 && r < SIZE && c >= 0 && c < SIZE);
}

/** True if any square of `s`, or any square around it (diagonals too), is taken in `g`. */
export function isOverlapping(g: Grid, s: Ship): boolean {
	const [r1, c1] = [s.row - 1, s.col - 1];
	const [r2, c2] = s.horizontal ? [s.row + 1, s.col + s.len] : [s.row + s.len, s.col + 1];
	for (let r = Math.max(0, r1); r <= Math.min(SIZE - 1, r2); r++)
		for (let c = Math.max(0, c1); c <= Math.min(SIZE - 1, c2); c++) if (g[r][c] != 'e') return true;
	return false;
}

/** Can `s` go where it says, given the other ships (ship number `skip` is the one being moved)? */
export function fits(ships: Ship[], s: Ship, skip = -1): 'ok' | 'edge' | 'touch' {
	if (!onBoard(s)) return 'edge';
	return isOverlapping(gridOf(ships.filter((_, i) => i !== skip)), s) ? 'touch' : 'ok';
}

/** Slide a ship back onto the board if it hangs off the bottom or right edge. */
export function clampToBoard(s: Ship): Ship {
	const maxRow = s.horizontal ? SIZE - 1 : SIZE - s.len;
	const maxCol = s.horizontal ? SIZE - s.len : SIZE - 1;
	return { ...s, row: Math.min(s.row, maxRow), col: Math.min(s.col, maxCol) };
}

export function randomFleet(): Ship[] {
	const ships: Ship[] = [];
	for (const len of SHIP_TYPES) {
		for (;;) {
			const horizontal = Math.random() < 0.5;
			const s = {
				len,
				horizontal,
				row: Math.floor(Math.random() * (horizontal ? SIZE : SIZE + 1 - len)),
				col: Math.floor(Math.random() * (horizontal ? SIZE + 1 - len : SIZE))
			};
			if (fits(ships, s) === 'ok') {
				ships.push(s);
				break;
			}
		}
	}
	return ships;
}

/** Read the ships back out of a grid ('s' and 'h' are ship squares). Null if it isn't a valid fleet. */
export function fleetFromGrid(g: Grid): Ship[] | null {
	const isShip = (r: number, c: number) =>
		r < SIZE && c < SIZE && (g[r][c] === 's' || g[r][c] === 'h');
	const seen = new Set<number>();
	const ships: Ship[] = [];
	for (let r = 0; r < SIZE; r++) {
		for (let c = 0; c < SIZE; c++) {
			if (!isShip(r, c) || seen.has(r * SIZE + c)) continue;
			const horizontal = isShip(r, c + 1);
			let len = 0;
			while (horizontal ? isShip(r, c + len) : isShip(r + len, c)) {
				seen.add(horizontal ? r * SIZE + c + len : (r + len) * SIZE + c);
				len++;
			}
			ships.push({ len, row: r, col: c, horizontal });
		}
	}
	const lens = ships.map((s) => s.len).sort((a, b) => b - a);
	if (lens.join() !== SHIP_TYPES.join()) return null;
	for (let i = 0; i < ships.length; i++) if (fits(ships, ships[i], i) !== 'ok') return null;
	return ships;
}
