// Two-player 375px UI check via headless Chrome (CDP, Node 22+, no npm deps).
// Plays a full game in two tabs, prints layout audits (sideways scroll, controls
// under 56px, body font, status text, board order) and console errors, and
// saves screenshots.
// Usage: start Chrome headless on port 9333 (PLAYBOOK "Verifying without the
// Chrome extension"), start the server, then:
//   node scripts/ui-375.mjs [url] [screenshot-dir]
// Heights use offsetHeight (layout size): daisyUI's button-pop animation
// scales buttons to 95% and stalls in background headless tabs, so
// getBoundingClientRect read 53px for 56px buttons.
import fs from 'node:fs';
const URL = process.argv[2] || 'http://localhost:3000/';
const OUT = process.argv[3] || '.';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function tab(name) {
	const t = await (await fetch('http://127.0.0.1:9333/json/new?about:blank', { method: 'PUT' })).json();
	const ws = new WebSocket(t.webSocketDebuggerUrl);
	await new Promise((r) => (ws.onopen = r));
	let id = 0;
	const pending = new Map();
	const errors = [];
	ws.onmessage = (m) => {
		const d = JSON.parse(m.data);
		if (d.id && pending.has(d.id)) { pending.get(d.id)(d); pending.delete(d.id); }
		if (d.method === 'Runtime.exceptionThrown') errors.push(d.params.exceptionDetails.exception?.description);
		if (d.method === 'Runtime.consoleAPICalled' && d.params.type === 'error') errors.push(JSON.stringify(d.params.args.map((a) => a.value)));
	};
	const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
	await send('Runtime.enable');
	await send('Page.enable');
	await send('Emulation.setDeviceMetricsOverride', { width: 375, height: 812, deviceScaleFactor: 2, mobile: true });
	await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
	const ev = async (expr) => (await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true })).result?.result?.value;
	const shot = async (file) => {
		const r = await send('Page.captureScreenshot', { captureBeyondViewport: true });
		fs.writeFileSync(`${OUT}/${file}`, Buffer.from(r.result.data, 'base64'));
	};
	return { name, send, ev, shot, errors };
}

const audit = `(() => {
  const small = [...document.querySelectorAll('button, input')]
    .filter(e => e.offsetParent && !e.closest('.grid-cols-10'))
    .map(e => { const r = e.getBoundingClientRect(); return {t:(e.innerText||e.placeholder||'').trim().slice(0,20), h:e.offsetHeight, w:Math.round(r.width), right:Math.round(r.right)}; })
    .filter(x => x.h < 56 || x.right > innerWidth);
  const cell = document.querySelector('.grid-cols-10 button')?.getBoundingClientRect();
  return { scrollW: document.documentElement.scrollWidth, innerW: innerWidth,
    bodyFont: getComputedStyle(document.querySelector('main')).fontSize,
    status: document.querySelector('h2')?.innerText, small, cell: cell && Math.round(cell.width),
    boardOrder: [...document.querySelectorAll('h3')].map(h => h.innerText + '@' + Math.round(h.getBoundingClientRect().top)) };
})()`;

const click = (text) => `(() => { const b=[...document.querySelectorAll('button')].find(b=>b.innerText.trim()===${JSON.stringify(text)}); if(!b) return 'missing '+${JSON.stringify(text)}; b.click(); return 'ok'; })()`;

// Own board ("Your Board"): layout as a 100-char string (s = ship icon), and cell clicks.
const OWN = `[...document.querySelectorAll('h3')].find(h=>h.innerText.startsWith('Your')).parentElement.querySelector('.grid-cols-10.gap-0\\\\.5')`;
const layout = (p) => p.ev(`[...${OWN}.querySelectorAll('button')].map(b=>b.querySelector('svg')?'s':'.').join('')`);
const tapOwn = (p, k) => p.ev(`(${OWN}.querySelectorAll('button')[${k}].click(), 'ok')`);
const pickedCount = (p) => p.ev(`${OWN}.querySelectorAll('button.bg-warning').length`);
const msg = (p) => p.ev(`document.querySelector('[role=status]')?.innerText || ''`);
const status = (p) => p.ev(`document.querySelector('h2').innerText`);
// Squares a ship (top/left at k) would cover, or null if off the board.
const cover = (k, len, horiz) => {
	const r = Math.floor(k / 10), c = k % 10;
	if (horiz ? c + len > 10 : r + len > 10) return null;
	return Array.from({ length: len }, (_, i) => (horiz ? k + i : k + 10 * i));
};
// Ship cells grouped into ships, from a layout string.
const shipsOf = (l) => {
	const seen = new Set(), ships = [];
	for (let k = 0; k < 100; k++) {
		if (l[k] !== 's' || seen.has(k)) continue;
		const horiz = k % 10 < 9 && l[k + 1] === 's';
		const cells = [];
		for (let j = k; j < 100 && l[j] === 's'; j += horiz ? 1 : 10) { cells.push(j); seen.add(j); if (horiz && j % 10 === 9) break; }
		ships.push({ cells, horiz });
	}
	return ships;
};
const near = (a, b) => Math.abs(Math.floor(a / 10) - Math.floor(b / 10)) <= 1 && Math.abs((a % 10) - (b % 10)) <= 1;
const check = (ok, what) => { console.log(ok ? 'PASS' : 'FAIL', what); if (!ok) process.exitCode = 1; };

const A = await tab('A'), B = await tab('B');
for (const p of [A, B]) { await p.send('Page.navigate', { url: URL }); }
await sleep(1500);
console.log('A lobby', JSON.stringify(await A.ev(audit)));
check((await status(A)) === 'Place your ships, then create or join a room', 'lobby status');
await A.shot('01-lobby.png');

// Placement on A, before any room.
let l = await layout(A);
let ships = shipsOf(l);
check(ships.length === 5, 'five ships drawn');
const ship = ships.find((x) => x.cells.length === 2);
await tapOwn(A, ship.cells[0]);
await sleep(150);
check((await pickedCount(A)) === 2, 'tapping a ship highlights it');
await A.shot('01b-selected.png');
const others = new Set(ships.filter((x) => x !== ship).flatMap((x) => x.cells));
const fitsAt = (k, horiz) => { const c = cover(k, 2, horiz); return c && c.every((q) => ![...others].some((o) => near(o, q))); };
// A bad spot: an empty square right next to another ship.
const bad = [...Array(100).keys()].find((k) => l[k] === '.' && cover(k, 2, ship.horiz) && !fitsAt(k, ship.horiz) && !ship.cells.includes(k));
await tapOwn(A, bad);
await sleep(150);
check((await msg(A)).includes("can't touch") && (await layout(A)) === l, `refuses a touching spot (${bad}): "${await msg(A)}"`);
await A.shot('01c-refused.png');
// A good spot.
const good = [...Array(100).keys()].find((k) => l[k] === '.' && fitsAt(k, ship.horiz) && !ship.cells.includes(k) && fitsAt(k, !ship.horiz));
await tapOwn(A, good);
await sleep(150);
l = await layout(A);
check(cover(good, 2, ship.horiz).every((q) => l[q] === 's') && (await msg(A)) === '', `moves the ship to ${good}`);
console.log(await A.ev(click('Turn')));
await sleep(150);
const l2 = await layout(A);
check(cover(good, 2, !ship.horiz).every((q) => l2[q] === 's') && l2 !== l, 'Turn rotates it in place');
await A.shot('01d-moved-turned.png');
l = l2;
console.log('A placing', JSON.stringify(await A.ev(audit)));

console.log(await A.ev(click('Create Room')));
await sleep(800);
const code = await A.ev(`document.querySelector('.tracking-widest.bg-secondary')?.innerText.trim()`);
console.log('code', code);
check((await layout(A)) === l, 'layout kept after Create Room');
check((await status(A)) === 'Place your ships, then tap Ready', 'in-room status');
console.log('A in room', JSON.stringify(await A.ev(audit)));
await A.shot('02-room.png');
console.log(await A.ev(click('Ready')));
await sleep(400);
check((await status(A)) === 'Waiting for your friend to join', 'ready alone: waiting for friend to join');
await tapOwn(A, l.indexOf('s'));
await sleep(150);
check((await pickedCount(A)) === 0, 'no editing while ready');
console.log(await A.ev(click('Change ships')));
await sleep(400);
check((await status(A)) === 'Place your ships, then tap Ready', 'Change ships unlocks');
console.log(await A.ev(click('Ready')));
await sleep(400);
await A.shot('02b-ready.png');
const lReady = await layout(A);
await A.send('Page.reload');
await sleep(1500);
check((await status(A)) === 'Waiting for your friend to join' && (await layout(A)) === lReady, 'A refresh while Ready keeps ready + layout');

await B.ev(`(() => { const i=document.querySelector('input'); i.value=${JSON.stringify(code)}; i.dispatchEvent(new Event('input',{bubbles:true})); })()`);
console.log(await B.ev(click('Join Room')));
await sleep(800);
check((await status(A)) === 'Waiting for your friend to get ready', 'A: waiting for friend to get ready');
check((await status(B)) === 'Place your ships, then tap Ready', 'B: place your ships');
// B refreshes mid-setup: same layout comes back.
console.log(await B.ev(click('Shuffle')));
await sleep(150);
const lb = await layout(B);
await B.send('Page.reload');
await sleep(1500);
check((await layout(B)) === lb, 'B refresh mid-setup keeps the layout');
check((await status(B)) === 'Place your ships, then tap Ready', 'B after refresh: place your ships');
await B.shot('02c-B-after-refresh.png');
console.log(await B.ev(click('Ready')));
await sleep(1200);
const startA = await status(A), startB = await status(B);
check([startA, startB].sort().join('|') === 'Their turn|Your turn — tap a square to fire', `game starts: A="${startA}" B="${startB}"`);
const layoutBeforeGame = await layout(A);
console.log('A playing', JSON.stringify(await A.ev(audit)));
console.log('B playing', JSON.stringify(await B.ev(audit)));
await A.shot('03-A-playing.png');
await B.shot('03-B-playing.png');

// Fire: whoever's turn it is taps the opponent board until game over (cap shots).
const fire = (p) => p.ev(`(() => {
  const boards=[...document.querySelectorAll('.grid-cols-10.gap-0\\\\.5')];
  // opponent board is the one under the "Opponent's Board" heading
  const h=[...document.querySelectorAll('h3')].find(h=>h.innerText.startsWith('Opponent'));
  const grid=h.parentElement.querySelector('.grid-cols-10.gap-0\\\\.5');
  const cells=[...grid.querySelectorAll('button')].filter(b=>b.classList.contains('bg-primary'));
  if(!cells.length) return 'none';
  cells[Math.floor(Math.random()*cells.length)].click(); return 'fired';
})()`);
let shots = 0;
for (; shots < 400; shots++) {
	const aTurn = (await A.ev(`document.querySelector('h2').innerText`)).startsWith('Your turn');
	const bTurn = (await B.ev(`document.querySelector('h2').innerText`)).startsWith('Your turn');
	if (!aTurn && !bTurn) {
		const over = await A.ev(`document.body.innerText.includes('Game Over')`);
		if (over) break;
		await sleep(100); continue;
	}
	await fire(aTurn ? A : B);
	await sleep(60);
	if (shots === 6) { await A.shot('04-A-midgame.png'); console.log('A mid', JSON.stringify(await A.ev(audit))); }
}
await sleep(500);
console.log('shots', shots);
console.log('A end', JSON.stringify(await A.ev(audit)));
console.log('B end', JSON.stringify(await B.ev(audit)));
await A.shot('05-A-end.png');
await B.shot('05-B-end.png');
// Rematch: A taps Play Again; both go back to placement, A with the same layout.
console.log('again', await A.ev(click('Play Again')));
await sleep(800);
check((await status(A)) === 'Place your ships, then tap Ready', 'rematch: A back to placement');
check((await status(B)) === 'Place your ships, then tap Ready', 'rematch: B back to placement');
const la = await layout(A);
check(la === layoutBeforeGame, 'rematch keeps A\'s previous layout');
check(!(await A.ev(`document.body.innerText.includes('Game Over')`)), 'rematch clears the game-over card');
await A.shot('06-A-rematch.png');
// Leave must be reachable
console.log('leave', await A.ev(click('Leave')));
await sleep(500);
console.log('A after leave', JSON.stringify(await A.ev(audit)));
console.log('errors A', A.errors, 'B', B.errors);
check(!A.errors.length && !B.errors.length, 'no console errors');
process.exit(process.exitCode || 0);
