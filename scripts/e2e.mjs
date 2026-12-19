// Two-player socket test: game flow, reconnect, rematch, and the 2026-12-18
// security-review attacks. Plays real games against a running server.
import { createRequire } from 'module';
// Usage: node scripts/e2e.mjs [url]   (default http://localhost:3000; needs app/node_modules)
const require = createRequire(new URL('../app/', import.meta.url).pathname);
const { io } = require('socket.io-client');
const SERVER = process.argv[2] || 'http://localhost:3000';
const wait = (ms) => new Promise(r => setTimeout(r, ms));
const once = (s, ev, ms = 2000) => new Promise((res, rej) => {
  const t = setTimeout(() => rej(new Error('timeout ' + ev)), ms);
  s.once(ev, (d) => { clearTimeout(t); res(d); });
});
const CELLS = [[0,5],[2,4],[4,3],[6,3],[8,2]].flatMap(([r,n]) => [...Array(n).keys()].map(c => [r,c]));
const fleet = () => { const b = Array.from({length:10}, () => Array(10).fill('e')); for (const [i,j] of CELLS) b[i][j]='s'; return b; };
const empty = () => Array.from({length:10}, () => Array(10).fill('e'));
const connect = (session=null, board=fleet) => new Promise(r => {
  const s = io(SERVER, {transports:['websocket'], auth:{session}, forceNew:true});
  s.token = null; s.on('session', t => s.token = t);
  s.on('upload', (_, cb) => cb(board())); s.on('connect', () => r(s));
});
let fails = 0; const check = (c, m) => { console.log((c ? 'PASS ' : 'FAIL ') + m); if (!c) fails++; };
const all = [];

// Normal game
const A = await connect(); all.push(A);
A.emit('create'); const { room } = await once(A, 'update-room'); await wait(50);
check(/^[A-Z0-9]{4}$/.test(room) && /^[0-9a-f]{32}$/.test(A.token||''), 'create gives code + 32-hex secret token');
const B = await connect(); all.push(B);
const t0 = once(A, 'turnover'); B.emit('join', room.toLowerCase());
check((await t0) === B.id && /^[0-9a-f]{32}$/.test(B.token||'') && B.token !== A.token, 'game starts; joiner moves first; own token');

let ev = once(A, 'attacked'); B.emit('attack', [0,0]); let r = await ev;
check(r.hit && !r.game_over, 'hit');
ev = once(B, 'attacked'); B.emit('attack', [9,9]); await ev;
ev = once(B, 'attacked'); A.emit('attack', [9,9]); r = await ev;
check(r.by === A.id && !r.hit, "miss passes turn; now B's turn again");

// Attack 1: opponent A tries to hijack B's seat using B's (broadcast) socket id
const evil = await connect(B.id); all.push(evil);
const leak = await once(evil, 'restore', 800).catch(() => null);
check(!leak, "socket id no longer works as a reconnect credential (no board leak)");

// Legit reconnect with token
const bTok = B.token; B.disconnect(); await wait(150);
// Attack 2: stranger with the room code tries to grab the disconnected seat
const stranger = await connect(); all.push(stranger);
stranger.emit('join', room);
check(!(await once(stranger, 'restore', 800).catch(() => null)), 'room code alone cannot take a disconnected seat');
const B2 = await connect(bTok); all.push(B2);
const restored = await once(B2, 'restore').catch(() => null);
check(restored && restored.turn === true && restored.opponent[0][0] === 'h' && restored.opponent.every(row => !row.includes('s')),
  'reconnect with token restores game, turn, hits; ships hidden');

// Finish the game: B2 sinks everything left
let last;
for (const at of CELLS.slice(1)) { const p = once(A, 'attacked'); B2.emit('attack', at); last = await p; }
check(last.game_over && JSON.stringify(last.sunk) === '[[8,0],[8,1]]', 'sinking whole fleet ends game');
const rm = once(B2, 'turnover'); A.emit('join', room);
check(!!(await rm.catch(() => null)), 'rematch starts a new game');

// Attack 3: cheater uploads an empty board -> game must not start
const C = await connect(); all.push(C);
C.emit('create'); const { room: r2 } = await once(C, 'update-room');
const cheat = await connect(null, empty); all.push(cheat);
const started = once(C, 'turnover', 1000).catch(() => null); cheat.emit('join', r2);
check(!(await started), 'invalid (empty) board: game does not start');

// Refresh while waiting, then opponent joins -> game starts
const D = await connect(); all.push(D);
D.emit('create'); const { room: r3 } = await once(D, 'update-room'); await wait(50);
const dTok = D.token; D.disconnect(); await wait(150);
const D2 = await connect(dTok); all.push(D2);
const u = await once(D2, 'update-room').catch(() => null);
check(u && u.room === r3, 'refresh while waiting returns to same room');
const E = await connect(); all.push(E);
const st = once(D2, 'turnover').catch(() => null); E.emit('join', r3);
check(!!(await st), 'opponent joins after refresh; game starts');

// Bad input
D2.emit('attack', [99, 99]); D2.emit('join', 'ZZZZ'); D2.emit('join', 'toolong');
await wait(300);
const F = await connect(); all.push(F); check(F.connected, 'server healthy after bad input');

all.forEach(s => s.disconnect());
console.log(fails ? `${fails} FAILED` : 'ALL PASSED'); process.exit(fails ? 1 : 0);
